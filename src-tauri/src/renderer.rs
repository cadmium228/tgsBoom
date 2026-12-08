use crate::engine::{FrameSpec, Renderer};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{
    async_runtime::{self, Sender},
    ipc::{InvokeBody, Request, Response},
    webview::{NewWindowResponse, PermissionResponse},
    AppHandle, Manager, State, Webview, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use uuid::Uuid;

const START_TIMEOUT: Duration = Duration::from_secs(45);
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
const FRAME_TIMEOUT: Duration = Duration::from_secs(30);
const STALE: &str = "Renderer session expired or request out of sequence";
type IpcResult<T> = std::result::Result<T, &'static str>;
type Reply = Sender<Option<FrameGrant>>;

#[derive(Serialize)]
pub struct FrameGrant {
    index: u32,
    ticket: String,
}

#[derive(Clone, Copy)]
struct Size {
    width: u32,
    height: u32,
}

impl Size {
    fn valid_png(self, png: &[u8]) -> bool {
        // Allow for PNG filter bytes, deflate expansion, chunk framing and colour metadata.
        let raw = (self.width as usize * 4 + 1) * self.height as usize;
        if png.len() < 57
            || png.len() > raw + raw / 16 + 8192
            || !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
            || png[16..20] != self.width.to_be_bytes()
            || png[20..24] != self.height.to_be_bytes()
            || png[24..29] != [8, 6, 0, 0, 0]
            || !png.ends_with(b"\0\0\0\0IEND\xaeB`\x82")
        {
            return false;
        }
        let mut chunks = &png[33..png.len() - 12];
        let mut has_pixels = false;
        while chunks.len() >= 12 {
            let n = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
            if n > chunks.len() - 12 {
                return false;
            }
            match &chunks[4..8] {
                b"IDAT" => has_pixels |= n > 0,
                b"IHDR" | b"IEND" => return false,
                _ => (),
            }
            chunks = &chunks[n + 12..];
        }
        has_pixels && chunks.is_empty()
    }
}

fn check_data(value: &Value, depth: usize, cancel: &AtomicBool) -> Result<()> {
    check_cancel(cancel)?;
    ensure!(depth <= 128, "Слишком большая глубина вложенности Lottie.");
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                match key.as_str() {
                    "__proto__" | "constructor" | "prototype" => bail!("Недопустимое поле Lottie."),
                    "x" if child.is_string() => bail!("Выражения Lottie не поддерживаются."),
                    "fPath" if !child.is_null() && child.as_str() != Some("") => {
                        bail!("Внешние шрифты Lottie не поддерживаются.")
                    }
                    "segments" if !child.as_array().is_some_and(Vec::is_empty) => {
                        bail!("Внешние сегменты Lottie не поддерживаются.")
                    }
                    "assets" => {
                        let assets = child
                            .as_array()
                            .context("Некорректный список ресурсов Lottie.")?;
                        for asset in assets {
                            ensure!(
                                asset.get("layers").is_some_and(Value::is_array)
                                    && asset.get("p").is_none()
                                    && asset.get("u").is_none(),
                                "Разрешены только встроенные векторные композиции Lottie."
                            );
                        }
                    }
                    "layers" => {
                        let layers = child
                            .as_array()
                            .context("Некорректный список слоёв Lottie.")?;
                        for layer in layers {
                            ensure!(
                                !matches!(
                                    layer.get("ty").and_then(Value::as_f64),
                                    Some(2.0 | 6.0 | 15.0)
                                ),
                                "Растровые, аудио- и видеослои Lottie не поддерживаются."
                            );
                        }
                    }
                    _ => (),
                }
                check_data(child, depth + 1, cancel)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                check_data(item, depth + 1, cancel)?;
            }
        }
        _ => (),
    }
    Ok(())
}

enum Phase {
    New(Vec<u8>),
    Loading,
    Waiting,
    Granted(String),
    Closed,
}

enum Message {
    Ready(Reply),
    Frame(Vec<u8>, Reply),
    Failed(&'static str),
}

struct Session {
    phase: Mutex<Phase>,
    messages: SyncSender<Message>,
    size: Size,
}

impl Session {
    fn init(&self) -> IpcResult<Vec<u8>> {
        let mut phase = self.phase.lock().map_err(|_| STALE)?;
        if !matches!(*phase, Phase::New(_)) {
            return Err(STALE);
        }
        match std::mem::replace(&mut *phase, Phase::Loading) {
            Phase::New(bytes) => Ok(bytes),
            _ => unreachable!(),
        }
    }

    fn ready(&self, reply: Reply) -> IpcResult<()> {
        let mut phase = self.phase.lock().map_err(|_| STALE)?;
        if !matches!(*phase, Phase::Loading) {
            return Err(STALE);
        }
        *phase = Phase::Waiting;
        self.messages
            .try_send(Message::Ready(reply))
            .map_err(|_| STALE)
    }

    fn grant(&self, index: u32, reply: Reply) -> IpcResult<()> {
        let mut phase = self.phase.lock().map_err(|_| STALE)?;
        if !matches!(*phase, Phase::Waiting) {
            return Err(STALE);
        }
        let ticket = Uuid::new_v4().simple().to_string();
        *phase = Phase::Granted(ticket.clone());
        reply
            .try_send(Some(FrameGrant { index, ticket }))
            .map_err(|_| STALE)
    }

    fn frame(&self, ticket: &str, png: &[u8], reply: Reply) -> IpcResult<()> {
        let mut phase = self.phase.lock().map_err(|_| STALE)?;
        if !matches!(&*phase, Phase::Granted(key) if key == ticket) {
            return Err(STALE);
        }
        if !self.size.valid_png(png) {
            return Err("Invalid RGBA PNG frame");
        }
        *phase = Phase::Waiting;
        self.messages
            .try_send(Message::Frame(png.to_vec(), reply))
            .map_err(|_| STALE)
    }

    fn fail(&self, reason: &'static str) {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = Phase::Closed;
        let _ = self.messages.try_send(Message::Failed(reason));
    }
}

#[derive(Default)]
pub struct RendererState(Mutex<HashMap<String, Arc<Session>>>);

impl RendererState {
    fn lookup(&self, label: &str) -> IpcResult<Arc<Session>> {
        if !label.starts_with("renderer-") {
            return Err(STALE);
        }
        self.0
            .lock()
            .map_err(|_| STALE)?
            .get(label)
            .cloned()
            .ok_or(STALE)
    }
}

struct Registration<'a> {
    state: &'a RendererState,
    label: String,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        if let Some(job) = self
            .state
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.label)
        {
            *job.phase.lock().unwrap_or_else(|e| e.into_inner()) = Phase::Closed;
        }
    }
}

#[tauri::command]
pub fn renderer_init(webview: Webview, state: State<'_, RendererState>) -> IpcResult<Response> {
    Ok(Response::new(state.lookup(webview.label())?.init()?))
}

#[tauri::command]
pub async fn renderer_ready(
    webview: Webview,
    state: State<'_, RendererState>,
) -> IpcResult<Option<FrameGrant>> {
    let (reply, mut next) = async_runtime::channel(1);
    state.lookup(webview.label())?.ready(reply)?;
    next.recv().await.ok_or(STALE)
}

#[tauri::command]
pub async fn renderer_frame(
    webview: Webview,
    state: State<'_, RendererState>,
    request: Request<'_>,
) -> IpcResult<Option<FrameGrant>> {
    let session = state.lookup(webview.label())?;
    let ticket = request
        .headers()
        .get("x-renderer-ticket")
        .and_then(|v| v.to_str().ok())
        .ok_or(STALE)?;
    let InvokeBody::Raw(png) = request.body() else {
        return Err("Expected a binary PNG");
    };
    let (reply, mut next) = async_runtime::channel(1);
    session.frame(ticket, png, reply)?;
    next.recv().await.ok_or(STALE)
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkerStage {
    Load,
    Draw,
    Png,
}

#[tauri::command]
pub fn renderer_fail(
    webview: Webview,
    state: State<'_, RendererState>,
    stage: WorkerStage,
) -> IpcResult<()> {
    let reason = match stage {
        WorkerStage::Load => "WebView2 не смог загрузить анимацию Lottie.",
        WorkerStage::Draw => "Ошибка отрисовки кадра Lottie.",
        WorkerStage::Png => "WebView2 не смог передать PNG-кадр.",
    };
    state.lookup(webview.label())?.fail(reason);
    Ok(())
}

struct HiddenWindow(WebviewWindow);

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        let _ = self.0.destroy();
    }
}

fn worker_document(url: &tauri::Url) -> bool {
    matches!(
        url.as_str(),
        "http://tauri.localhost/renderer.html" | "tauri://localhost/renderer.html"
    )
}

fn start_window(
    app: AppHandle,
    label: String,
    job: Arc<Session>,
    cancel: &AtomicBool,
) -> Result<HiddenWindow> {
    let (send, recv) = mpsc::sync_channel(1);
    // WebView2 creation can block; a late build drops its window if the job has already left.
    thread::Builder::new()
        .name("lottie-webview".into())
        .spawn(move || {
            let navigated = AtomicBool::new(false);
            let window =
                WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("renderer.html".into()))
                    .visible(false)
                    .focused(false)
                    .focusable(false)
                    .skip_taskbar(true)
                    .inner_size(64.0, 64.0)
                    .incognito(true)
                    .devtools(false)
                    .disable_drag_drop_handler()
                    .on_navigation(move |url| {
                        worker_document(url) && !navigated.swap(true, Ordering::AcqRel)
                    })
                    .on_new_window(|_, _| NewWindowResponse::Deny)
                    .on_download(|_, _| false)
                    .on_permission_request(|_, _| PermissionResponse::Deny)
                    .on_web_resource_request(|req, response| {
                        if !matches!(
                            req.uri().path(),
                            "/renderer.html" | "/renderer.js" | "/vendor/lottie.min.js"
                        ) {
                            *response = tauri::http::Response::new(Cow::Borrowed(&[]));
                            *response.status_mut() = tauri::http::StatusCode::FORBIDDEN;
                        }
                    })
                    .build()
                    .map(|w| {
                        w.on_window_event(move |event| {
                            if matches!(event, tauri::WindowEvent::Destroyed) {
                                job.fail("Окно рендера WebView2 было закрыто.");
                            }
                        });
                        HiddenWindow(w)
                    });
            let _ = send.send(window);
        })?;
    wait(&recv, cancel, START_TIMEOUT, "запуска WebView2")?
        .context("Не удалось создать скрытое окно WebView2.")
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), "Операция отменена.");
    Ok(())
}

fn wait<T>(recv: &Receiver<T>, cancel: &AtomicBool, timeout: Duration, what: &str) -> Result<T> {
    let deadline = Instant::now() + timeout;
    loop {
        check_cancel(cancel)?;
        let left = deadline.saturating_duration_since(Instant::now());
        ensure!(!left.is_zero(), "Истекло время ожидания {what}.");
        match recv.recv_timeout(left.min(Duration::from_millis(40))) {
            Ok(value) => {
                check_cancel(cancel)?;
                return Ok(value);
            }
            Err(RecvTimeoutError::Timeout) => (),
            Err(RecvTimeoutError::Disconnected) => bail!("Канал рендера WebView2 закрыт."),
        }
    }
}

fn write_frame(dir: &Path, index: u32, png: &[u8], cancel: &AtomicBool) -> Result<()> {
    let path = dir.join(format!("frame_{index:05}.png"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| format!("Не удалось создать {}", path.display()))?;
    let result = png
        .chunks(256 * 1024)
        .try_for_each(|chunk| {
            check_cancel(cancel)?;
            file.write_all(chunk)
                .with_context(|| format!("Не удалось записать {}", path.display()))
        })
        .and_then(|()| check_cancel(cancel));
    if result.is_err() {
        drop(file);
        let _ = fs::remove_file(&path);
    }
    result
}

pub struct WebRenderer {
    app: AppHandle,
}

impl WebRenderer {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl Renderer for WebRenderer {
    fn render(
        &self,
        data: &Value,
        spec: FrameSpec,
        dir: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u32),
    ) -> Result<()> {
        let FrameSpec {
            width,
            height,
            frames,
            frame_step,
        } = spec;
        check_cancel(cancel)?;
        ensure!(
            data.is_object()
                && (1..=4096).contains(&width)
                && (1..=4096).contains(&height)
                && (1..=7200).contains(&frames)
                && frame_step.is_finite()
                && frame_step > 0.0
                && frame_step <= 120.0,
            "Некорректные параметры рендера Lottie."
        );
        check_data(data, 0, cancel)?;
        #[derive(Serialize)]
        struct Init<'a> {
            data: &'a Value,
            width: u32,
            height: u32,
            frame_step: f64,
        }
        let bytes = serde_json::to_vec(&Init {
            data,
            width,
            height,
            frame_step,
        })?;
        check_cancel(cancel)?;
        fs::create_dir_all(dir).context("Не удалось создать каталог PNG-кадров.")?;
        let state = self
            .app
            .try_state::<RendererState>()
            .context("RendererState не зарегистрирован.")?;
        let (tx, rx) = mpsc::sync_channel(1);
        let job = Arc::new(Session {
            phase: Mutex::new(Phase::New(bytes)),
            messages: tx,
            size: Size { width, height },
        });
        let label = format!("renderer-{}", Uuid::new_v4().simple());
        state
            .inner()
            .0
            .lock()
            .map_err(|_| anyhow!(STALE))?
            .insert(label.clone(), job.clone());
        let registration = Registration {
            state: &state,
            label,
        };
        let _window = start_window(
            self.app.clone(),
            registration.label.clone(),
            job.clone(),
            cancel,
        )?;
        let mut reply = match wait(&rx, cancel, LOAD_TIMEOUT, "готовности Lottie")? {
            Message::Ready(reply) => reply,
            Message::Failed(reason) => bail!(reason),
            Message::Frame(..) => bail!(STALE),
        };
        for index in 0..frames {
            check_cancel(cancel)?;
            job.grant(index, reply).map_err(|e| anyhow!(e))?;
            match wait(&rx, cancel, FRAME_TIMEOUT, &format!("PNG-кадра {index}"))? {
                Message::Frame(png, next) => {
                    write_frame(dir, index, &png, cancel)?;
                    drop(png);
                    progress(index + 1);
                    reply = next;
                }
                Message::Failed(reason) => bail!(reason),
                Message::Ready(_) => bail!(STALE),
            }
        }
        check_cancel(cancel)?;
        let _ = reply.try_send(None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use serde_json::json;

    fn pixel() -> Vec<u8> {
        STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScL9WQAAAABJRU5ErkJggg==").unwrap()
    }

    #[test]
    fn accepts_vectors_but_not_expressions_or_external_assets() {
        let cancel = AtomicBool::new(false);
        let safe = json!({"layers":[{"ty":0,"refId":"comp"}], "assets":[{"id":"comp","layers":[{"ty":4,"ks":{"p":{"s":true,"x":{"a":0,"k":3},"y":{"a":0,"k":7}}}}]}]});
        assert!(check_data(&safe, 0, &cancel).is_ok());
        for data in [
            json!({"assets":[{"layers":[{"ks":{"o":{"x":"value"}}}]}]}),
            json!({"assets":[{"id":"img","p":"picture.png","u":"images/"}]}),
            json!({"fonts":{"list":[{"fPath":"font.woff"}]}}),
            json!({"segments":[{"time":1}]}),
            json!({"layers":[{"ty":6}]}),
            json!({"slots":{"s":{"p":{"__proto__":{}}}}}),
        ] {
            assert!(check_data(&data, 0, &cancel).is_err(), "{data}");
        }
    }

    #[test]
    fn requires_an_exact_sized_bounded_rgba_png() {
        let size = Size {
            width: 1,
            height: 1,
        };
        let mut png = pixel();
        assert!(size.valid_png(&png));
        assert!(!Size {
            width: 2,
            height: 1
        }
        .valid_png(&png));
        assert!(!size.valid_png(&png[..png.len() - 1]));
        png[25] = 2;
        assert!(!size.valid_png(&png));
        png[25] = 6;
        png[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(!size.valid_png(&png));
        png.resize(16_384, 0);
        assert!(!size.valid_png(&png));
    }

    #[test]
    fn one_ticket_one_frame_and_no_stale_caller() {
        let state = RendererState::default();
        let (messages, native) = mpsc::sync_channel(1);
        let job = Arc::new(Session {
            phase: Mutex::new(Phase::New(vec![7])),
            messages,
            size: Size {
                width: 1,
                height: 1,
            },
        });
        let registration = Registration {
            state: &state,
            label: "renderer-test".into(),
        };
        state
            .0
            .lock()
            .unwrap()
            .insert(registration.label.clone(), job.clone());
        assert!(state.lookup("main").is_err());
        assert!(state.lookup("renderer-other").is_err());
        let caller = state.lookup(&registration.label).unwrap();
        let (first, mut grants) = async_runtime::channel(1);
        assert!(caller.ready(first.clone()).is_err());
        assert_eq!(caller.init().unwrap(), [7]);
        assert!(caller.init().is_err());
        caller.ready(first.clone()).unwrap();
        assert!(caller.ready(first).is_err());
        let Message::Ready(reply) = native.try_recv().unwrap() else {
            panic!()
        };
        job.grant(0, reply).unwrap();
        let zero = grants.try_recv().unwrap().unwrap();
        assert_eq!(zero.index, 0);
        let (next, mut grants) = async_runtime::channel(1);
        let png = pixel();
        assert!(caller.frame("wrong ticket", &png, next.clone()).is_err());
        caller.frame(&zero.ticket, &png, next.clone()).unwrap();
        assert!(caller.frame(&zero.ticket, &png, next.clone()).is_err());
        assert!(grants.try_recv().is_err());
        let Message::Frame(bytes, reply) = native.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(bytes, png);
        job.grant(1, reply).unwrap();
        let one = grants.try_recv().unwrap().unwrap();
        assert_eq!(one.index, 1);
        assert!(caller.frame(&zero.ticket, &png, next.clone()).is_err());
        drop(registration);
        assert!(state.lookup("renderer-test").is_err());
        assert!(caller.frame(&one.ticket, &png, next).is_err());
    }

    #[test]
    fn cancelled_and_expired_waits_never_consume_a_frame() {
        let (tx, rx) = mpsc::sync_channel(1);
        tx.try_send(5).unwrap();
        assert!(wait(&rx, &AtomicBool::new(true), FRAME_TIMEOUT, "test").is_err());
        assert!(wait(&rx, &AtomicBool::new(false), Duration::ZERO, "test").is_err());
        assert_eq!(rx.try_recv().unwrap(), 5);
    }

    #[test]
    fn only_the_packaged_document_can_navigate() {
        assert!(worker_document(
            &"http://tauri.localhost/renderer.html".parse().unwrap()
        ));
        for url in [
            "http://tauri.localhost/",
            "http://tauri.localhost/renderer.html?other",
            "https://example.invalid/renderer.html",
            "file:///renderer.html",
            "about:blank",
        ] {
            assert!(!worker_document(&url.parse().unwrap()), "{url}");
        }
    }
}
