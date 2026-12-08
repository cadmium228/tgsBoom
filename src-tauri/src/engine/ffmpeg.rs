use anyhow::{anyhow, bail, ensure, Context, Result};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

use super::check_cancel;

struct VideoFormat {
    id: &'static str,
    ext: &'static str,
    codec: &'static str,
    pixels: &'static str,
    args: &'static [&'static str],
}

const PRORES_ARGS: &[&str] = &["-profile:v", "4444", "-qscale:v", "9"];
const FORMATS: &[VideoFormat] = &[
    VideoFormat {
        id: "prores-mov",
        ext: "mov",
        codec: "prores_ks",
        pixels: "yuva444p10le",
        args: PRORES_ARGS,
    },
    VideoFormat {
        id: "webm-vp9",
        ext: "webm",
        codec: "libvpx-vp9",
        pixels: "yuva420p",
        args: &["-b:v", "0", "-crf", "28", "-auto-alt-ref", "0"],
    },
    VideoFormat {
        id: "qtrle-mov",
        ext: "mov",
        codec: "qtrle",
        pixels: "argb",
        args: &[],
    },
    VideoFormat {
        id: "webm-vp8",
        ext: "webm",
        codec: "libvpx",
        pixels: "yuva420p",
        args: &["-b:v", "2M", "-auto-alt-ref", "0"],
    },
    VideoFormat {
        id: "prores-mxf",
        ext: "mxf",
        codec: "prores_ks",
        pixels: "yuva444p10le",
        args: PRORES_ARGS,
    },
];

fn advertised(list: &str, flag: &str, name: &str) -> bool {
    list.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let Some(flags) = fields.next() else {
            return false;
        };
        let valid = if flag == "V" {
            flags.len() == 6 && flags.starts_with('V')
        } else {
            flags == "E" || flags == "DE"
        };
        valid
            && fields
                .next()
                .is_some_and(|names| names.split(',').any(|n| n == name))
    })
}

fn choose(id: &str, encoders: &str) -> Result<&'static VideoFormat> {
    if id == "auto" {
        return FORMATS.iter().filter(|f| f.id != "prores-mxf").find(|f| advertised(encoders, "V", f.codec))
            .context("В FFmpeg нет подходящего кодировщика. Выберите PNG или установите полную сборку FFmpeg.");
    }
    let fmt = FORMATS
        .iter()
        .find(|f| f.id == id)
        .ok_or_else(|| anyhow!("Неизвестный формат: {id}"))?;
    ensure!(
        advertised(encoders, "V", fmt.codec),
        "FFmpeg собран без кодировщика {}. Выберите другой формат.",
        fmt.codec
    );
    Ok(fmt)
}

pub(super) struct Encoding(Option<(PathBuf, &'static VideoFormat)>);

impl Encoding {
    pub(super) fn select(id: &str, exe: Option<&Path>, cancel: &AtomicBool) -> Result<Self> {
        check_cancel(cancel)?;
        if id == "png" {
            return Ok(Self(None));
        }
        ensure!(
            id == "auto" || FORMATS.iter().any(|f| f.id == id),
            "Неизвестный формат: {id}"
        );
        let path = exe
            .filter(|p| !p.as_os_str().is_empty())
            .context("Для видео нужен FFmpeg. Укажите путь к FFmpeg или выберите PNG.")?;
        let executable =
            std::path::absolute(path).context("Не удалось разрешить путь к FFmpeg.")?;
        let list = |option: &str| -> Result<String> {
            let mut cmd = Command::new(&executable);
            cmd.args(["-nostdin", "-hide_banner", option]);
            run_process(cmd, cancel, Duration::from_secs(30))
        };
        let fmt = choose(id, &list("-encoders")?)?;
        if fmt.id == "prores-mxf" {
            ensure!(
                advertised(&list("-muxers")?, "E", "mxf"),
                "FFmpeg собран без контейнера MXF. Выберите ProRes MOV."
            );
        }
        Ok(Self(Some((executable, fmt))))
    }

    pub(super) fn id(&self) -> &str {
        self.0.as_ref().map_or("png", |(_, f)| f.id)
    }

    pub(super) fn output_name(&self, stem: &str) -> String {
        self.0
            .as_ref()
            .map_or_else(|| stem.into(), |(_, f)| format!("{stem}.{}", f.ext))
    }

    pub(super) fn is_png(&self) -> bool {
        self.0.is_none()
    }

    pub(super) fn encode(
        &self,
        frames: &Path,
        dest: &Path,
        fps: f64,
        count: u32,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let (program, fmt) = self
            .0
            .as_ref()
            .context("Для PNG не требуется кодирование FFmpeg.")?;
        let mut cmd = Command::new(program);
        // A literal '%' in a user-selected directory must not become an image2 pattern.
        cmd.current_dir(frames)
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-n",
                "-f",
                "image2",
                "-framerate",
            ])
            .arg(fps.to_string())
            .args(["-start_number", "0", "-i", "frame_%05d.png", "-frames:v"])
            .arg(count.to_string())
            .args(["-an", "-c:v", fmt.codec, "-vf"])
            .arg(format!("scale=iw:ih,format={}", fmt.pixels))
            // '+' rejects an encoder fallback that would silently strip the alpha channel.
            .arg("-pix_fmt")
            .arg(format!("+{}", fmt.pixels))
            .args(fmt.args)
            .arg(dest);
        let result = run_process(cmd, cancel, Duration::from_secs(600));
        if fmt.id == "prores-mxf" {
            result.context("Не удалось записать ProRes 4444 в MXF с исходной частотой кадров. Поддержка зависит от сборки FFmpeg и параметров MXF. Альтернатива: ProRes MOV.")?;
        } else {
            result?;
        }
        Ok(())
    }
}

fn drain(mut stream: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut tail = Vec::new();
    let mut truncated = false;
    let mut buf = [0; 8192];
    loop {
        let n = match stream.read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        if n == 0 {
            return Ok((tail, truncated));
        }
        let excess = (tail.len() + n).saturating_sub(limit);
        truncated |= excess > 0;
        if n >= limit {
            tail.clear();
            tail.extend_from_slice(&buf[n - limit..n]);
        } else {
            tail.drain(..excess);
            tail.extend_from_slice(&buf[..n]);
        }
    }
}

fn run_process(mut command: Command, cancel: &AtomicBool, timeout: Duration) -> Result<String> {
    check_cancel(cancel)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Не удалось запустить FFmpeg.")?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let out = thread::spawn(move || drain(stdout, 512 * 1024));
    let err = thread::spawn(move || drain(stderr, 4000));
    let start = Instant::now();
    let result = (|| -> Result<_> {
        loop {
            check_cancel(cancel)?;
            ensure!(
                start.elapsed() < timeout,
                "FFmpeg превысил ограничение времени ({} с).",
                timeout.as_secs()
            );
            if let Some(status) = child
                .try_wait()
                .context("Не удалось получить состояние FFmpeg.")?
            {
                if out.is_finished() && err.is_finished() {
                    return Ok(status);
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
    })();
    let status = match result {
        Ok(status) => status,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            // Wrappers may leave inherited pipe handles in another process; never block cancellation on those.
            return Err(e);
        }
    };
    let (out, truncated) = out
        .join()
        .map_err(|_| anyhow!("Не удалось прочитать вывод FFmpeg."))?
        .context("Не удалось прочитать вывод FFmpeg.")?;
    let (err, _) = err
        .join()
        .map_err(|_| anyhow!("Не удалось прочитать ошибки FFmpeg."))?
        .context("Не удалось прочитать ошибки FFmpeg.")?;
    if !status.success() {
        let details = String::from_utf8_lossy(&err);
        if details.trim().is_empty() {
            bail!("FFmpeg завершился с ошибкой: {status}.");
        }
        bail!("FFmpeg: {}", details.trim());
    }
    ensure!(!truncated, "Вывод FFmpeg превышает допустимый размер.");
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::output::Scratch;
    use std::{env, fs, io::Write, sync::atomic::Ordering};

    #[test]
    fn exact_encoders_and_auto_priority() {
        let mut list = String::from(" V..... prores_ks_vulkan foo prores_ks\n A..... qtrle audio\n V..... libvpx-vp90 misleading libvpx-vp9");
        assert!(choose("auto", &list).is_err());
        for (codec, expected) in [
            ("libvpx", "webm-vp8"),
            ("qtrle", "qtrle-mov"),
            ("libvpx-vp9", "webm-vp9"),
            ("prores_ks", "prores-mov"),
        ] {
            list.push_str(&format!("\n VFS..D {codec} test encoder"));
            assert_eq!(choose("auto", &list).unwrap().id, expected);
        }
        assert!(choose("webm-vp8", " V....D libvpx-vp9 supports libvpx").is_err());
        let vp8 = choose("webm-vp8", &list).unwrap();
        assert_eq!(vp8.pixels, "yuva420p");
        assert!(vp8
            .args
            .windows(2)
            .any(|pair| pair == ["-auto-alt-ref", "0"]));
        assert_eq!(choose("prores-mxf", &list).unwrap().pixels, "yuva444p10le");
        assert!(advertised(" E mxf MXF container", "E", "mxf"));
        assert!(!advertised(" E mxf_opatom mxf", "E", "mxf"));
        assert!(choose("avi", &list).is_err());
    }

    const MODE: &str = "TGSBOOM_ENGINE_SUBPROCESS_TEST_MODE";
    const READY: &str = "TGSBOOM_ENGINE_SUBPROCESS_TEST_READY";

    #[test]
    #[ignore = "invoked as a child by the subprocess tests"]
    fn child_fixture() {
        match env::var(MODE).as_deref() {
            Ok("flood") => {
                let chunk = [b'z'; 8192];
                let (mut stdout, mut stderr) = (io::stdout().lock(), io::stderr().lock());
                for _ in 0..256 {
                    stdout.write_all(&chunk).unwrap();
                    stderr.write_all(&chunk).unwrap();
                }
                stderr.write_all(b"last diagnostic marker").unwrap();
                stdout.flush().unwrap();
                stderr.flush().unwrap();
                std::process::exit(7);
            }
            Ok("sleep") => {
                if let Some(ready) = env::var_os(READY) {
                    fs::write(ready, b"ready").unwrap();
                }
                thread::sleep(Duration::from_secs(30));
            }
            _ => (),
        }
    }

    fn child(mode: &str) -> Command {
        let mut cmd = Command::new(env::current_exe().unwrap());
        cmd.args([
            "--ignored",
            "--exact",
            "engine::ffmpeg::tests::child_fixture",
            "--nocapture",
        ])
        .env(MODE, mode)
        .env_remove(READY);
        cmd
    }

    #[test]
    fn drains_both_pipes_without_losing_last_error() {
        let e = run_process(
            child("flood"),
            &AtomicBool::new(false),
            Duration::from_secs(15),
        )
        .unwrap_err()
        .to_string();
        assert!(e.ends_with("last diagnostic marker"), "{e}");
        assert!(e.len() < 4100);
    }

    #[test]
    fn stops_process_on_deadline_or_cancellation() {
        let cancel = AtomicBool::new(false);
        let e = run_process(child("sleep"), &cancel, Duration::from_millis(150))
            .unwrap_err()
            .to_string();
        assert!(e.contains("ограничение времени"), "{e}");
        let dir = Scratch::new(&env::temp_dir()).unwrap();
        let ready = dir.0.join("ready");
        let mut cmd = child("sleep");
        cmd.env(READY, &ready);
        let e = thread::scope(|s| {
            let running = s.spawn(|| run_process(cmd, &cancel, Duration::from_secs(15)));
            let start = Instant::now();
            while !ready.exists() && start.elapsed() < Duration::from_secs(8) {
                thread::sleep(Duration::from_millis(10));
            }
            cancel.store(true, Ordering::Release);
            let result = running.join().unwrap();
            assert!(ready.is_file(), "child never started");
            result.unwrap_err().to_string()
        });
        assert!(e.contains("отменена"), "{e}");
    }
}
