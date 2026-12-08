use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

#[cfg(not(windows))]
use anyhow::bail;
use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use crate::{
    engine::{self, JobRequest, Report},
    renderer,
    settings::{self, Settings},
};

pub(crate) const FORMATS: &[&str] = &[
    "auto",
    "prores-mov",
    "webm-vp9",
    "qtrle-mov",
    "prores-mxf",
    "webm-vp8",
    "png",
];

#[derive(Default)]
struct JobState {
    active: Mutex<Option<Arc<AtomicBool>>>,
    close_after: AtomicBool,
}

#[derive(Serialize)]
struct Bootstrap {
    settings: Settings,
    has_token: bool,
    token_source: Option<&'static str>,
    version: &'static str,
}

#[derive(Deserialize)]
struct Form {
    token: String,
    sticker_set: String,
    output_root: String,
    format_id: String,
    overwrite: bool,
    save_token: bool,
    resolution: u32,
    fps: u32,
}

#[derive(Clone, Serialize)]
struct Finished {
    report: Option<Report>,
    error: Option<String>,
}

fn main_only(window: &WebviewWindow) -> std::result::Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("Команда доступна только в основном окне.".into())
    }
}

fn message(error: anyhow::Error) -> String {
    error.to_string()
}

pub(crate) fn redact(text: &str, token: &str) -> String {
    if token.is_empty() {
        return text.to_owned();
    }
    let escaped: String = url::form_urlencoded::byte_serialize(token.as_bytes()).collect();
    text.replace(token, "<скрыто>")
        .replace(&escaped, "<скрыто>")
        .replace(&escaped.replace("%3A", "%3a"), "<скрыто>")
}

#[tauri::command]
fn bootstrap(window: WebviewWindow) -> std::result::Result<Bootstrap, String> {
    main_only(&window)?;
    let config = Settings::load().map_err(message)?;
    let source = if settings::env_token().is_some() {
        Some("environment")
    } else if settings::stored_token().ok().flatten().is_some() {
        Some("vault")
    } else {
        None
    };
    Ok(Bootstrap {
        settings: config,
        has_token: source.is_some(),
        token_source: source,
        version: env!("CARGO_PKG_VERSION"),
    })
}

pub(crate) fn encoder_path(app: &AppHandle, explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit.filter(|p| !p.as_os_str().is_empty()) {
        return std::path::absolute(path).ok();
    }
    app.path()
        .resource_dir()
        .ok()
        .map(|p| p.join("tools").join("ffmpeg.exe"))
}

fn prepare(app: &AppHandle, form: Form) -> Result<JobRequest> {
    engine::extract_set_name(&form.sticker_set)?;
    ensure!(
        FORMATS.contains(&form.format_id.as_str()),
        "Выберите формат экспорта из списка."
    );
    ensure!(
        matches!(form.resolution, 0 | 1 | 2 | 4),
        "Выберите разрешение из списка."
    );
    ensure!(
        matches!(form.fps, 0 | 60 | 120),
        "Выберите частоту кадров из списка."
    );
    ensure!(
        !form.output_root.trim().is_empty(),
        "Укажите папку результата."
    );
    let output_root = std::path::absolute(form.output_root.trim())?;
    ensure!(
        !output_root.is_file(),
        "Путь результата указывает на файл, а не на папку."
    );
    let mut config = Settings::load()?;
    let environment = settings::env_token();
    let from_environment = environment.is_some();
    let token = match environment {
        Some(token) => token,
        None if !form.token.trim().is_empty() => form.token.trim().into(),
        None => {
            settings::stored_token()?.ok_or_else(|| anyhow!("Введите токен бота из BotFather."))?
        }
    };
    crate::telegram::validate_token(&token)?;
    if !from_environment {
        if form.save_token {
            settings::store_token(&token)?;
        }
        config.save_token = form.save_token;
    }
    config.output_dir = output_root.to_string_lossy().into_owned();
    config.last_format = form.format_id.clone();
    config.overwrite = form.overwrite;
    config.resolution = form.resolution;
    config.fps = form.fps;
    config.save()?;
    Ok(JobRequest {
        token,
        sticker_set: form.sticker_set,
        output_root,
        format_id: form.format_id,
        overwrite: form.overwrite,
        ffmpeg_path: encoder_path(
            app,
            Some(Path::new(&config.ffmpeg_path)).filter(|p| p.is_absolute() && p.is_file()),
        ),
        scale: form.resolution,
        fps: form.fps,
    })
}

#[tauri::command]
fn start_job(window: WebviewWindow, request: Form) -> std::result::Result<(), String> {
    main_only(&window)?;
    let app = window.app_handle().clone();
    let state = app.state::<JobState>();
    let mut active = state.active.lock().map_err(|_| "Очередь недоступна.")?;
    if active.is_some() {
        return Err("Дождитесь завершения текущего задания.".into());
    }
    let request = prepare(&app, request).map_err(message)?;
    let cancel = Arc::new(AtomicBool::new(false));
    *active = Some(cancel.clone());
    let worker = app.clone();
    if let Err(err) = std::thread::Builder::new()
        .name("sticker-export".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let renderer = renderer::WebRenderer::new(worker.clone());
                engine::run(&request, &renderer, &cancel, &|mut event| {
                    event.message = redact(&event.message, &request.token);
                    let _ = worker.emit_to("main", "job-progress", event);
                })
            }))
            .unwrap_or_else(|_| {
                Err(anyhow!(
                    "Конвертер остановился. Проверьте файл и повторите попытку."
                ))
            });
            let finish = match result {
                Ok(report) => Finished {
                    report: Some(report),
                    error: None,
                },
                Err(err) => Finished {
                    report: None,
                    error: Some(redact(&err.to_string(), &request.token)),
                },
            };
            let state = worker.state::<JobState>();
            if let Ok(mut active) = state.active.lock() {
                *active = None;
            }
            let _ = worker.emit_to("main", "job-finished", finish);
            if state.close_after.load(Ordering::Acquire) {
                worker.exit(0);
            }
        })
    {
        *active = None;
        return Err(format!("Не удалось запустить конвертер: {err}"));
    }
    Ok(())
}

#[tauri::command]
fn cancel_job(
    window: WebviewWindow,
    state: tauri::State<'_, JobState>,
) -> std::result::Result<(), String> {
    main_only(&window)?;
    if let Some(cancel) = &*state.active.lock().map_err(|_| "Очередь недоступна.")?
    {
        cancel.store(true, Ordering::Release);
    }
    Ok(())
}

#[tauri::command]
fn confirm_close(
    window: WebviewWindow,
    state: tauri::State<'_, JobState>,
) -> std::result::Result<(), String> {
    main_only(&window)?;
    state.close_after.store(true, Ordering::Release);
    if let Some(cancel) = &*state.active.lock().map_err(|_| "Очередь недоступна.")?
    {
        cancel.store(true, Ordering::Release);
    } else {
        window.app_handle().exit(0);
    }
    Ok(())
}

#[tauri::command]
async fn pick_folder(
    window: WebviewWindow,
    current: String,
) -> std::result::Result<Option<String>, String> {
    main_only(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Папка результата")
            .set_parent(&window);
        if Path::new(&current).is_dir() {
            dialog = dialog.set_directory(current);
        }
        dialog
            .pick_folder()
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .map_err(|_| "Не удалось открыть окно выбора папки.".into())
}

#[tauri::command]
fn open_output(window: WebviewWindow, path: String) -> std::result::Result<(), String> {
    main_only(&window)?;
    open_directory(Path::new(&path)).map_err(message)
}

fn open_directory(path: &Path) -> Result<()> {
    ensure!(
        path.is_dir(),
        "Папка ещё не создана. Запустите экспорт или выберите существующую папку."
    );
    let path = std::path::absolute(path)?;
    #[cfg(windows)]
    {
        let windows = std::env::var_os("SystemRoot").context("Не найдена папка Windows.")?;
        std::process::Command::new(PathBuf::from(windows).join("explorer.exe"))
            .arg(path)
            .spawn()
            .context("Не удалось открыть Проводник.")?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        bail!("Открытие папки поддерживается в Windows.")
    }
}

#[tauri::command]
fn forget_token(window: WebviewWindow) -> std::result::Result<(), String> {
    main_only(&window)?;
    let mut config = Settings::load().map_err(message)?;
    settings::forget_token().map_err(message)?;
    config.save_token = false;
    config.save().map_err(message)
}

pub(crate) fn builder() -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default()
        .manage(JobState::default())
        .manage(renderer::RendererState::default())
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            start_job,
            cancel_job,
            confirm_close,
            pick_folder,
            open_output,
            forget_token,
            renderer::renderer_init,
            renderer::renderer_ready,
            renderer::renderer_frame,
            renderer::renderer_fail
        ])
}

fn main_navigation(url: &url::Url) -> bool {
    let app_origin = match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        _ => false,
    };
    app_origin && url.port().is_none() && matches!(url.path(), "/" | "/index.html")
}

#[cfg(windows)]
fn bind_shortcuts(window: &WebviewWindow) -> tauri::Result<()> {
    use webview2_com::{
        AcceleratorKeyPressedEventHandler,
        Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS,
        },
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_F5, VK_MENU, VK_SHIFT,
    };
    let app = window.app_handle().clone();
    window.with_webview(move |view| unsafe {
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut key = 0;
            let mut kind = Default::default();
            args.VirtualKey(&mut key)?;
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                || GetKeyState(VK_SHIFT.into()) < 0
                || GetKeyState(VK_MENU.into()) < 0
            {
                return Ok(());
            }
            let ctrl = GetKeyState(VK_CONTROL.into()) < 0;
            let action = match (key as u16, ctrl) {
                (VK_F5, false) => "start",
                (0x4f, true) => "open",
                _ => return Ok(()),
            };
            args.SetHandled(true)?;
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            args.PhysicalKeyStatus(&mut status)?;
            if !status.WasKeyDown.as_bool() {
                // WebView2 reserves browser accelerators before the DOM sees them.
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = app.emit_to("main", "main-shortcut", action);
                });
            }
            Ok(())
        }));
        let mut registration = 0;
        if let Err(error) = view
            .controller()
            .add_AcceleratorKeyPressed(&handler, &mut registration)
        {
            eprintln!("WebView2 shortcuts: {error}");
        }
    })
}

pub fn run_gui() -> Result<()> {
    builder()
        .setup(|app| {
            let (mut width, mut height) = (960.0_f64, 820.0_f64);
            if let Some(monitor) = app.primary_monitor()? {
                let size = monitor
                    .work_area()
                    .size
                    .to_logical::<f64>(monitor.scale_factor());
                width = width.min(size.width);
                height = height.min((size.height - 48.).max(320.));
            }
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("tgsBoom")
                    .inner_size(width, height)
                    .min_inner_size(width.min(760.), height.min(720.))
                    .center()
                    .background_color(tauri::window::Color(0, 0, 0, 255))
                    .on_navigation(main_navigation)
                    .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                    .build()?;
            #[cfg(windows)]
            bind_shortcuts(&window)?;
            #[cfg(not(windows))]
            drop(window);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<JobState>();
                if state.active.lock().is_ok_and(|active| active.is_some()) {
                    api.prevent_close();
                    if !state.close_after.load(Ordering::Acquire) {
                        let _ = window.emit_to("main", "close-confirm", ());
                    }
                }
            }
        })
        .run(tauri::generate_context!())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_main_document_can_navigate_in_main_window() {
        for url in ["http://tauri.localhost/", "tauri://localhost/index.html"] {
            assert!(main_navigation(&url.parse().unwrap()));
        }
        for url in [
            "http://tauri.localhost/renderer.html",
            "https://example.org/",
            "http://tauri.localhost:8080/",
            "file:///C:/index.html",
        ] {
            assert!(!main_navigation(&url.parse().unwrap()));
        }
    }

    #[test]
    fn masks_token_and_url_encoded_variant() {
        assert_eq!(
            redact("1:abc 1%3Aabc 1%3aabc", "1:abc"),
            "<скрыто> <скрыто> <скрыто>"
        );
    }
}
