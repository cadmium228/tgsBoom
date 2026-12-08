from __future__ import annotations

import json
import os
import tempfile
from dataclasses import asdict, dataclass
from pathlib import Path

import keyring

from .errors import ConfigError
from .models import FORMATS
from .utils import default_output_dir

SERVICE_NAME = "tgsBoom"
TOKEN_ACCOUNT = "telegram-bot-token"


@dataclass
class AppConfig:
    output_dir: str = ""
    last_format: str = "auto"
    overwrite: bool = False
    save_token: bool = False
    ffmpeg_path: str = ""

    def __post_init__(self) -> None:
        if not self.output_dir:
            self.output_dir = str(default_output_dir())


class SettingsStore:
    def __init__(self, path: Path | None = None) -> None:
        appdata = Path(os.environ.get("APPDATA", Path.home() / ".config"))
        self.path = path or appdata / "tgsBoom" / "settings.json"

    def load(self) -> AppConfig:
        if not self.path.exists():
            return AppConfig()
        try:
            raw = json.loads(self.path.read_text(encoding="utf-8"))
            if not isinstance(raw, dict):
                raise ValueError("ожидался JSON-объект")
            allowed = {key: value for key, value in raw.items() if key in asdict(AppConfig())}
            config = AppConfig(**allowed)
            if config.last_format != "auto" and config.last_format not in FORMATS:
                config.last_format = "auto"
            if not isinstance(config.output_dir, str) or not config.output_dir.strip():
                config.output_dir = str(default_output_dir())
            if not isinstance(config.overwrite, bool) or not isinstance(config.save_token, bool):
                raise ValueError("некорректный тип параметра")
            return config
        except (OSError, ValueError, TypeError, json.JSONDecodeError) as exc:
            raise ConfigError(f"Не удалось прочитать настройки {self.path}: {exc}") from exc

    def save(self, config: AppConfig) -> None:
        try:
            self.path.parent.mkdir(parents=True, exist_ok=True)
            payload = json.dumps(asdict(config), ensure_ascii=False, indent=2)
            with tempfile.NamedTemporaryFile(
                "w", encoding="utf-8", dir=self.path.parent,
                prefix="settings-", suffix=".tmp", delete=False,
            ) as handle:
                temporary = Path(handle.name)
                handle.write(payload)
                handle.flush()
                os.fsync(handle.fileno())
            os.replace(temporary, self.path)
        except OSError as exc:
            raise ConfigError(f"Не удалось сохранить настройки: {exc}") from exc


class CredentialStore:
    def get(self) -> str:
        try:
            return keyring.get_password(SERVICE_NAME, TOKEN_ACCOUNT) or ""
        except Exception:
            return ""

    def save(self, token: str) -> None:
        try:
            keyring.set_password(SERVICE_NAME, TOKEN_ACCOUNT, token)
        except Exception as exc:
            raise ConfigError(f"Windows Credential Manager недоступен: {exc}") from exc

    def delete(self) -> None:
        try:
            keyring.delete_password(SERVICE_NAME, TOKEN_ACCOUNT)
        except keyring.errors.PasswordDeleteError:
            pass
        except Exception as exc:
            raise ConfigError(f"Не удалось удалить сохранённый токен: {exc}") from exc
