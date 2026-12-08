from __future__ import annotations

import argparse
import getpass
import os
import sys
import threading
import traceback
from pathlib import Path

from . import __version__
from .config import CredentialStore, SettingsStore
from .errors import TgsBoomError, ValidationError
from .models import FORMATS, BatchResult, ProgressEvent
from .pipeline import ConversionPipeline, ConversionRequest
from .utils import default_output_dir, redact_secret

EXIT_SUCCESS = 0
EXIT_PARTIAL = 1
EXIT_FAILURE = 2
EXIT_CANCELLED = 130


def create_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="tgsBoom",
        description="Скачивает анимированные Telegram-стикеры и конвертирует TGS в видео или PNG.",
        epilog=(
            "Токен читается из TELEGRAM_BOT_TOKEN, Windows Credential Manager "
            "или запрашивается скрыто. Пример: tgsBoom https://t.me/addstickers/Animals --format webm-vp9"
        ),
    )
    parser.add_argument("pack", nargs="?", help="Имя пака или ссылка https://t.me/addstickers/…")
    parser.add_argument("--output", type=Path, help="Корневая папка результатов")
    parser.add_argument("--format", choices=("auto", *FORMATS), help="Формат результата (по умолчанию: auto)")
    parser.add_argument("--overwrite", action="store_true", help="Перезаписывать существующие TGS и результаты")
    parser.add_argument("--ffmpeg", metavar="PATH", help="Путь к ffmpeg.exe, если его нет в PATH")
    token_group = parser.add_mutually_exclusive_group()
    token_group.add_argument("--save-token", dest="save_token", action="store_true", default=None, help="Сохранить токен в Windows Credential Manager")
    token_group.add_argument("--no-save-token", dest="save_token", action="store_false", help="Не сохранять токен и удалить ранее сохранённый")
    parser.add_argument("--install-browser", action="store_true", help="Скачать Chromium для рендера и выйти")
    parser.add_argument("--clear-saved-token", action="store_true", help="Удалить сохранённый токен и выйти")
    parser.add_argument("--verbose", action="store_true", help="Показывать технические подробности ошибок")
    parser.add_argument("--version", action="version", version=f"%(prog)s {__version__}")
    return parser


def _resolve_token(credentials: CredentialStore) -> tuple[str, str]:
    environment = os.environ.get("TELEGRAM_BOT_TOKEN", "").strip()
    if environment:
        return environment, "среда"
    saved = credentials.get()
    if saved:
        return saved, "хранилище"
    if not sys.stdin.isatty():
        raise ValidationError(
            "Токен не найден. Задайте TELEGRAM_BOT_TOKEN или выполните команду в интерактивном терминале."
        )
    token = getpass.getpass("Токен Telegram-бота (ввод скрыт): ").strip()
    if not token:
        raise ValidationError("Токен не может быть пустым.")
    return token, "ввод"


def _progress(event: ProgressEvent) -> None:
    if event.stage == "frames":
        return
    if event.stage == "item":
        print(f"  {event.message}")
    else:
        print(event.message)


def _exit_code(result: BatchResult) -> int:
    if result.cancelled:
        return EXIT_CANCELLED
    if result.failed:
        if result.converted or result.skipped:
            return EXIT_PARTIAL
        return EXIT_FAILURE
    return EXIT_SUCCESS


def main(argv: list[str] | None = None) -> int:
    if os.name == "nt":
        for stream in (sys.stdout, sys.stderr):
            try:
                stream.reconfigure(encoding="utf-8", errors="replace")
            except (AttributeError, OSError):
                pass
    parser = create_parser()
    args = parser.parse_args(argv)
    token = ""
    try:
        if args.install_browser:
            from .dependencies import install_chromium
            install_chromium()
            print("Chromium установлен.")
            return EXIT_SUCCESS
        settings = SettingsStore()
        config = settings.load()
        credentials = CredentialStore()
        if args.clear_saved_token:
            credentials.delete()
            print("Сохранённый токен удалён.")
            return EXIT_SUCCESS
        if not args.pack:
            parser.error("укажите имя стикерпака или используйте --install-browser / --clear-saved-token")

        token, source = _resolve_token(credentials)
        output = args.output or Path(config.output_dir or default_output_dir())
        format_id = args.format or config.last_format or "auto"
        save_token = config.save_token if args.save_token is None else args.save_token
        ffmpeg_path = args.ffmpeg if args.ffmpeg is not None else config.ffmpeg_path
        if args.verbose:
            print(f"Источник токена: {source}")

        request = ConversionRequest(
            token=token,
            sticker_set=args.pack,
            output_root=output,
            format_id=format_id,
            overwrite=args.overwrite,
            ffmpeg_path=ffmpeg_path,
        )
        result = ConversionPipeline().run(request, _progress, threading.Event())

        if save_token:
            credentials.save(token)
        elif args.save_token is False:
            credentials.delete()
        config.output_dir = str(output)
        config.last_format = format_id
        config.overwrite = args.overwrite
        config.save_token = save_token
        config.ffmpeg_path = ffmpeg_path
        settings.save(config)

        print(f"Папка результата: {result.output_dir}")
        print(f"Конвертировано: {result.converted}; пропущено: {result.skipped}; ошибок: {result.failed}.")
        if result.total == 0:
            print("Анимированных TGS-стикеров в паке нет.")
        return _exit_code(result)
    except KeyboardInterrupt:
        print("\nОперация прервана пользователем.", file=sys.stderr)
        return EXIT_CANCELLED
    except TgsBoomError as exc:
        print(f"Ошибка: {redact_secret(exc, token)}", file=sys.stderr)
        if args.verbose:
            traceback.print_exc()
        return EXIT_FAILURE
    except Exception as exc:
        print(f"Неожиданная ошибка: {redact_secret(exc, token)}", file=sys.stderr)
        if args.verbose:
            traceback.print_exc()
        return EXIT_FAILURE


if __name__ == "__main__":
    raise SystemExit(main())
