use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

const SETTINGS_LIMIT: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub output_dir: String,
    pub last_format: String,
    pub overwrite: bool,
    pub save_token: bool,
    pub ffmpeg_path: String,
    pub resolution: u32,
    pub fps: u32,
}

impl Default for Settings {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let documents = home.join("Documents");
        let output = if documents.is_dir() { documents } else { home };
        Self {
            output_dir: output.join("tgsBoom").to_string_lossy().into_owned(),
            last_format: "auto".into(),
            overwrite: false,
            save_token: false,
            ffmpeg_path: String::new(),
            resolution: 1,
            fps: 0,
        }
    }
}

fn settings_file() -> Result<PathBuf> {
    let appdata = env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(dirs::config_dir)
        .context("Не найден каталог настроек пользователя.")?;
    Ok(appdata.join("tgsBoom").join("settings.json"))
}

impl Settings {
    pub fn load() -> Result<Self> {
        Self::load_at(&settings_file()?)
    }

    pub fn save(&self) -> Result<()> {
        self.save_at(&settings_file()?)
    }

    fn load_at(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).context("Не удалось открыть настройки."),
        };
        let mut bytes = Vec::new();
        file.take(SETTINGS_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .context("Не удалось прочитать настройки.")?;
        ensure!(
            bytes.len() <= SETTINGS_LIMIT,
            "Слишком большой файл настроек."
        );
        let mut fields: Map<String, Value> = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow!("Файл настроек должен содержать JSON-объект."))?;
        if fields
            .get("output_dir")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .is_empty()
        {
            fields.remove("output_dir");
        }
        if !matches!(
            fields.get("last_format").and_then(Value::as_str),
            Some(
                "auto"
                    | "webm-vp9"
                    | "prores-mov"
                    | "qtrle-mov"
                    | "prores-mxf"
                    | "webm-vp8"
                    | "png"
            )
        ) {
            fields.remove("last_format");
        }
        if !matches!(
            fields.get("resolution").and_then(Value::as_u64),
            Some(0 | 1 | 2 | 4)
        ) {
            fields.remove("resolution");
        }
        if !matches!(
            fields.get("fps").and_then(Value::as_u64),
            Some(0 | 60 | 120)
        ) {
            fields.remove("fps");
        }
        serde_json::from_value(Value::Object(fields))
            .map_err(|_| anyhow!("Некорректный тип параметра в настройках."))
    }

    fn save_at(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(
            bytes.len() <= SETTINGS_LIMIT,
            "Слишком большой файл настроек."
        );
        atomic_write(path, |file| {
            file.write_all(&bytes)
                .context("Не удалось записать настройки.")?;
            file.sync_all().context("Не удалось сохранить настройки.")
        })
    }
}

pub(super) fn atomic_write(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let parent = path.parent().context("Не задан каталог назначения.")?;
    fs::create_dir_all(parent).context("Не удалось создать каталог назначения.")?;
    let temp = parent.join(format!(".tgsboom-{}.tmp", Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temp)
        .context("Не удалось создать временный файл.")?;
    let result = write(&mut file);
    drop(file);
    let result = result
        .and_then(|()| fs::rename(&temp, path).context("Не удалось заменить файл назначения."));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn env_token() -> Option<String> {
    let value = env::var("TELEGRAM_BOT_TOKEN").ok()?;
    let token = value.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

#[cfg(any(windows, test))]
mod keyring {
    use anyhow::{bail, Result};

    use crate::telegram::validate_token;

    pub(super) const SERVICE: &str = "tgsBoom";
    pub(super) const ACCOUNT: &str = "telegram-bot-token";
    pub(super) const COMPOUND: &str = "telegram-bot-token@tgsBoom";

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) enum Slot {
        Free,
        Ours,
        Other,
    }

    // WinVaultKeyring reads the service first, then account@service if the owner differs.
    pub(super) fn write_target(primary: Slot, compound: Slot) -> Result<&'static str> {
        match (primary, compound) {
            (Slot::Ours, _) => Ok(SERVICE),
            (_, Slot::Ours) => Ok(COMPOUND),
            (Slot::Free, _) => Ok(SERVICE),
            (_, Slot::Free) => Ok(COMPOUND),
            _ => bail!("Имена учётных данных tgsBoom заняты другой учётной записью."),
        }
    }

    pub(super) fn decode_token(blob: &[u8]) -> Result<String> {
        // pywin32 writes UTF-16LE without a terminator. Some older vault entries contain UTF-8.
        let big_endian = blob.starts_with(&[0xfe, 0xff]);
        let bytes = blob
            .strip_prefix(&[0xff, 0xfe])
            .or_else(|| blob.strip_prefix(&[0xfe, 0xff]))
            .unwrap_or(blob);
        let (pairs, remainder) = bytes.as_chunks::<2>();
        if remainder.is_empty() {
            let units: Vec<_> = pairs
                .iter()
                .copied()
                .map(if big_endian {
                    u16::from_be_bytes
                } else {
                    u16::from_le_bytes
                })
                .collect();
            if let Ok(value) = String::from_utf16(&units) {
                let token = value.trim_end_matches('\0').trim();
                if validate_token(token).is_ok() {
                    return Ok(token.to_owned());
                }
            }
        }
        if let Ok(value) = std::str::from_utf8(blob) {
            let token = value.trim_end_matches('\0').trim();
            if validate_token(token).is_ok() {
                return Ok(token.to_owned());
            }
        }
        bail!("Сохранённый токен повреждён или имеет неверный формат.")
    }
}

#[cfg(windows)]
mod native {
    use std::{io, ptr, ptr::NonNull, slice};

    use anyhow::{ensure, Context, Result};
    use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_MAX_CREDENTIAL_BLOB_SIZE,
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    use super::keyring::{decode_token, write_target, Slot, ACCOUNT, COMPOUND, SERVICE};
    use crate::telegram::validate_token;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    struct Entry(NonNull<CREDENTIALW>);

    impl Drop for Entry {
        fn drop(&mut self) {
            unsafe {
                CredFree(self.0.as_ptr().cast());
            }
        }
    }

    impl Entry {
        fn read(target: &str) -> Result<Option<Self>> {
            let name = wide(target);
            let mut raw = ptr::null_mut();
            if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) } == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                    return Ok(None);
                }
                return Err(err).context("Не удалось прочитать Windows Credential Manager.");
            }
            Ok(Some(Self(
                NonNull::new(raw).context("Windows не вернула учётные данные.")?,
            )))
        }

        fn ours(&self) -> bool {
            let username = unsafe { self.0.as_ref().UserName };
            // CredReadW owns this NUL-terminated string; stop on the first mismatch, including NUL.
            !username.is_null()
                && ACCOUNT
                    .encode_utf16()
                    .chain(Some(0))
                    .enumerate()
                    .all(|(i, c)| unsafe { *username.add(i) == c })
        }

        fn slot(entry: Option<&Self>) -> Slot {
            match entry {
                None => Slot::Free,
                Some(e) if e.ours() => Slot::Ours,
                Some(_) => Slot::Other,
            }
        }

        fn token(&self) -> Result<Option<String>> {
            let info = unsafe { self.0.as_ref() };
            if info.CredentialBlobSize == 0 {
                return Ok(None);
            }
            ensure!(
                info.CredentialBlobSize <= CRED_MAX_CREDENTIAL_BLOB_SIZE
                    && !info.CredentialBlob.is_null(),
                "Некорректная запись Windows Credential Manager."
            );
            // The blob is length-delimited, not an aligned or NUL-terminated wide string.
            let blob = unsafe {
                slice::from_raw_parts(info.CredentialBlob, info.CredentialBlobSize as usize)
            };
            decode_token(blob).map(Some)
        }
    }

    pub fn stored_token() -> Result<Option<String>> {
        for target in [SERVICE, COMPOUND] {
            if let Some(entry) = Entry::read(target)?.filter(Entry::ours) {
                return entry.token();
            }
        }
        Ok(None)
    }

    pub fn store_token(token: &str) -> Result<()> {
        validate_token(token)?;
        let primary = Entry::slot(Entry::read(SERVICE)?.as_ref());
        let compound = Entry::slot(Entry::read(COMPOUND)?.as_ref());
        let mut target = wide(write_target(primary, compound)?);
        let mut account = wide(ACCOUNT);
        let mut blob: Vec<u16> = token.trim().encode_utf16().collect();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            UserName: account.as_mut_ptr(),
            CredentialBlob: blob.as_mut_ptr().cast(),
            CredentialBlobSize: (blob.len() * 2) as u32,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            return Err(io::Error::last_os_error())
                .context("Не удалось сохранить токен в Windows Credential Manager.");
        }
        if primary == Slot::Ours && compound == Slot::Ours {
            delete_ours(COMPOUND)?;
        }
        Ok(())
    }

    fn delete_ours(target: &str) -> Result<()> {
        if !Entry::read(target)?.is_some_and(|e| e.ours()) {
            return Ok(());
        }
        let name = wide(target);
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
                return Err(err).context("Не удалось удалить токен из Windows Credential Manager.");
            }
        }
        Ok(())
    }

    pub fn forget_token() -> Result<()> {
        let primary = delete_ours(SERVICE);
        let compound = delete_ours(COMPOUND);
        primary.and(compound)
    }
}

#[cfg(not(windows))]
mod native {
    use anyhow::{bail, Result};

    pub fn stored_token() -> Result<Option<String>> {
        Ok(None)
    }
    pub fn forget_token() -> Result<()> {
        Ok(())
    }
    pub fn store_token(_: &str) -> Result<()> {
        bail!("Сохранение токена требует Windows Credential Manager.")
    }
}

pub use native::{forget_token, store_token, stored_token};

#[cfg(test)]
pub(super) fn with_test_dir(test: impl FnOnce(&Path)) {
    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let path = env::temp_dir().join(format!("tgsboom-test-{}", Uuid::new_v4()));
    fs::create_dir(&path).unwrap();
    let dir = Dir(path);
    test(&dir.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_settings_and_older_round_trip_do_not_require_a_vault() {
        with_test_dir(|dir| {
            let path = dir.join("tgsBoom").join("settings.json");
            let defaults = Settings::load_at(&path).unwrap();
            assert_eq!(defaults, Settings::default());
            assert!(!defaults.save_token && !path.exists());
            let settings = Settings {
                output_dir: r"C:\Видео\стикеры".into(),
                last_format: "webm-vp9".into(),
                overwrite: true,
                save_token: true,
                ffmpeg_path: r"C:\tools\ffmpeg.exe".into(),
                resolution: 4,
                fps: 120,
            };
            defaults.save_at(&path).unwrap();
            settings.save_at(&path).unwrap();
            assert_eq!(Settings::load_at(&path).unwrap(), settings);
            let bytes = fs::read(&path).unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&bytes).unwrap(),
                json!({
                    "output_dir": r"C:\Видео\стикеры", "last_format": "webm-vp9", "overwrite": true,
                    "save_token": true, "ffmpeg_path": r"C:\tools\ffmpeg.exe",
                    "resolution": 4, "fps": 120
                })
            );
            assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        });
    }

    #[test]
    fn older_fallbacks_ignore_unknown_keys_but_reject_invalid_flags() {
        with_test_dir(|dir| {
            let path = dir.join("settings.json");
            for output in [json!(""), json!("  "), Value::Null, json!(42)] {
                fs::write(
                    &path,
                    json!({"output_dir":output, "last_format":"avi", "token":"ignored"})
                        .to_string(),
                )
                .unwrap();
                assert_eq!(Settings::load_at(&path).unwrap(), Settings::default());
            }
            for invalid in [json!({"resolution": 3}), json!({"resolution": "4"})] {
                fs::write(&path, invalid.to_string()).unwrap();
                assert_eq!(Settings::load_at(&path).unwrap(), Settings::default());
            }
            for invalid in [json!({"fps": 90}), json!({"fps": "120"})] {
                fs::write(&path, invalid.to_string()).unwrap();
                assert_eq!(Settings::load_at(&path).unwrap(), Settings::default());
            }
            for name in ["overwrite", "save_token"] {
                for invalid in [json!(0), json!(1), json!("true"), Value::Null] {
                    fs::write(&path, json!({ (name): invalid }).to_string()).unwrap();
                    assert!(Settings::load_at(&path).is_err());
                }
            }
            for invalid in ["{bad", "[]", "null", "\"text\""] {
                fs::write(&path, invalid).unwrap();
                assert!(Settings::load_at(&path).is_err());
            }
        });
    }

    #[test]
    fn size_and_write_failures_preserve_the_previous_file() {
        with_test_dir(|dir| {
            let path = dir.join("settings.json");
            fs::write(&path, vec![b' '; SETTINGS_LIMIT + 1]).unwrap();
            assert!(Settings::load_at(&path).is_err());
            fs::write(&path, b"previous").unwrap();
            let too_large = Settings {
                output_dir: "x".repeat(SETTINGS_LIMIT),
                ..Settings::default()
            };
            assert!(too_large.save_at(&path).is_err());
            let result = atomic_write(&path, |file| {
                file.write_all(b"unfinished")?;
                Err(anyhow!("simulated write failure"))
            });
            assert!(result.is_err());
            assert_eq!(fs::read(&path).unwrap(), b"previous");
            assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        });
    }

    #[test]
    fn keyring_targets_preserve_foreign_accounts() {
        use keyring::{write_target, Slot::*, ACCOUNT, COMPOUND, SERVICE};
        assert_eq!(SERVICE, "tgsBoom");
        assert_eq!(ACCOUNT, "telegram-bot-token");
        assert_eq!(COMPOUND, format!("{ACCOUNT}@{SERVICE}"));
        for compound in [Free, Ours, Other] {
            assert_eq!(write_target(Ours, compound).unwrap(), SERVICE);
        }
        assert_eq!(write_target(Free, Free).unwrap(), SERVICE);
        assert_eq!(write_target(Free, Other).unwrap(), SERVICE);
        assert_eq!(write_target(Free, Ours).unwrap(), COMPOUND);
        assert_eq!(write_target(Other, Free).unwrap(), COMPOUND);
        assert_eq!(write_target(Other, Ours).unwrap(), COMPOUND);
        assert!(write_target(Other, Other).is_err());
    }

    #[test]
    fn keyring_blobs_are_length_delimited_not_wide_string_pointers() {
        const FAKE: &str = "123:test";
        let plain: Vec<u8> = FAKE.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut with_bom = vec![0xff, 0xfe];
        with_bom.extend_from_slice(&plain);
        with_bom.extend_from_slice(&[0, 0]);
        let mut big_endian = vec![0xfe, 0xff];
        big_endian.extend(FAKE.encode_utf16().flat_map(u16::to_be_bytes));
        for bytes in [&plain[..], &with_bom, &big_endian, FAKE.as_bytes()] {
            assert_eq!(keyring::decode_token(bytes).unwrap(), FAKE);
        }
        for bytes in [&b""[..], &[0xff], b"not a token", b"123:t\0junk"] {
            assert!(keyring::decode_token(bytes).is_err());
        }
    }
}
