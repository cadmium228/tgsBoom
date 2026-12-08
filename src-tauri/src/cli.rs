use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{anyhow, bail, ensure, Result};
use tauri::RunEvent;

use crate::{
    desktop::{builder, encoder_path, redact, FORMATS},
    engine::{self, JobRequest, Report},
    renderer::WebRenderer,
    settings::{self, Settings},
};

const HELP: &str = "tgsBoom-CLI — анимированные стикеры Telegram\n\n\
Использование: tgsBoom-CLI <имя пака или ссылка> [параметры]\n\
               tgsBoom-CLI --input-file <файл.tgs> [параметры]\n\n\
  --output <папка>       Куда сохранить результат\n\
  --format <формат>      auto, png, webm-vp9, webm-vp8, prores-mov, qtrle-mov, prores-mxf\n\
  --scale <1|2|4|max>    Разрешение: исходное, 2×, 4× или максимум (до 4096 px)\n\
  --fps <source|60|120>  Частота кадров результата\n\
  --overwrite            Заменить готовые результаты\n\
  --ffmpeg <путь>        Использовать указанный FFmpeg вместо комплектного\n\
  --save-token           Сохранить токен в Windows Credential Manager\n\
  --no-save-token        Не сохранять токен и удалить ранее сохранённый\n\
  --clear-saved-token    Удалить сохранённый токен и выйти\n\
  --verbose              Показать покадровый прогресс\n\
  --version, --help      Версия или справка\n\n\
Для Telegram укажите TELEGRAM_BOT_TOKEN, сохраните токен в приложении или введите его скрыто.\n\
Локальному файлу токен не нужен. Отдельная установка браузера не требуется.";

#[derive(Default)]
struct Options {
    pack: Option<String>,
    file: Option<PathBuf>,
    output: Option<PathBuf>,
    format: Option<String>,
    scale: Option<u32>,
    fps: Option<u32>,
    ffmpeg: Option<PathBuf>,
    overwrite: bool,
    save_token: Option<bool>,
    verbose: bool,
    help: bool,
    version: bool,
    clear: bool,
    install_browser: bool,
}

impl Options {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self> {
        let mut options = Self::default();
        let mut args = args.peekable();
        let mut literal = false;
        while let Some(arg) = args.next() {
            if literal || !arg.starts_with('-') {
                ensure!(
                    options.pack.replace(arg).is_none(),
                    "За один запуск можно обработать один пак."
                );
                continue;
            }
            let (flag, inline) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
            if inline.is_some()
                && !matches!(
                    flag,
                    "--input-file" | "--output" | "--ffmpeg" | "--format" | "--scale" | "--fps"
                )
            {
                bail!("У флага {flag} нет значения.");
            }
            let mut value = || {
                inline
                    .map(str::to_owned)
                    .or_else(|| args.next().filter(|a| !a.starts_with("--")))
                    .filter(|v| !v.trim().is_empty())
                    .ok_or_else(|| anyhow!("Укажите значение для {flag}."))
            };
            match flag {
                "--" => literal = true,
                "--input-file" => options.file = Some(value()?.into()),
                "--output" => options.output = Some(value()?.into()),
                "--ffmpeg" => options.ffmpeg = Some(value()?.into()),
                "--format" => {
                    let fmt = value()?;
                    ensure!(
                        FORMATS.contains(&fmt.as_str()),
                        "Неизвестный формат. Допустимы: {}.",
                        FORMATS.join(", ")
                    );
                    options.format = Some(fmt);
                }
                "--scale" => {
                    let scale = value()?;
                    options.scale = Some(match scale.as_str() {
                        "1" => 1,
                        "2" => 2,
                        "4" => 4,
                        "max" => 0,
                        _ => bail!("Масштаб должен быть 1, 2, 4 или max."),
                    });
                }
                "--fps" => {
                    let fps = value()?;
                    options.fps = Some(match fps.as_str() {
                        "source" => 0,
                        "60" => 60,
                        "120" => 120,
                        _ => bail!("FPS должен быть source, 60 или 120."),
                    });
                }
                "--overwrite" => options.overwrite = true,
                "--verbose" => options.verbose = true,
                "--save-token" | "--no-save-token" => {
                    let save = flag == "--save-token";
                    ensure!(
                        options.save_token.is_none_or(|x| x == save),
                        "Нельзя одновременно задать --save-token и --no-save-token."
                    );
                    options.save_token = Some(save);
                }
                "--clear-saved-token" => options.clear = true,
                "--install-browser" => options.install_browser = true,
                "--version" | "-V" => options.version = true,
                "--help" | "-h" => options.help = true,
                _ => bail!("Неизвестный параметр. См. --help."),
            }
        }
        ensure!(
            options.pack.is_none() || options.file.is_none(),
            "Выберите пак или --input-file, но не оба сразу."
        );
        Ok(options)
    }
}

static CANCEL: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
unsafe extern "system" fn interrupt(event: u32) -> i32 {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        CANCEL.store(true, Ordering::SeqCst);
        1
    } else {
        0
    }
}

fn prompt_token() -> Result<String> {
    ensure!(
        io::stdin().is_terminal(),
        "Токен не найден. Задайте TELEGRAM_BOT_TOKEN или запустите GUI."
    );
    #[cfg(windows)]
    {
        use std::io::Write;
        use windows_sys::Win32::{
            Foundation::HANDLE,
            System::Console::{
                GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_ECHO_INPUT, STD_INPUT_HANDLE,
            },
        };
        struct EchoMode(HANDLE, u32);
        impl Drop for EchoMode {
            fn drop(&mut self) {
                unsafe {
                    SetConsoleMode(self.0, self.1);
                }
            }
        }
        let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        let mut mode = 0;
        ensure!(
            unsafe {
                GetConsoleMode(handle, &mut mode) != 0
                    && SetConsoleMode(handle, mode & !ENABLE_ECHO_INPUT) != 0
            },
            "Скрытый ввод недоступен. Используйте GUI или TELEGRAM_BOT_TOKEN."
        );
        let _restore = EchoMode(handle, mode);
        eprint!("Токен Telegram-бота (ввод скрыт): ");
        io::stderr().flush()?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        eprintln!();
        Ok(line.trim().into())
    }
    #[cfg(not(windows))]
    {
        bail!("Задайте TELEGRAM_BOT_TOKEN.")
    }
}

fn exit_code(report: &Report) -> i32 {
    if report.cancelled {
        130
    } else if report.failed == 0 {
        0
    } else if report.converted + report.skipped > 0 {
        1
    } else {
        2
    }
}

fn convert(
    app: tauri::AppHandle,
    mut request: JobRequest,
    file: Option<PathBuf>,
    verbose: bool,
) -> i32 {
    request.ffmpeg_path = encoder_path(&app, request.ffmpeg_path.as_deref());
    let renderer = WebRenderer::new(app);
    let notify = |event: engine::Progress| {
        if event.stage != "frames" || verbose {
            println!("{}", redact(&event.message, &request.token));
        }
    };
    let result = if let Some(file) = file {
        engine::run_file(&file, &request, &renderer, &CANCEL, &notify)
    } else {
        engine::run(&request, &renderer, &CANCEL, &notify)
    };
    match result {
        Ok(report) => {
            println!("Папка результата: {}", report.output_dir.display());
            exit_code(&report)
        }
        Err(_) if CANCEL.load(Ordering::SeqCst) => {
            eprintln!("Операция отменена.");
            130
        }
        Err(err) => {
            eprintln!("Ошибка: {}", redact(&err.to_string(), &request.token));
            2
        }
    }
}

pub fn run_cli() -> Result<i32> {
    let options = Options::parse(std::env::args().skip(1))?;
    if options.help {
        println!("{HELP}");
        return Ok(0);
    }
    if options.version {
        println!("tgsBoom {}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    if options.install_browser {
        println!("Отдельный браузер не требуется. Если в Windows нет WebView2, запустите установщик tgsBoom.");
        return Ok(0);
    }
    if options.clear {
        let mut config = Settings::load()?;
        settings::forget_token()?;
        config.save_token = false;
        config.save()?;
        println!("Сохранённый токен удалён.");
        return Ok(0);
    }
    ensure!(
        options.pack.is_some() || options.file.is_some(),
        "Укажите пак или --input-file. См. --help."
    );
    let mut config = Settings::load()?;
    let output_root = std::path::absolute(
        options
            .output
            .as_deref()
            .unwrap_or_else(|| Path::new(&config.output_dir)),
    )?;
    let format_id = options.format.unwrap_or_else(|| config.last_format.clone());
    let scale = options.scale.unwrap_or(config.resolution);
    let fps = options.fps.unwrap_or(config.fps);
    let ffmpeg_path = options
        .ffmpeg
        .or_else(|| (!config.ffmpeg_path.is_empty()).then(|| PathBuf::from(&config.ffmpeg_path)));
    let (token, sticker_set) = if let Some(pack) = options.pack {
        engine::extract_set_name(&pack)?;
        let environment = settings::env_token();
        let from_environment = environment.is_some();
        let token = match environment {
            Some(value) => value,
            None => match settings::stored_token()? {
                Some(value) => value,
                None => prompt_token()?,
            },
        };
        crate::telegram::validate_token(&token)?;
        let save = options.save_token.unwrap_or(config.save_token);
        if save && (!from_environment || options.save_token == Some(true)) {
            settings::store_token(&token)?;
        } else if options.save_token == Some(false) {
            settings::forget_token()?;
        }
        config.output_dir = output_root.to_string_lossy().into_owned();
        config.last_format = format_id.clone();
        config.save_token = save;
        config.overwrite = options.overwrite;
        config.resolution = scale;
        config.fps = fps;
        config.ffmpeg_path = ffmpeg_path
            .as_deref()
            .map_or_else(String::new, |p| p.to_string_lossy().into_owned());
        config.save()?;
        (token, pack)
    } else {
        ensure!(
            options.file.as_ref().is_some_and(|p| p.is_file()),
            "Локальный TGS-файл не найден."
        );
        ensure!(
            options.save_token.is_none(),
            "Для локального файла токен не используется."
        );
        (String::new(), String::new())
    };
    let request = JobRequest {
        token,
        sticker_set,
        output_root,
        format_id,
        overwrite: options.overwrite,
        ffmpeg_path,
        scale,
        fps,
    };
    let mut job = Some((request, options.file, options.verbose));
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(interrupt), 1);
    }
    let app = builder().build(tauri::generate_context!())?;
    Ok(app.run_return(move |app, event| match event {
        RunEvent::Ready => {
            if let Some((request, file, verbose)) = job.take() {
                let app = app.clone();
                std::thread::spawn(move || {
                    let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        convert(app.clone(), request, file, verbose)
                    }))
                    .unwrap_or_else(|_| {
                        eprintln!("Конвертер неожиданно остановился.");
                        2
                    });
                    app.exit(code);
                });
            }
        }
        RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        _ => (),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(args: &[&str]) -> Result<Options> {
        Options::parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parse_pack_and_render_quality() {
        let o = parse(&[
            "Pack",
            "--format=webm-vp9",
            "--output",
            "D:/Files",
            "--scale=max",
            "--fps=120",
        ])
        .unwrap();
        assert_eq!(o.pack.as_deref(), Some("Pack"));
        assert!(!o.overwrite);
        assert_eq!(o.format.as_deref(), Some("webm-vp9"));
        assert_eq!((o.scale, o.fps), (Some(0), Some(120)));
        assert!(parse(&["Pack", "--overwrite"]).unwrap().overwrite);
    }

    #[test]
    fn reject_conflict_or_missing_value() {
        for args in [
            &["Pack", "--input-file", "a.tgs"][..],
            &["--save-token", "--no-save-token"],
            &["--format", "unknown"],
            &["--output", "--verbose"],
            &["Pack", "Pack2"],
            &["Pack", "--scale", "3"],
            &["Pack", "--fps", "90"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn documented_exit_codes() {
        let mut report = Report {
            converted: 0,
            skipped: 0,
            failed: 0,
            cancelled: false,
            output_dir: PathBuf::new(),
        };
        assert_eq!(exit_code(&report), 0);
        report.failed = 1;
        assert_eq!(exit_code(&report), 2);
        report.skipped = 1;
        assert_eq!(exit_code(&report), 1);
        report.cancelled = true;
        assert_eq!(exit_code(&report), 130);
    }
}
