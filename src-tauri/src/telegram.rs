use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, ensure, Context, Result};
use reqwest::blocking::{Client as HttpClient, ClientBuilder, Response};
use reqwest::{header, redirect, tls};
use serde::{de::DeserializeOwned, Deserialize};
use url::Url;

use crate::settings::atomic_write;

const ORIGIN: &str = "https://api.telegram.org/";
const METADATA_LIMIT: u64 = 2 * 1024 * 1024;
const FILE_LIMIT: u64 = 16 * 1024 * 1024;
const ERROR_LIMIT: u64 = 8 * 1024;
const ATTEMPTS: u32 = 3;
const MAX_WAIT: Duration = Duration::from_secs(15);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Client {
    http: HttpClient,
    origin: Url,
    token: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Sticker {
    #[serde(default)]
    pub file_id: String,
    #[serde(default)]
    pub emoji: String,
    #[serde(default)]
    pub is_animated: bool,
}

#[derive(Deserialize)]
struct Reply<T> {
    ok: bool,
    result: Option<T>,
    error_code: Option<u16>,
    parameters: Option<Parameters>,
}

#[derive(Deserialize)]
struct Parameters {
    retry_after: Option<u64>,
}

#[derive(Deserialize)]
struct StickerSet {
    stickers: Vec<Sticker>,
}

#[derive(Deserialize)]
struct RemoteFile {
    file_path: String,
    file_size: Option<u64>,
}

pub fn validate_token(token: &str) -> Result<()> {
    let token = token.trim();
    let valid = token.len() <= 256
        && token.split_once(':').is_some_and(|(id, secret)| {
            !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_digit())
                && !secret.is_empty()
                && secret
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        });
    ensure!(
        valid,
        "Некорректный токен бота. Скопируйте его из BotFather целиком."
    );
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "Операция отменена.");
    Ok(())
}

fn valid_remote_path(path: &str) -> bool {
    path.len() <= 4096
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
}

// Neither reqwest errors (which include the URL) nor server descriptions may leave this module.
#[derive(Debug)]
struct Transient {
    status: Option<u16>,
    after: Option<u64>,
}

impl Transient {
    fn network() -> Self {
        Self {
            status: None,
            after: None,
        }
    }

    fn delay(&self, attempt: u32) -> Duration {
        self.after
            .map(Duration::from_secs)
            .unwrap_or_else(|| Duration::from_millis(250 << attempt))
            .min(MAX_WAIT)
    }
}

impl fmt::Display for Transient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            Some(code) => write!(f, "Telegram временно отклонил запрос (код {code})."),
            None => {
                f.write_str("Не удалось получить полный ответ от Telegram. Проверьте соединение.")
            }
        }
    }
}

impl std::error::Error for Transient {}

fn pause(delay: Duration, cancel: &AtomicBool) -> Result<()> {
    let end = Instant::now() + delay;
    loop {
        check_cancel(cancel)?;
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        thread::sleep(remaining.min(Duration::from_millis(50)));
    }
}

fn copy_body(
    mut response: Response,
    out: &mut impl Write,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<u64> {
    let declared = response.content_length();
    ensure!(
        declared.unwrap_or(0) <= limit,
        "Ответ Telegram превышает ограничение {limit} байт."
    );
    let mut total = 0;
    let mut buf = [0; 16 * 1024];
    loop {
        check_cancel(cancel)?;
        let n = response.read(&mut buf).map_err(|_| Transient::network())?;
        check_cancel(cancel)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(
            total <= limit,
            "Ответ Telegram превышает ограничение {limit} байт."
        );
        out.write_all(&buf[..n])
            .context("Не удалось записать ответ Telegram.")?;
    }
    if declared.is_some_and(|len| len != total) {
        return Err(Transient::network().into());
    }
    Ok(total)
}

fn http_builder() -> ClientBuilder {
    HttpClient::builder()
        .min_tls_version(tls::Version::TLS_1_2)
        .redirect(redirect::Policy::none())
        .referer(false)
        .no_proxy()
        .retry(reqwest::retry::never())
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .connect_timeout(Duration::from_secs(5))
        .timeout(REQUEST_TIMEOUT)
}

impl Client {
    pub fn new(token: &str) -> Result<Self> {
        validate_token(token)?;
        Ok(Self {
            http: http_builder()
                .https_only(true)
                .build()
                .map_err(|_| anyhow!("Не удалось создать защищённое соединение с Telegram."))?,
            origin: Url::parse(ORIGIN)?,
            token: token.trim().to_owned(),
        })
    }

    fn request<T>(
        &self,
        url: &Url,
        cancel: &AtomicBool,
        read: impl Fn(Response) -> Result<T>,
    ) -> Result<T> {
        for attempt in 0..ATTEMPTS {
            check_cancel(cancel)?;
            let result = self.response(url, cancel).and_then(&read);
            let error = match result {
                Ok(value) => return Ok(value),
                Err(e) => e,
            };
            check_cancel(cancel)?;
            match error.downcast_ref::<Transient>() {
                Some(transient) if attempt + 1 < ATTEMPTS => {
                    pause(transient.delay(attempt), cancel)?
                }
                _ => return Err(error),
            }
        }
        unreachable!("the last attempt returns its result")
    }

    fn response(&self, url: &Url, cancel: &AtomicBool) -> Result<Response> {
        let response = self
            .http
            .get(url.clone())
            .timeout(REQUEST_TIMEOUT)
            .send()
            .map_err(|_| Transient::network())?;
        check_cancel(cancel)?;
        let status = response.status().as_u16();
        match status {
            200 => Ok(response),
            408 | 429 | 500 | 502 | 503 | 504 => {
                let mut after = response
                    .headers()
                    .get(header::RETRY_AFTER)
                    .and_then(|s| s.to_str().ok()?.trim().parse::<u64>().ok());
                if status == 429 {
                    let mut body = Vec::new();
                    if copy_body(response, &mut body, ERROR_LIMIT, cancel).is_ok() {
                        if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&body) {
                            after = after.max(
                                json.pointer("/parameters/retry_after")
                                    .and_then(|v| v.as_u64()),
                            );
                        }
                    }
                    check_cancel(cancel)?;
                }
                Err(Transient {
                    status: Some(status),
                    after,
                }
                .into())
            }
            401 | 403 => bail!("Telegram отказал в доступе (HTTP {status}). Проверьте токен бота."),
            _ => bail!("Telegram вернул HTTP {status}."),
        }
    }

    fn api<T: DeserializeOwned>(
        &self,
        method: &'static str,
        param: (&str, &str),
        cancel: &AtomicBool,
    ) -> Result<T> {
        let mut url = self.origin.clone();
        url.set_path(&format!("/bot{}/{method}", self.token));
        url.query_pairs_mut().append_pair(param.0, param.1);
        self.request(&url, cancel, |response| {
            let mut bytes = Vec::new();
            copy_body(response, &mut bytes, METADATA_LIMIT, cancel)?;
            let reply: Reply<T> = serde_json::from_slice(&bytes)
                .map_err(|_| anyhow!("Некорректный ответ Telegram на {method}."))?;
            check_cancel(cancel)?;
            if !reply.ok {
                if reply.error_code == Some(429) {
                    return Err(Transient {
                        status: Some(429),
                        after: reply.parameters.and_then(|p| p.retry_after),
                    }
                    .into());
                }
                if let Some(code) = reply.error_code {
                    bail!("Telegram Bot API отклонил {method} (код {code}).");
                }
                bail!("Telegram Bot API отклонил {method}.");
            }
            reply
                .result
                .with_context(|| format!("Telegram не вернул результат {method}."))
        })
    }

    pub fn stickers(&self, name: &str, cancel: &AtomicBool) -> Result<Vec<Sticker>> {
        ensure!(
            (1..=64).contains(&name.len())
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "Некорректное имя стикерпака."
        );
        Ok(self
            .api::<StickerSet>("getStickerSet", ("name", name), cancel)?
            .stickers)
    }

    pub fn download(&self, file_id: &str, dest: &Path, cancel: &AtomicBool) -> Result<()> {
        check_cancel(cancel)?;
        ensure!(
            !file_id.is_empty()
                && file_id.len() <= 4096
                && !file_id.chars().any(|c| c.is_control() || c.is_whitespace()),
            "Некорректный идентификатор файла Telegram."
        );
        ensure!(
            dest.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("tgs")),
            "Назначение должно быть файлом .tgs."
        );
        let file: RemoteFile = self.api("getFile", ("file_id", file_id), cancel)?;
        ensure!(
            valid_remote_path(&file.file_path),
            "Telegram вернул недопустимый путь к файлу."
        );
        ensure!(
            file.file_size.unwrap_or(0) <= FILE_LIMIT,
            "TGS-файл превышает ограничение 16 МиБ."
        );
        let mut url = self.origin.clone();
        url.set_path(&format!("/file/bot{}/{}", self.token, file.file_path));
        self.request(&url, cancel, |response| {
            atomic_write(dest, |out| {
                let n = copy_body(response, out, FILE_LIMIT, cancel)?;
                ensure!(n != 0, "Telegram вернул пустой TGS-файл.");
                if file.file_size.is_some_and(|size| size != n) {
                    return Err(Transient::network().into());
                }
                out.sync_all().context("Не удалось сохранить TGS-файл.")?;
                check_cancel(cancel)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::with_test_dir;
    use std::fs;
    use std::io::{self, BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;

    const FAKE: &str = "123456:test_ONLY-not-a-real-token";
    const EMPTY_SET: &str = r#"{"ok":true,"result":{"stickers":[]}}"#;
    const FILE: &str = r#"{"ok":true,"result":{"file_path":"stickers/file_1.tgs"}}"#;

    fn mock(
        count: usize,
        mut reply: impl FnMut(usize, &mut TcpStream) + Send + 'static,
    ) -> (Client, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let client = Client {
            http: http_builder().build().unwrap(),
            origin: Url::parse(&format!("http://{addr}/")).unwrap(),
            token: FAKE.into(),
        };
        listener.set_nonblocking(true).unwrap();
        let server = thread::spawn(move || {
            let mut paths = Vec::new();
            for i in 0..count {
                let until = Instant::now() + Duration::from_secs(6);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, peer)) => {
                            assert!(peer.ip().is_loopback());
                            break stream;
                        }
                        Err(e)
                            if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < until =>
                        {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(e) => panic!("missing mock request {i}: {e}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with("GET "));
                paths.push(line.split_whitespace().nth(1).unwrap().to_string());
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    assert!(!line.to_ascii_lowercase().starts_with("referer:"));
                }
                reply(i, &mut stream);
            }
            paths
        });
        (client, server)
    }

    fn scripted(replies: Vec<String>) -> (Client, JoinHandle<Vec<String>>) {
        mock(replies.len(), move |i, stream| {
            stream.write_all(replies[i].as_bytes()).unwrap()
        })
    }

    fn http(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        )
    }

    fn ok(body: &str) -> String {
        http("200 OK", "", body)
    }

    #[test]
    fn validates_tokens_and_opaque_relative_paths() {
        assert!(validate_token(&format!("  {FAKE}\n")).is_ok());
        for bad in [
            "", ":x", "abc:x", "1:", "1:a b", "1:a\nb", "1:a/b", "1:a?b", "1:a%2Fb", "1:a:b",
            "1:a@b",
        ] {
            assert!(validate_token(bad).is_err());
        }
        assert!(valid_remote_path("stickers/file_A-42.tgs"));
        for bad in [
            "",
            "/file.tgs",
            "//127.0.0.1/file.tgs",
            "http://127.0.0.1/file.tgs",
            "a//b",
            ".",
            "a/..",
            "a/../b",
            "a/%2e%2e/b",
            "a%2fb",
            "a\\b",
            "a?x",
            "a#x",
            "a\0b",
        ] {
            assert!(!valid_remote_path(bad));
        }
    }

    #[test]
    fn returns_every_sticker_and_downloads_using_get_file() {
        let set = r#"{"ok":true,"result":{"stickers":[{"file_id":"still"},{"file_id":"opaque+/=&","emoji":"звезда","is_animated":true}]}}"#;
        let (client, server) = scripted(vec![ok(set), ok(FILE), ok("complete")]);
        let cancel = AtomicBool::new(false);
        let stickers = client.stickers("My_Pack1", &cancel).unwrap();
        assert_eq!(stickers.len(), 2);
        assert!(!stickers[0].is_animated && stickers[0].emoji.is_empty());
        assert!(stickers[1].is_animated);
        assert_eq!(stickers[1].emoji, "звезда");
        with_test_dir(|dir| {
            let dest = dir.join("nested").join("one.tgs");
            client
                .download(&stickers[1].file_id, &dest, &cancel)
                .unwrap();
            assert_eq!(fs::read(&dest).unwrap(), b"complete");
            assert_eq!(fs::read_dir(dest.parent().unwrap()).unwrap().count(), 1);
        });
        assert_eq!(
            server.join().unwrap(),
            [
                format!("/bot{FAKE}/getStickerSet?name=My_Pack1"),
                format!("/bot{FAKE}/getFile?file_id=opaque%2B%2F%3D%26"),
                format!("/file/bot{FAKE}/stickers/file_1.tgs"),
            ]
        );
    }

    #[test]
    fn redirects_and_malformed_or_rejected_replies_never_disclose_a_token() {
        let replies = vec![
            http("302 Found", "Location: /should-not-follow\r\n", ""),
            http("401 Unauthorized", "", FAKE),
            ok(&format!(r#"{{"ok":false,"description":"{FAKE}"}}"#)),
            ok(&format!(r#"{{"ok":"{FAKE}"}}"#)),
            ok("[]"),
            ok(r#"{"ok":true,"result":{"stickers":{}}}"#),
        ];
        let count = replies.len();
        let (client, server) = scripted(replies);
        for i in 0..count {
            let e = client
                .stickers("Pack", &AtomicBool::new(false))
                .unwrap_err();
            let detail = format!("{e:?}");
            assert!(!detail.contains(FAKE) && !detail.contains("http://"));
            if i == 0 {
                assert!(e.to_string().contains("302"));
            }
        }
        assert!(server
            .join()
            .unwrap()
            .iter()
            .all(|p| p.ends_with("/getStickerSet?name=Pack")));
    }

    #[test]
    fn retries_a_dropped_connection_and_an_api_rate_limit() {
        let limited = r#"{"ok":false,"error_code":429,"parameters":{"retry_after":0}}"#;
        let (client, server) = scripted(vec![String::new(), ok(limited), ok(EMPTY_SET)]);
        assert!(client
            .stickers("Pack", &AtomicBool::new(false))
            .unwrap()
            .is_empty());
        assert_eq!(server.join().unwrap().len(), 3);
    }

    #[test]
    fn rate_limits_use_the_capped_wait_and_stop_after_three_attempts() {
        let error = http(
            "429 Too Many Requests",
            "Retry-After: 2\r\n",
            r#"{"parameters":{"retry_after":86400}}"#,
        );
        let from_header = http("429 Too Many Requests", "Retry-After: 4\r\n", "not JSON");
        let immediate = http("429 Too Many Requests", "Retry-After: 0\r\n", "");
        let (client, server) = scripted(vec![
            error,
            from_header,
            immediate.clone(),
            immediate.clone(),
            immediate,
        ]);
        let cancel = AtomicBool::new(false);
        for wait in [MAX_WAIT, Duration::from_secs(4)] {
            let e = client.response(&client.origin, &cancel).unwrap_err();
            assert_eq!(e.downcast_ref::<Transient>().unwrap().delay(0), wait);
        }
        assert!(client
            .stickers("Pack", &cancel)
            .unwrap_err()
            .to_string()
            .contains("429"));
        assert_eq!(server.join().unwrap().len(), 2 + ATTEMPTS as usize);
    }

    #[test]
    fn unsafe_get_file_paths_and_oversize_bodies_leave_existing_outputs_alone() {
        let bad_path = r#"{"ok":true,"result":{"file_path":"../other/file.tgs"}}"#;
        let too_big = format!(
            r#"{{"ok":true,"result":{{"file_path":"file.tgs","file_size":{}}}}}"#,
            FILE_LIMIT + 1
        );
        let declared = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            FILE_LIMIT + 1
        );
        let chunked = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\n1234\r\n2\r\n56\r\n0\r\n\r\n";
        let (client, server) = scripted(vec![
            ok(bad_path),
            ok(&too_big),
            ok(FILE),
            declared,
            chunked.into(),
        ]);
        let cancel = AtomicBool::new(false);
        with_test_dir(|dir| {
            let dest = dir.join("one.tgs");
            fs::write(&dest, b"previous").unwrap();
            for _ in 0..3 {
                assert!(client.download("id", &dest, &cancel).is_err());
            }
            let error = client
                .request(&client.origin, &cancel, |r| {
                    atomic_write(&dest, |file| copy_body(r, file, 5, &cancel).map(|_| ()))
                })
                .unwrap_err();
            assert!(error.to_string().contains("5"));
            assert_eq!(fs::read(&dest).unwrap(), b"previous");
            assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        });
        assert_eq!(server.join().unwrap().len(), 5);
    }

    #[test]
    fn a_truncated_download_restarts_without_appending_partial_bytes() {
        let truncated = "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nbad";
        let (client, server) = scripted(vec![ok(FILE), truncated.into(), ok("complete")]);
        with_test_dir(|dir| {
            let dest = dir.join("one.tgs");
            fs::write(&dest, b"previous").unwrap();
            client
                .download("id", &dest, &AtomicBool::new(false))
                .unwrap();
            assert_eq!(fs::read(&dest).unwrap(), b"complete");
            assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        });
        let paths = server.join().unwrap();
        assert_eq!(paths[1], paths[2]);
    }

    #[test]
    fn cancelling_mid_download_preserves_the_previous_file() {
        let (started, receiving) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (client, server) = mock(2, move |i, stream| {
            if i == 0 {
                stream.write_all(ok(FILE).as_bytes()).unwrap();
            } else {
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nabc")
                    .unwrap();
                started.send(()).unwrap();
                resume.recv_timeout(Duration::from_secs(4)).unwrap();
                let _ = stream.write_all(b"def");
            }
        });
        with_test_dir(|dir| {
            let dest = dir.join("one.tgs");
            fs::write(&dest, b"previous").unwrap();
            let cancel = Arc::new(AtomicBool::new(false));
            let download = thread::spawn({
                let path = dest.clone();
                let cancel = Arc::clone(&cancel);
                move || client.download("id", &path, &cancel)
            });
            receiving.recv_timeout(Duration::from_secs(6)).unwrap();
            assert_eq!(fs::read(&dest).unwrap(), b"previous");
            cancel.store(true, Ordering::Relaxed);
            release.send(()).unwrap();
            assert!(download
                .join()
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("отменена"));
            assert_eq!(fs::read(&dest).unwrap(), b"previous");
            assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        });
        server.join().unwrap();
    }

    #[test]
    fn cancellation_interrupts_retry_waits() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (done, received) = mpsc::channel();
        let waiting = thread::spawn({
            let cancel = Arc::clone(&cancel);
            move || done.send(pause(MAX_WAIT, &cancel).is_err()).unwrap()
        });
        cancel.store(true, Ordering::Relaxed);
        assert!(received.recv_timeout(Duration::from_secs(2)).unwrap());
        waiting.join().unwrap();
    }
}
