from __future__ import annotations

import re
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlparse

from .errors import ValidationError

_SET_NAME = re.compile(r"^[A-Za-z0-9_]{1,64}$")
_INVALID_FILENAME = re.compile(r'[<>:"/\\|?*\x00-\x1f]')
_WINDOWS_RESERVED = {
    "CON", "PRN", "AUX", "NUL",
    *(f"COM{i}" for i in range(1, 10)),
    *(f"LPT{i}" for i in range(1, 10)),
}


def extract_set_name(value: str) -> str:
    value = value.strip()
    if not value:
        raise ValidationError("Укажите ссылку или имя стикерпака.")

    name = value
    if value.startswith(("http://", "https://")):
        parsed = urlparse(value)
        if parsed.scheme != "https" or parsed.hostname not in {"t.me", "www.t.me", "telegram.me"}:
            raise ValidationError("Поддерживаются только HTTPS-ссылки t.me/addstickers/…")
        parts = [unquote(part) for part in parsed.path.split("/") if part]
        if len(parts) != 2 or parts[0].lower() != "addstickers":
            raise ValidationError("Ссылка должна иметь вид https://t.me/addstickers/ИмяПака")
        name = parts[1]
    elif value.startswith("tg://"):
        parsed = urlparse(value)
        if parsed.netloc != "addstickers":
            raise ValidationError("Некорректная Telegram-ссылка.")
        name = parse_qs(parsed.query).get("set", [""])[0]

    if not _SET_NAME.fullmatch(name):
        raise ValidationError("Имя пака может содержать только латинские буквы, цифры и подчёркивания (до 64 символов).")
    return name


def sanitize_filename(name: str, fallback: str = "sticker", max_length: int = 120) -> str:
    cleaned = _INVALID_FILENAME.sub("_", name).strip().rstrip(". ")
    cleaned = re.sub(r"\s+", " ", cleaned)
    if not cleaned or cleaned in {".", ".."}:
        cleaned = fallback
    if cleaned.split(".", 1)[0].upper() in _WINDOWS_RESERVED:
        cleaned = f"_{cleaned}"
    if len(cleaned) > max_length:
        suffix = Path(cleaned).suffix
        cleaned = cleaned[: max_length - len(suffix)].rstrip(". ") + suffix
    return cleaned or fallback


def redact_secret(text: object, *secrets: str | None) -> str:
    result = str(text)
    for secret in secrets:
        if secret:
            result = result.replace(secret, "<скрыто>")
    return result


def default_output_dir() -> Path:
    documents = Path.home() / "Documents"
    return (documents if documents.is_dir() else Path.home()) / "tgsBoom"
