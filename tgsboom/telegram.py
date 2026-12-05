from __future__ import annotations

import os
import threading
from pathlib import Path

import requests
from requests.adapters import HTTPAdapter
from urllib3.util.retry import Retry

from .errors import CancelledError, TelegramError, ValidationError
from .utils import redact_secret

MAX_DOWNLOAD_BYTES = 16 * 1024 * 1024


class TelegramClient:
    def __init__(self, token: str, session: requests.Session | None = None) -> None:
        token = token.strip()
        if not token or ":" not in token or any(char.isspace() for char in token):
            raise ValidationError("Токен бота выглядит некорректно. Скопируйте его из BotFather целиком.")
        self.token = token
        self.session = session or requests.Session()
        retries = Retry(
            total=4,
            connect=4,
            read=4,
            backoff_factor=0.6,
            status_forcelist=(429, 500, 502, 503, 504),
            allowed_methods=frozenset({"GET"}),
            respect_retry_after_header=True,
        )
        adapter = HTTPAdapter(max_retries=retries)
        self.session.mount("https://", adapter)

    def _get(self, url: str, **kwargs) -> requests.Response:
        try:
            response = self.session.get(url, **kwargs)
            response.raise_for_status()
            return response
        except requests.RequestException as exc:
            message = redact_secret(exc, self.token)
            raise TelegramError(f"Ошибка соединения с Telegram: {message}") from None

    def _api(self, method: str, params: dict[str, str]) -> dict:
        response = self._get(
            f"https://api.telegram.org/bot{self.token}/{method}",
            params=params,
            timeout=(10, 30),
        )
        try:
            payload = response.json()
        except ValueError:
            raise TelegramError("Telegram вернул некорректный JSON.") from None
        if not isinstance(payload, dict) or not payload.get("ok"):
            description = payload.get("description", "неизвестная ошибка") if isinstance(payload, dict) else "неизвестная ошибка"
            raise TelegramError(f"Telegram Bot API: {description}")
        result = payload.get("result")
        if not isinstance(result, dict):
            raise TelegramError(f"Telegram вернул неожиданный ответ для {method}.")
        return result

    def get_sticker_set(self, name: str) -> dict:
        result = self._api("getStickerSet", {"name": name})
        stickers = result.get("stickers")
        if not isinstance(stickers, list):
            raise TelegramError("В ответе Telegram нет списка стикеров.")
        return result

    def get_file_path(self, file_id: str) -> str:
        result = self._api("getFile", {"file_id": file_id})
        file_path = result.get("file_path")
        if not isinstance(file_path, str) or not file_path:
            raise TelegramError("Telegram не вернул путь к файлу.")
        return file_path

    def download(self, file_path: str, destination: Path, cancel: threading.Event | None = None) -> None:
        response = self._get(
            f"https://api.telegram.org/file/bot{self.token}/{file_path}",
            stream=True,
            timeout=(10, 60),
        )
        try:
            length = response.headers.get("Content-Length")
            try:
                declared_size = int(length) if length else 0
            except ValueError:
                declared_size = 0
            if declared_size > MAX_DOWNLOAD_BYTES:
                raise TelegramError("TGS-файл превышает ограничение 16 МиБ.")
            destination.parent.mkdir(parents=True, exist_ok=True)
            temporary = destination.with_suffix(destination.suffix + ".part")
            received = 0
            try:
                with temporary.open("wb") as handle:
                    for chunk in response.iter_content(64 * 1024):
                        if cancel and cancel.is_set():
                            raise CancelledError("Операция отменена.")
                        if not chunk:
                            continue
                        received += len(chunk)
                        if received > MAX_DOWNLOAD_BYTES:
                            raise TelegramError("TGS-файл превышает ограничение 16 МиБ.")
                        handle.write(chunk)
                os.replace(temporary, destination)
            finally:
                temporary.unlink(missing_ok=True)
        finally:
            response.close()
