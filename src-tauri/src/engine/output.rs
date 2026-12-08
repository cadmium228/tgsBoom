use anyhow::{anyhow, bail, ensure, Context, Result};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use uuid::Uuid;

use super::{check_cancel, input::MAX_FRAMES};

pub(super) fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("Не удалось проверить путь {}", path.display())),
    }
}

fn link_like(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions can redirect a whole output tree without being symbolic links.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub(super) fn regular(meta: &Metadata) -> bool {
    meta.is_file() && !link_like(meta)
}

pub(super) fn child_directory(parent: &Path, name: &str) -> Result<PathBuf> {
    let dir = parent.join(name);
    match fs::create_dir(&dir) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => {
            return Err(e).with_context(|| format!("Не удалось создать каталог {}", dir.display()))
        }
    }
    let meta = fs::symlink_metadata(&dir).context("Не удалось проверить каталог результата.")?;
    ensure!(
        meta.is_dir() && !link_like(&meta),
        "Вместо каталога результата обнаружена ссылка или файл: {}",
        dir.display()
    );
    Ok(dir)
}

pub(super) struct Scratch(pub PathBuf);

impl Scratch {
    pub(super) fn new(parent: &Path) -> Result<Self> {
        loop {
            let path = parent.join(format!(".tgsboom-{}.tmp", Uuid::new_v4()));
            #[cfg(unix)]
            let created = {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new().mode(0o700).create(&path)
            };
            #[cfg(not(unix))]
            let created = fs::create_dir(&path);
            match created {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(e).with_context(|| {
                        format!(
                            "Не удалось создать временный каталог в {}",
                            parent.display()
                        )
                    })
                }
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn publish_file(staged: &Path, dest: &Path, overwrite: bool) -> Result<bool> {
    ensure!(
        metadata(staged)?.is_some_and(|m| regular(&m) && m.len() > 0),
        "Не создан непустой файл результата."
    );
    if !overwrite {
        return publish_new(staged, dest);
    }
    if let Some(meta) = metadata(dest)? {
        ensure!(
            regular(&meta),
            "Нельзя заменить файл по этому пути: {}",
            dest.display()
        );
    }
    fs::rename(staged, dest).with_context(|| format!("Не удалось сохранить {}", dest.display()))?;
    Ok(true)
}

fn publish_new(staged: &Path, dest: &Path) -> Result<bool> {
    match rename_new(staged, dest) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists || metadata(dest)?.is_some() => {
            Ok(false)
        }
        Err(e) => {
            Err(e).with_context(|| format!("Не удалось сохранить {} без замены", dest.display()))
        }
    }
}

fn check_frame(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).context("Не удалось проверить PNG-кадр.")?;
    ensure!(
        regular(&meta),
        "Кадр не является обычным файлом: {}",
        path.display()
    );
    let mut signature = [0; 8];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut signature))
        .context("Не удалось прочитать PNG-кадр.")?;
    ensure!(
        &signature == b"\x89PNG\r\n\x1a\n",
        "Неверная сигнатура PNG: {}",
        path.display()
    );
    Ok(())
}

pub(super) fn frame_count(dir: &Path, cancel: &AtomicBool) -> Result<u32> {
    let meta = fs::symlink_metadata(dir).context("Не удалось проверить каталог PNG.")?;
    ensure!(
        meta.is_dir() && !link_like(&meta),
        "Ожидается каталог PNG-кадров, а не файл или ссылка: {}",
        dir.display()
    );
    let mut count = 0;
    let mut largest = 0;
    for entry in fs::read_dir(dir).context("Не удалось прочитать каталог PNG.")?
    {
        check_cancel(cancel)?;
        let entry = entry.context("Не удалось прочитать имя PNG-кадра.")?;
        let file = entry.file_name();
        let index = file
            .to_str()
            .and_then(|s| s.strip_prefix("frame_"))
            .and_then(|s| s.strip_suffix(".png"))
            .filter(|digits| digits.len() == 5 && digits.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse::<u32>().ok());
        let index = index.filter(|n| *n < MAX_FRAMES).ok_or_else(|| {
            anyhow!(
                "В каталоге есть посторонний файл: {}",
                entry.path().display()
            )
        })?;
        check_frame(&entry.path())?;
        largest = largest.max(index);
        count += 1;
    }
    ensure!(
        count > 0 && count == largest + 1,
        "Каталог не содержит непрерывной последовательности frame_00000.png, …"
    );
    Ok(count)
}

pub(super) fn publish_sequence(
    staged: &Path,
    dest: &Path,
    overwrite: bool,
    cancel: &AtomicBool,
    warn: impl Fn(String),
) -> Result<bool> {
    check_cancel(cancel)?;
    if publish_new(staged, dest)? {
        return Ok(true);
    }
    if !overwrite {
        return Ok(false);
    }
    frame_count(dest, cancel)
        .context("Замена разрешена только для ранее созданной последовательности PNG.")?;
    let backup = dest.with_file_name(format!(".tgsboom-{}.previous", Uuid::new_v4()));
    check_cancel(cancel)?;
    rename_new(dest, &backup).context("Не удалось отложить прежнюю последовательность PNG.")?;
    // A backup is never owned by Scratch: on a failed rollback it must survive cleanup.
    let replacement = (|| -> Result<u32> {
        let count = frame_count(&backup, cancel)?;
        check_cancel(cancel)?;
        rename_new(staged, dest)
            .context("Не удалось опубликовать новую последовательность PNG.")?;
        Ok(count)
    })();
    let count = match replacement {
        Ok(count) => count,
        Err(e) => {
            if let Err(restore) = rename_new(&backup, dest) {
                bail!(
                    "{e:#} Прежняя последовательность сохранена в {}: {restore}",
                    backup.display()
                );
            }
            return Err(e);
        }
    };
    let cleanup = (|| -> Result<()> {
        for i in 0..count {
            let path = backup.join(format!("frame_{i:05}.png"));
            check_frame(&path)?;
            fs::remove_file(path)?;
        }
        // remove_dir refuses unexpected entries; never recurse through a previous output.
        fs::remove_dir(&backup)?;
        Ok(())
    })();
    if let Err(e) = cleanup {
        warn(format!(
            "Новые кадры сохранены. Не удалось очистить резервную папку {}: {e:#}",
            backup.display()
        ));
    }
    Ok(true)
}

// std::fs::rename may silently replace an entry created after a preflight check.
#[cfg(windows)]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let invalid =
            || io::Error::new(io::ErrorKind::InvalidInput, "Некорректный путь результата.");
        let parent = path.parent().ok_or_else(invalid)?.canonicalize()?;
        let mut units: Vec<_> = parent
            .join(path.file_name().ok_or_else(invalid)?)
            .as_os_str()
            .encode_wide()
            .collect();
        if units.contains(&0) {
            return Err(invalid());
        }
        units.push(0);
        Ok(units)
    }
    let (from, to) = (wide(from)?, wide(to)?);
    // Both UTF-16 paths are NUL-terminated; zero flags disallow replacement and cross-volume copying.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::{
        ffi::{c_char, c_int, c_uint, CString},
        os::unix::ffi::OsStrExt,
    };
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    #[cfg(target_os = "linux")]
    let result = {
        unsafe extern "C" {
            fn renameat2(
                fd1: c_int,
                src: *const c_char,
                fd2: c_int,
                dst: *const c_char,
                flags: c_uint,
            ) -> c_int;
        }
        // AT_FDCWD, RENAME_NOREPLACE; both C strings live through the call.
        unsafe { renameat2(-100, from.as_ptr(), -100, to.as_ptr(), 1) }
    };
    #[cfg(target_os = "macos")]
    let result = {
        unsafe extern "C" {
            fn renamex_np(src: *const c_char, dst: *const c_char, flags: c_uint) -> c_int;
        }
        // RENAME_EXCL; both C strings live through the call.
        unsafe { renamex_np(from.as_ptr(), to.as_ptr(), 4) }
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn rename_new(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Платформа не поддерживает безопасную публикацию без замены.",
    ))
}
