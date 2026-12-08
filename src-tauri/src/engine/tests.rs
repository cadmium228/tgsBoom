use super::*;
use anyhow::bail;
use flate2::{write::GzEncoder, Compression};
use serde_json::json;
use std::{cell::RefCell, io::Write, sync::Barrier, thread};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x10\x00\x00\x00\x10\x08\x06\x00\x00\x00\x1f\xf3\xff\x61\x00\x00\x00\x09pHYs\x00\x00\x00\x01\x00\x00\x00\x01\x00\x4f\x25\xc4\xd6\x00\x00\x00\x1eIDAT\x78\x9c\x63\xfc\xcf\xc0\x60\xcf\x40\x01\x60\x61\xa0\x10\xb0\x8c\x1a\x30\x6a\xc0\xa8\x01\x83\xc4\x00\x00\x8c\x30\x01\x7c\x2d\x99\x61\x64\x00\x00\x00\x00IEND\xae\x42\x60\x82";

fn temp() -> Scratch {
    Scratch::new(&std::env::temp_dir()).unwrap()
}
fn flag() -> AtomicBool {
    AtomicBool::new(false)
}
fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}
fn request(dir: &Path) -> JobRequest {
    JobRequest {
        token: "123:test".into(),
        sticker_set: "https://t.me/addstickers/Animals".into(),
        output_root: dir.join("output %05d"),
        format_id: "png".into(),
        overwrite: false,
        ffmpeg_path: None,
        scale: 1,
        fps: 0,
    }
}
fn entries(dir: &Path) -> Vec<String> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    files
}

#[test]
fn telegram_names_and_urls() {
    for (value, expected) in [
        ("  Animals_1  ", "Animals_1"),
        ("https://t.me/addstickers/Animals_1", "Animals_1"),
        (
            "https://www.t.me/ADDSTICKERS/Animals%5F1/?ignored=yes",
            "Animals_1",
        ),
        ("https://telegram.me/addstickers/Pack123", "Pack123"),
        ("tg://addstickers?set=P%61ck_2", "Pack_2"),
    ] {
        assert_eq!(extract_set_name(value).unwrap(), expected);
    }
    for value in [
        "",
        "  ",
        "bad-name",
        "Имя",
        "http://t.me/addstickers/Animals",
        "https://example.com/addstickers/A",
        "https://t.me@other.test/addstickers/A",
        "https://t.me/stickers/A",
        "https://t.me/addstickers/",
        "https://t.me/addstickers/A/B",
        "https://t.me/addstickers/A%2FB",
        "tg://wrong?set=Animals",
        "tg://addstickers?set=bad-name",
        "tg://addstickers?set=",
    ] {
        assert!(extract_set_name(value).is_err(), "{value}");
    }
    assert!(extract_set_name(&"a".repeat(64)).is_ok());
    assert!(extract_set_name(&"a".repeat(65)).is_err());
}

#[test]
fn safe_path_components_keep_unicode_and_reject_devices() {
    for (input, expected) in [
        ("normal.txt", "normal.txt"),
        ("a<b>c.txt", "a_b_c.txt"),
        ("  many   spaces  ", "many spaces"),
        ("trailing. ", "trailing"),
        ("...", "sticker"),
        ("CON", "_CON"),
        ("lpt1.txt", "_lpt1.txt"),
        ("com9.backup.txt", "_com9.backup.txt"),
        ("LPT²", "_LPT²"),
        ("con .dat", "_con .dat"),
        ("тест", "тест"),
    ] {
        assert_eq!(safe_stem(input), expected);
    }
    let bad = "<>:\"/\\|?*\0";
    assert_eq!(safe_stem(bad), "_".repeat(bad.len()));
    let stem = safe_stem(&"\u{1f43e}".repeat(300));
    assert!(stem.len() <= 240 && stem.encode_utf16().count() + 5 <= 255);
    assert!(!safe_stem(&format!("{}.X", "x".repeat(115))).ends_with('.'));
}

#[test]
fn quality_scales_vectors_and_resamples_frames() {
    let animation = Animation::from_data(json!({
        "w": 320, "h": 240, "fr": 30, "ip": 0, "op": 3, "layers": []
    }))
    .unwrap();
    let (source, fps) = render_spec(&animation, 1, 0).unwrap();
    assert_eq!((source.width, source.height, source.frames), (320, 240, 3));
    assert_eq!((source.frame_step, fps), (1.0, 30.0));

    let (double, fps) = render_spec(&animation, 2, 60).unwrap();
    assert_eq!((double.width, double.height, double.frames), (640, 480, 6));
    assert_eq!((double.frame_step, fps), (0.5, 60.0));

    let (maximum, fps) = render_spec(&animation, 0, 120).unwrap();
    assert_eq!((maximum.width, maximum.height), (3840, 2880));
    assert_eq!((maximum.frames, maximum.frame_step, fps), (12, 0.25, 120.0));

    let long = Animation::from_data(json!({
        "w": 512, "h": 512, "fr": 1, "ip": 0, "op": 1800, "layers": []
    }))
    .unwrap();
    assert!(render_spec(&long, 1, 120).is_err());
    assert!(render_spec(&animation, 3, 0).is_err());
    assert!(render_spec(&animation, 1, 24).is_err());
}

#[test]
fn bounded_lottie_and_timing() {
    let dir = temp();
    let path = dir.0.join("file.tgs");
    let raw = br#"{"w":320.0,"h":240,"fr":29.97,"ip":2,"op":12.2,"layers":[]}"#;
    let mut members = gzip(&raw[..18]);
    members.extend(gzip(&raw[18..]));
    for data in [raw.to_vec(), gzip(raw), members.clone()] {
        fs::write(&path, data).unwrap();
        let a = Animation::load(&path, &flag()).unwrap();
        assert_eq!((a.width, a.height, a.frames, a.fps), (320, 240, 11, 29.97));
        assert_eq!(a.data["ip"], 2);
        assert!(Animation::load_bounded(&path, &flag(), 1024, 10).is_err());
        assert!(Animation::load_bounded(&path, &flag(), 2, 1024).is_err());
    }
    members.truncate(members.len() - 2);
    for broken in [
        members,
        vec![0x1f, 0x8b, 0],
        vec![0xff],
        b"{broken".to_vec(),
    ] {
        fs::write(&path, broken).unwrap();
        assert!(Animation::load(&path, &flag()).is_err());
    }
    let a = Animation::from_data(json!({"op":2})).unwrap();
    assert_eq!((a.width, a.height, a.frames, a.fps), (512, 512, 2, 60.0));
    for invalid in [
        json!([]),
        Value::Null,
        json!(42),
        json!({}),
        json!({"w":true,"op":1}),
        json!({"w":0,"op":1}),
        json!({"h":4097,"op":1}),
        json!({"fr":0,"op":1}),
        json!({"fr":121,"op":1}),
        json!({"fr":null,"op":1}),
        json!({"ip":-1,"op":1}),
        json!({"ip":2,"op":2}),
        json!({"ip":3,"op":2}),
        json!({"op":1800.01}),
    ] {
        assert!(Animation::from_data(invalid.clone()).is_err(), "{invalid}");
    }
    assert!(Animation::from_data(json!({"w":4096,"h":1,"fr":120,"op":1800})).is_ok());
}

type Row<'a> = (&'a str, &'a str, bool);
struct FakeTelegram<'a> {
    rows: &'a [Row<'a>],
    downloads: &'a RefCell<Vec<(String, PathBuf)>>,
}
impl Source for FakeTelegram<'_> {
    fn stickers(&self, name: &str, _: &AtomicBool) -> Result<Vec<Sticker>> {
        assert_eq!(name, "Animals");
        Ok(self
            .rows
            .iter()
            .map(|&(id, emoji, is_animated)| Sticker {
                file_id: id.into(),
                emoji: emoji.into(),
                is_animated,
            })
            .collect())
    }
    fn download(&self, id: &str, path: &Path, cancel: &AtomicBool) -> Result<()> {
        self.downloads.borrow_mut().push((id.into(), path.into()));
        match id {
            "network-error" => {
                fs::write(path, b"incomplete")?;
                bail!("Ошибка тестовой загрузки 123%3Atest");
            }
            "cancel-download" => {
                fs::write(path, b"partial")?;
                cancel.store(true, Ordering::Release);
            }
            "bad-tgs" => fs::write(path, b"invalid")?,
            _ => fs::write(
                path,
                gzip(
                    json!({"nm":id,"w":16,"h":16,"ip":2,"op":3.5,"fr":29.97})
                        .to_string()
                        .as_bytes(),
                ),
            )?,
        }
        Ok(())
    }
}

#[derive(Default)]
struct FakeRenderer(RefCell<Vec<(String, PathBuf)>>);
impl Renderer for FakeRenderer {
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
        let name = data["nm"].as_str().unwrap_or_default();
        self.0.borrow_mut().push((name.into(), dir.into()));
        assert_eq!((width, height, frame_step), (16, 16, 1.0));
        assert!(entries(dir).is_empty());
        for i in 0..frames {
            if name == "incomplete" && i > 0 {
                break;
            }
            fs::write(dir.join(format!("frame_{i:05}.png")), PNG)?;
            progress(i + 1);
            if name == "render-error" {
                bail!("Ошибка тестового рендера");
            }
            if name == "cancel-render" {
                cancel.store(true, Ordering::Release);
                break;
            }
        }
        Ok(())
    }
}

#[test]
fn batch_filters_numbers_continues_and_stages_on_destination() {
    let dir = temp();
    let request = request(&dir.0);
    let downloads = RefCell::default();
    let events = RefCell::new(Vec::new());
    let renderer = FakeRenderer::default();
    let rows = [
        ("static", "unused", false),
        ("network-error", "a", true),
        ("bad-tgs", "b", true),
        ("video", "unused", false),
        ("render-error", "c", true),
        ("incomplete", "d", true),
        ("ok", "a:/b", true),
        ("", "missing", true),
    ];
    let report = run_batch(
        &request,
        &renderer,
        &flag(),
        &|p| events.borrow_mut().push(p),
        || {
            Ok(FakeTelegram {
                rows: &rows,
                downloads: &downloads,
            })
        },
    )
    .unwrap();
    assert_eq!(
        (
            report.converted,
            report.failed,
            report.skipped,
            report.cancelled
        ),
        (1, 5, 0, false)
    );
    let cache = report.output_dir.join("tgs");
    let videos = report.output_dir.join("video");
    assert_eq!(entries(&cache), ["003_c.tgs", "004_d.tgs", "005_a__b.tgs"]);
    assert_eq!(entries(&videos), ["005_a__b"]);
    assert_eq!(
        entries(&videos.join("005_a__b")),
        ["frame_00000.png", "frame_00001.png"]
    );
    for (_, path) in downloads.borrow().iter() {
        assert_eq!(path.parent().unwrap().parent().unwrap(), cache);
    }
    for (_, path) in renderer.0.borrow().iter() {
        assert_eq!(path.parent().unwrap().parent().unwrap(), videos);
    }
    let events = events.into_inner();
    assert!(events.iter().any(|p| p.stage == "frames"
        && p.current == 2
        && p.total == 2
        && p.sticker == "005_a__b.tgs"));
    assert!(events.iter().any(|p| p.message.contains("<скрыто>")));
    assert!(events.iter().all(|p| !p.message.contains("123%3Atest")));
    let last = events.last().unwrap();
    assert_eq!((&*last.stage, last.current, last.total), ("done", 6, 6));
}

#[test]
fn reuses_cached_sources_skips_outputs_and_preserves_cache_on_bad_overwrite() {
    let dir = temp();
    let mut request = request(&dir.0);
    let downloads = RefCell::default();
    let renderer = FakeRenderer::default();
    let batch = |req: &JobRequest, id: &str| {
        let rows = [(id, "fire", true)];
        run_batch(req, &renderer, &flag(), &|_| {}, || {
            Ok(FakeTelegram {
                rows: &rows,
                downloads: &downloads,
            })
        })
        .unwrap()
    };
    let report = batch(&request, "ok");
    let cache = report.output_dir.join("tgs/001_fire.tgs");
    let dest = report.output_dir.join("video/001_fire");
    let cached = fs::read(&cache).unwrap();
    assert_eq!(batch(&request, "network-error").skipped, 1);
    assert_eq!(renderer.0.borrow().len(), 1);
    fs::rename(&dest, dir.0.join("old")).unwrap();
    assert_eq!(batch(&request, "network-error").converted, 1);
    assert_eq!(downloads.borrow().len(), 1);
    request.overwrite = true;
    assert_eq!(batch(&request, "bad-tgs").failed, 1);
    assert_eq!(fs::read(&cache).unwrap(), cached);
    assert_eq!(fs::read(dest.join("frame_00000.png")).unwrap(), PNG);
    assert_eq!(entries(cache.parent().unwrap()), ["001_fire.tgs"]);
}

#[test]
fn cancellation_returns_partial_counts_without_partial_publications() {
    for (id, cached_second) in [("cancel-download", false), ("cancel-render", true)] {
        let dir = temp();
        let request = request(&dir.0);
        let downloads = RefCell::default();
        let events = RefCell::new(Vec::new());
        let rows = [
            ("ok", "one", true),
            (id, "two", true),
            ("not-reached", "three", true),
        ];
        let report = run_batch(
            &request,
            &FakeRenderer::default(),
            &flag(),
            &|p| events.borrow_mut().push(p),
            || {
                Ok(FakeTelegram {
                    rows: &rows,
                    downloads: &downloads,
                })
            },
        )
        .unwrap();
        assert_eq!(
            (
                report.converted,
                report.skipped,
                report.failed,
                report.cancelled
            ),
            (1, 0, 0, true)
        );
        assert_eq!(entries(&report.output_dir.join("video")), ["001_one"]);
        let cache = entries(&report.output_dir.join("tgs"));
        assert_eq!(cache.len(), if cached_second { 2 } else { 1 });
        assert!(!cache.iter().any(|name| name.starts_with('.')));
        assert_eq!(downloads.borrow().len(), 2);
        assert_eq!(events.borrow().last().unwrap().stage, "done");
    }
}

#[test]
fn no_animated_stickers_need_no_ffmpeg_or_directory() {
    let dir = temp();
    let mut req = request(&dir.0);
    req.format_id = "auto".into();
    let downloads = RefCell::default();
    let report = run_batch(&req, &FakeRenderer::default(), &flag(), &|_| {}, || {
        Ok(FakeTelegram {
            rows: &[("static", "", false)],
            downloads: &downloads,
        })
    })
    .unwrap();
    assert_eq!((report.failed, report.converted, report.skipped), (0, 0, 0));
    assert!(!req.output_root.exists());
}

fn offline_input(dir: &Path) -> PathBuf {
    let path = dir.join("Первый.v2.tgs");
    fs::write(&path, br#"{"w":16,"h":16,"op":2}"#).unwrap();
    path
}

#[test]
fn offline_uses_original_stem_without_token_or_ffmpeg() {
    let dir = temp();
    let path = offline_input(&dir.0);
    let mut req = request(&dir.0);
    req.token.clear();
    req.sticker_set.clear();
    let report = run_file(&path, &req, &FakeRenderer::default(), &flag(), &|_| {}).unwrap();
    assert_eq!((report.converted, report.failed), (1, 0));
    assert_eq!(report.output_dir, req.output_root);
    assert_eq!(entries(&report.output_dir), ["Первый.v2"]);
    req.format_id = "webm-vp9".into();
    let err = run_file(&path, &req, &FakeRenderer::default(), &flag(), &|_| {})
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("FFmpeg") && err.contains("PNG"));
}

#[test]
fn png_overwrite_requires_only_contiguous_regular_generated_frames() {
    let dir = temp();
    let input = offline_input(&dir.0);
    let mut req = request(&dir.0);
    req.overwrite = true;
    let dest = req.output_root.join("Первый.v2");
    fs::create_dir_all(&dest).unwrap();
    let run = || run_file(&input, &req, &FakeRenderer::default(), &flag(), &|_| {}).unwrap();
    assert_eq!(run().failed, 1); // An empty directory is not a previous sequence.
    fs::write(dest.join("personal.txt"), b"keep").unwrap();
    fs::write(dest.join("frame_00000.png"), PNG).unwrap();
    assert_eq!(run().failed, 1);
    assert_eq!(fs::read(dest.join("personal.txt")).unwrap(), b"keep");
    fs::remove_file(dest.join("personal.txt")).unwrap();
    fs::create_dir(dest.join("frame_00001.png")).unwrap();
    assert_eq!(run().failed, 1);
    fs::remove_dir(dest.join("frame_00001.png")).unwrap();
    fs::write(dest.join("frame_00002.png"), PNG).unwrap();
    assert_eq!(run().failed, 1);
    fs::write(dest.join("frame_00001.png"), b"not generated").unwrap();
    assert_eq!(run().failed, 1);
    assert_eq!(
        fs::read(dest.join("frame_00001.png")).unwrap(),
        b"not generated"
    );
    fs::write(dest.join("frame_00001.png"), PNG).unwrap();
    assert_eq!(run().converted, 1);
    assert_eq!(entries(&dest), ["frame_00000.png", "frame_00001.png"]);
    assert_eq!(entries(&req.output_root), ["Первый.v2"]);
}

#[test]
fn a_directory_created_during_render_is_not_replaced() {
    let dir = temp();
    let input = offline_input(&dir.0);
    let req = request(&dir.0);
    let dest = req.output_root.join("Первый.v2");
    let report = run_file(&input, &req, &FakeRenderer::default(), &flag(), &|p| {
        if p.stage == "frames" && p.current == 1 {
            fs::create_dir(&dest).unwrap();
        }
    })
    .unwrap();
    assert_eq!((report.skipped, report.failed, report.converted), (1, 0, 0));
    assert!(entries(&dest).is_empty());
    assert_eq!(entries(&req.output_root), ["Первый.v2"]);
}

#[test]
fn concurrent_file_publication_has_one_winner() {
    let dir = temp();
    let dest = dir.0.join("result.webm");
    let first = dir.0.join("first");
    let second = dir.0.join("second");
    fs::write(&first, b"one").unwrap();
    fs::write(&second, b"two").unwrap();
    let barrier = Barrier::new(2);
    let publish = |p: &Path| {
        barrier.wait();
        output::publish_file(p, &dest, false).unwrap()
    };
    let (a, b) = thread::scope(|s| {
        let a = s.spawn(|| publish(&first));
        let b = publish(&second);
        (a.join().unwrap(), b)
    });
    assert_ne!(a, b);
    assert_eq!(fs::read(&dest).unwrap(), if a { b"one" } else { b"two" });
}

#[cfg(windows)]
#[test]
fn windows_junction_cannot_be_an_output_or_a_cache_directory() {
    use std::{os::windows::process::CommandExt, process::Command};
    let dir = temp();
    let real = dir.0.join("real");
    fs::create_dir(&real).unwrap();
    fs::write(real.join("frame_00000.png"), PNG).unwrap();
    let powershell = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let junction = dir.0.join("junction");
    let created = Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:TGS_TEST_JUNCTION -Target $env:TGS_TEST_TARGET | Out-Null"])
        .env("TGS_TEST_JUNCTION", &junction)
        .env("TGS_TEST_TARGET", &real)
        .creation_flags(0x08000000)
        .output()
        .unwrap();
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    assert!(child_directory(&dir.0, "junction").is_err());
    assert!(output::frame_count(&junction, &flag()).is_err());
    let staged = child_directory(&dir.0, "staged").unwrap();
    fs::write(staged.join("frame_00000.png"), PNG).unwrap();
    assert!(output::publish_sequence(&staged, &junction, true, &flag(), |_| {}).is_err());
    assert_eq!(fs::read(real.join("frame_00000.png")).unwrap(), PNG);
    fs::remove_dir(junction).unwrap();
}

#[cfg(unix)]
#[test]
fn symlinked_frames_and_cache_directories_are_not_followed() {
    use std::os::unix::fs::symlink;
    let dir = temp();
    let input = offline_input(&dir.0);
    let mut req = request(&dir.0);
    req.overwrite = true;
    let dest = req.output_root.join("Первый.v2");
    fs::create_dir_all(&dest).unwrap();
    let other = dir.0.join("other.png");
    fs::write(&other, PNG).unwrap();
    symlink(&other, dest.join("frame_00000.png")).unwrap();
    assert_eq!(
        run_file(&input, &req, &FakeRenderer::default(), &flag(), &|_| {})
            .unwrap()
            .failed,
        1
    );
    assert!(dest.join("frame_00000.png").is_symlink());
    assert_eq!(fs::read(other).unwrap(), PNG);
    let pack = req.output_root.join("Animals");
    fs::create_dir(&pack).unwrap();
    symlink(&dir.0, pack.join("tgs")).unwrap();
    let downloads = RefCell::default();
    assert!(
        run_batch(&req, &FakeRenderer::default(), &flag(), &|_| {}, || Ok(
            FakeTelegram {
                rows: &[("ok", "one", true)],
                downloads: &downloads
            }
        ))
        .is_err()
    );
    assert!(downloads.borrow().is_empty());
}
