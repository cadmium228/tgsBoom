use anyhow::{anyhow, bail, ensure, Context, Result};
use flate2::read::MultiGzDecoder;
use percent_encoding::percent_decode_str;
use serde_json::Value;
use std::{fs::File, io::Read, path::Path, sync::atomic::AtomicBool};
use url::Url;

use super::check_cancel;

const MAX_TGS_BYTES: usize = 16 * 1024 * 1024;
const MAX_JSON_BYTES: usize = 64 * 1024 * 1024;
pub(super) const MAX_FRAMES: u32 = 1800;

pub fn extract_set_name(value: &str) -> Result<String> {
    let value = value.trim();
    ensure!(!value.is_empty(), "Укажите ссылку или имя стикерпака.");
    let name = if value.contains("://") {
        ensure!(
            !value.contains('\\') && !value.chars().any(char::is_control),
            "Некорректная Telegram-ссылка."
        );
        let url = Url::parse(value).context("Некорректная Telegram-ссылка.")?;
        ensure!(
            url.username().is_empty() && url.password().is_none() && url.port().is_none(),
            "Некорректный адрес Telegram."
        );
        match (url.scheme(), url.host_str()) {
            ("https", Some("t.me" | "www.t.me" | "telegram.me")) => {
                let mut parts = url.path().split('/').filter(|part| !part.is_empty());
                let route = percent_decode_str(parts.next().unwrap_or(""))
                    .decode_utf8()
                    .context("Некорректная кодировка Telegram-ссылки.")?;
                let name = parts.next().unwrap_or("");
                ensure!(
                    route.eq_ignore_ascii_case("addstickers") && parts.next().is_none(),
                    "Ссылка должна иметь вид https://t.me/addstickers/ИмяПака."
                );
                percent_decode_str(name)
                    .decode_utf8()
                    .context("Некорректная кодировка имени пака.")?
                    .into_owned()
            }
            ("tg", Some("addstickers")) if matches!(url.path(), "" | "/") => url
                .query_pairs()
                .find(|(key, _)| key == "set")
                .map(|(_, name)| name.into_owned())
                .unwrap_or_default(),
            _ => bail!(
                "Поддерживаются только ссылки https://t.me/addstickers/… и tg://addstickers?set=…"
            ),
        }
    } else {
        value.to_owned()
    };
    ensure!(
        (1..=64).contains(&name.len())
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        "Имя пака может содержать только латинские буквы, цифры и подчёркивания (до 64 символов)."
    );
    Ok(name)
}

pub(super) fn safe_stem(value: &str) -> String {
    let replaced: String = value
        .chars()
        .map(|c| match c {
            '\0'..='\x1f' | '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    let mut name = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let device = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let numbered_device = device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if numbered_device
        || matches!(
            device.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
    {
        name.insert(0, '_');
    }
    // Reserve the TGS suffix from the historical 120-character limit and fit byte-limited volumes too.
    let end = name
        .char_indices()
        .take(116)
        .take_while(|(i, c)| i + c.len_utf8() <= 240)
        .map(|(i, c)| i + c.len_utf8())
        .last()
        .unwrap_or(0);
    let name = name[..end].trim_end_matches(['.', ' ']);
    if name.is_empty() {
        "sticker".into()
    } else {
        name.into()
    }
}

pub(super) struct Animation {
    pub data: Value,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub fps: f64,
}

impl Animation {
    pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Result<Self> {
        Self::load_bounded(path, cancel, MAX_TGS_BYTES, MAX_JSON_BYTES)
    }

    pub(super) fn load_bounded(
        path: &Path,
        cancel: &AtomicBool,
        compressed_limit: usize,
        json_limit: usize,
    ) -> Result<Self> {
        check_cancel(cancel)?;
        let file = File::open(path)
            .with_context(|| format!("Не удалось прочитать TGS: {}", path.display()))?;
        let meta = file
            .metadata()
            .context("Не удалось определить размер TGS.")?;
        ensure!(meta.is_file(), "Ожидается обычный TGS-файл.");
        let raw_error = "TGS-файл превышает ограничение 16 МиБ.";
        let json_error = "Распакованный Lottie превышает ограничение 64 МиБ.";
        ensure!(meta.len() <= compressed_limit as u64, "{raw_error}");
        let raw = read_bounded(file, compressed_limit, raw_error, cancel)?;
        let bytes = if raw.starts_with(&[0x1f, 0x8b]) {
            read_bounded(
                MultiGzDecoder::new(raw.as_slice()),
                json_limit,
                json_error,
                cancel,
            )?
        } else {
            ensure!(raw.len() <= json_limit, "{json_error}");
            raw
        };
        check_cancel(cancel)?;
        let data: Value =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .context("Не удалось прочитать TGS: некорректный JSON.")?;
        Self::from_data(data)
    }

    pub(super) fn from_data(data: Value) -> Result<Self> {
        let object = data
            .as_object()
            .context("Lottie JSON должен быть объектом.")?;
        let number = |key: &str, default: Option<f64>| {
            match object.get(key) {
                Some(value) => value.as_f64().filter(|n| n.is_finite()),
                None => default,
            }
            .ok_or_else(|| anyhow!("Lottie содержит некорректное значение {key}."))
        };
        let width = number("w", Some(512.0))?;
        let height = number("h", Some(512.0))?;
        let fps = number("fr", Some(60.0))?;
        let first = number("ip", Some(0.0))?;
        let last = number("op", None)?;
        ensure!(
            (1.0..=4096.0).contains(&width) && (1.0..=4096.0).contains(&height),
            "Размер кадра должен быть от 1 до 4096 пикселей."
        );
        ensure!((1.0..=120.0).contains(&fps), "FPS должен быть от 1 до 120.");
        ensure!(
            first >= 0.0 && last > first,
            "Lottie содержит некорректный диапазон кадров."
        );
        let frames = (last - first).ceil();
        ensure!(
            frames <= f64::from(MAX_FRAMES),
            "Анимация длиннее {MAX_FRAMES} кадров и не может быть обработана."
        );
        Ok(Self {
            data,
            width: width as u32,
            height: height as u32,
            frames: frames as u32,
            fps,
        })
    }
}

fn read_bounded(
    mut reader: impl Read,
    limit: usize,
    message: &str,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 32 * 1024];
    loop {
        check_cancel(cancel)?;
        let n = reader
            .read(&mut buffer)
            .context("Не удалось прочитать TGS.")?;
        if n == 0 {
            return Ok(bytes);
        }
        ensure!(bytes.len() + n <= limit, "{message}");
        bytes.extend_from_slice(&buffer[..n]);
    }
}
