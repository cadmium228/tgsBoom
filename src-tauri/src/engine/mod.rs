mod ffmpeg;
mod input;
mod output;

use anyhow::{anyhow, ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use crate::telegram::{Client, Sticker};
use ffmpeg::Encoding;
use input::{safe_stem, Animation};
use output::{child_directory, metadata, regular, Scratch};

pub use input::extract_set_name;

#[derive(Clone)]
pub struct JobRequest {
    pub token: String,
    pub sticker_set: String,
    pub output_root: PathBuf,
    pub format_id: String,
    pub overwrite: bool,
    pub ffmpeg_path: Option<PathBuf>,
    pub scale: u32,
    pub fps: u32,
}

#[derive(Clone, Serialize)]
pub struct Progress {
    pub stage: String,
    pub message: String,
    pub current: usize,
    pub total: usize,
    pub sticker: String,
}

#[derive(Clone, Serialize)]
pub struct Report {
    pub converted: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub output_dir: PathBuf,
}

#[derive(Clone, Copy)]
pub struct FrameSpec {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    /// Source frames advanced per output frame. 1.0 keeps the source rate.
    pub frame_step: f64,
}

pub trait Renderer {
    /// Write frame_00000.png onward into the empty directory. Progress counts completed frames.
    fn render(
        &self,
        data: &Value,
        spec: FrameSpec,
        dir: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u32),
    ) -> Result<()>;
}

pub fn run(
    request: &JobRequest,
    renderer: &dyn Renderer,
    cancel: &AtomicBool,
    notify: &dyn Fn(Progress),
) -> Result<Report> {
    run_batch(request, renderer, cancel, notify, || {
        Client::new(&request.token)
    })
}

pub fn run_file(
    input: &Path,
    request: &JobRequest,
    renderer: &dyn Renderer,
    cancel: &AtomicBool,
    notify: &dyn Fn(Progress),
) -> Result<Report> {
    let root = output_root(request)?;
    let mut job = Job::new(request, renderer, cancel, notify, root.clone());
    job.total = 1;
    let result = (|| {
        check_cancel(cancel)?;
        ensure!(
            fs::metadata(input)
                .with_context(|| format!("Не удалось открыть файл {}", input.display()))?
                .is_file(),
            "Входной путь должен указывать на TGS или Lottie JSON."
        );
        let stem = safe_stem(
            &input
                .file_stem()
                .context("Не удалось определить имя входного файла.")?
                .to_string_lossy(),
        );
        let label = input.file_name().unwrap_or_default().to_string_lossy();
        let encoding = job.encoding()?;
        create_root(&root)?;
        let dest = root.join(encoding.output_name(&stem));
        let result = job.convert(input, None, &dest, &encoding, 1, &label);
        job.record(result, 1, &label)
    })();
    job.finish(result)
}

trait Source {
    fn stickers(&self, name: &str, cancel: &AtomicBool) -> Result<Vec<Sticker>>;
    fn download(&self, id: &str, path: &Path, cancel: &AtomicBool) -> Result<()>;
}

impl Source for Client {
    fn stickers(&self, name: &str, cancel: &AtomicBool) -> Result<Vec<Sticker>> {
        Client::stickers(self, name, cancel)
    }
    fn download(&self, id: &str, path: &Path, cancel: &AtomicBool) -> Result<()> {
        Client::download(self, id, path, cancel)
    }
}

fn run_batch<S: Source>(
    request: &JobRequest,
    renderer: &dyn Renderer,
    cancel: &AtomicBool,
    notify: &dyn Fn(Progress),
    client: impl FnOnce() -> Result<S>,
) -> Result<Report> {
    let name = extract_set_name(&request.sticker_set)?;
    let root = output_root(request)?;
    let component = safe_stem(&name);
    let mut job = Job::new(request, renderer, cancel, notify, root.join(&component));
    let result = (|| {
        check_cancel(cancel)?;
        job.event(
            "metadata",
            format!("Получение стикерпака {name}…"),
            0,
            0,
            "",
        );
        check_cancel(cancel)?;
        let client = client()?;
        let animated: Vec<_> = client
            .stickers(&name, cancel)?
            .into_iter()
            .filter(|s| s.is_animated)
            .collect();
        job.total = animated.len();
        check_cancel(cancel)?;
        if animated.is_empty() {
            return Ok(());
        }
        let encoding = job.encoding()?;
        create_root(&root)?;
        let pack = child_directory(&root, &component)?;
        let cache = child_directory(&pack, "tgs")?;
        let videos = child_directory(&pack, "video")?;
        for (n, sticker) in animated.iter().enumerate() {
            check_cancel(cancel)?;
            let i = n + 1;
            let emoji = if sticker.emoji.trim().is_empty() {
                "sticker"
            } else {
                &sticker.emoji
            };
            let stem = safe_stem(&format!("{i:03}_{emoji}"));
            let label = format!("{stem}.tgs");
            let tgs = cache.join(&label);
            let dest = videos.join(encoding.output_name(&stem));
            job.event(
                "download",
                format!("Загрузка {i}/{}: {label}", job.total),
                i,
                job.total,
                &label,
            );
            let result = job
                .cached(&client, &sticker.file_id, &tgs)
                .with_context(|| format!("Не удалось получить {label}"))
                .and_then(|animation| job.convert(&tgs, animation, &dest, &encoding, i, &label));
            job.record(result, i, &label)?;
        }
        Ok(())
    })();
    job.finish(result)
}

fn output_root(request: &JobRequest) -> Result<PathBuf> {
    ensure!(
        !request.output_root.as_os_str().is_empty(),
        "Укажите каталог результата."
    );
    std::path::absolute(&request.output_root)
        .context("Не удалось разрешить путь каталога результата.")
}

fn create_root(root: &Path) -> Result<()> {
    fs::create_dir_all(root)
        .with_context(|| format!("Не удалось создать каталог результата {}", root.display()))
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), "Операция отменена.");
    Ok(())
}

const MAX_OUTPUT_SIDE: f64 = 4096.0;
const MAX_OUTPUT_FRAMES: u32 = 7200;

/// Resolve the requested render size and target frame rate for one animation.
fn render_spec(animation: &Animation, scale: u32, fps: u32) -> Result<(FrameSpec, f64)> {
    ensure!(
        matches!(scale, 0 | 1 | 2 | 4),
        "Некорректный масштаб рендера."
    );
    ensure!(matches!(fps, 0 | 60 | 120), "Некорректный FPS.");
    let longest = animation.width.max(animation.height) as f64;
    let factor = if scale == 0 {
        (MAX_OUTPUT_SIDE / longest).floor().max(1.0)
    } else {
        f64::from(scale)
    };
    let width = (animation.width as f64 * factor).round() as u32;
    let height = (animation.height as f64 * factor).round() as u32;
    ensure!(
        (1..=4096).contains(&width) && (1..=4096).contains(&height),
        "Выбранное разрешение выходит за предел 4096 пикселей."
    );
    let target = if fps == 0 {
        animation.fps
    } else {
        f64::from(fps)
    };
    ensure!(
        target.is_finite() && (1.0..=120.0).contains(&target),
        "FPS должен быть от 1 до 120."
    );
    let frames = (f64::from(animation.frames) * target / animation.fps).ceil() as u32;
    ensure!(
        (1..=MAX_OUTPUT_FRAMES).contains(&frames),
        "После изменения FPS анимация длиннее {MAX_OUTPUT_FRAMES} кадров. Выберите меньший FPS."
    );
    Ok((
        FrameSpec {
            width,
            height,
            frames,
            frame_step: animation.fps / target,
        },
        target,
    ))
}

struct Job<'a> {
    request: &'a JobRequest,
    renderer: &'a dyn Renderer,
    cancel: &'a AtomicBool,
    notify: &'a dyn Fn(Progress),
    total: usize,
    report: Report,
}

impl<'a> Job<'a> {
    fn new(
        request: &'a JobRequest,
        renderer: &'a dyn Renderer,
        cancel: &'a AtomicBool,
        notify: &'a dyn Fn(Progress),
        output_dir: PathBuf,
    ) -> Self {
        Self {
            request,
            renderer,
            cancel,
            notify,
            total: 0,
            report: Report {
                converted: 0,
                skipped: 0,
                failed: 0,
                cancelled: false,
                output_dir,
            },
        }
    }

    fn safe_message(&self, text: String) -> String {
        let token = self.request.token.trim();
        if token.is_empty() {
            return text;
        }
        text.replace(token, "<скрыто>")
            .replace(&token.replace(':', "%3A"), "<скрыто>")
            .replace(&token.replace(':', "%3a"), "<скрыто>")
    }

    fn event(&self, stage: &str, message: String, current: usize, total: usize, sticker: &str) {
        (self.notify)(Progress {
            stage: stage.into(),
            message: self.safe_message(message),
            current,
            total,
            sticker: self.safe_message(sticker.into()),
        });
    }

    fn encoding(&self) -> Result<Encoding> {
        let encoding = Encoding::select(
            &self.request.format_id,
            self.request.ffmpeg_path.as_deref(),
            self.cancel,
        )?;
        self.event(
            "render",
            format!("Выбран формат: {}", encoding.id()),
            0,
            self.total,
            "",
        );
        Ok(encoding)
    }

    fn cached(&self, client: &dyn Source, file_id: &str, path: &Path) -> Result<Option<Animation>> {
        check_cancel(self.cancel)?;
        if let Some(meta) = metadata(path)? {
            ensure!(
                regular(&meta),
                "Вместо TGS-файла обнаружен каталог или ссылка: {}",
                path.display()
            );
            if !self.request.overwrite {
                return Ok(None);
            }
        }
        ensure!(!file_id.trim().is_empty(), "Telegram не вернул file_id.");
        let scratch = Scratch::new(path.parent().context("Отсутствует каталог кэша.")?)?;
        let staged = scratch.0.join("source.tgs");
        client.download(file_id, &staged, self.cancel)?;
        check_cancel(self.cancel)?;
        ensure!(
            metadata(&staged)?.is_some_and(|m| regular(&m)),
            "Telegram не создал TGS-файл."
        );
        let animation = Animation::load(&staged, self.cancel)?;
        check_cancel(self.cancel)?;
        if output::publish_file(&staged, path, self.request.overwrite)? {
            return Ok(Some(animation));
        }
        // A concurrent download won without overwrite; render the winning cached source instead.
        ensure!(
            metadata(path)?.is_some_and(|m| regular(&m)),
            "Не удалось прочитать TGS из кэша."
        );
        Ok(None)
    }

    fn convert(
        &self,
        input: &Path,
        animation: Option<Animation>,
        dest: &Path,
        encoding: &Encoding,
        i: usize,
        label: &str,
    ) -> Result<bool> {
        check_cancel(self.cancel)?;
        if let Some(meta) = metadata(dest)? {
            if !self.request.overwrite {
                return Ok(false);
            }
            if regular(&meta) {
                ensure!(
                    fs::canonicalize(dest).context("Не удалось проверить файл результата.")?
                        != fs::canonicalize(input)
                            .context("Не удалось проверить исходный файл.")?,
                    "Нельзя заменить исходный файл результатом конвертации."
                );
            }
        }
        self.event(
            "convert",
            format!("Конвертация {i}/{}: {label}", self.total),
            i,
            self.total,
            label,
        );
        check_cancel(self.cancel)?;
        let animation = match animation {
            Some(a) => a,
            None => Animation::load(input, self.cancel)?,
        };
        let scratch = Scratch::new(dest.parent().context("Отсутствует каталог результата.")?)?;
        let frames = child_directory(&scratch.0, "frames")?;
        let (spec, target_fps) = render_spec(&animation, self.request.scale, self.request.fps)?;
        self.renderer
            .render(&animation.data, spec, &frames, self.cancel, &mut |n| {
                if n == 1 || n == spec.frames || n % 15 == 0 {
                    self.event(
                        "frames",
                        format!("Кадр {n}/{}", spec.frames),
                        n as usize,
                        spec.frames as usize,
                        label,
                    );
                }
            })
            .context("Не удалось отрисовать стикер.")?;
        check_cancel(self.cancel)?;
        let actual = output::frame_count(&frames, self.cancel)?;
        ensure!(
            actual == spec.frames,
            "Рендерер создал {actual} кадров вместо {}.",
            spec.frames
        );
        if encoding.is_png() {
            return output::publish_sequence(
                &frames,
                dest,
                self.request.overwrite,
                self.cancel,
                |msg| self.event("item", msg, i, self.total, label),
            );
        }
        self.event(
            "encode",
            format!("Кодирование {i}/{}: {label}", self.total),
            i,
            self.total,
            label,
        );
        let staged = scratch.0.join(encoding.output_name("result"));
        encoding.encode(&frames, &staged, target_fps, spec.frames, self.cancel)?;
        check_cancel(self.cancel)?;
        output::publish_file(&staged, dest, self.request.overwrite)
    }

    fn record(&mut self, result: Result<bool>, index: usize, label: &str) -> Result<()> {
        let message = match result {
            Ok(true) => {
                self.report.converted += 1;
                format!("Готово: {label}")
            }
            Ok(false) => {
                self.report.skipped += 1;
                format!("Пропущен существующий результат: {label}")
            }
            Err(e) => {
                check_cancel(self.cancel)?;
                self.report.failed += 1;
                format!("Ошибка обработки {label}: {e:#}")
            }
        };
        self.event("item", message, index, self.total, label);
        Ok(())
    }

    fn finish(mut self, result: Result<()>) -> Result<Report> {
        self.report.cancelled = self.cancel.load(Ordering::Acquire);
        let message = if self.report.cancelled {
            "Операция отменена.".into()
        } else {
            result.map_err(|e| anyhow!(self.safe_message(format!("{e:#}"))))?;
            if self.total == 0 {
                "В этом паке нет анимированных TGS-стикеров.".into()
            } else {
                format!(
                    "Готово: {}; пропущено: {}; ошибок: {}.",
                    self.report.converted, self.report.skipped, self.report.failed
                )
            }
        };
        let processed = self.report.converted + self.report.skipped + self.report.failed;
        self.event("done", message, processed, self.total, "");
        Ok(self.report)
    }
}

#[cfg(test)]
mod tests;
