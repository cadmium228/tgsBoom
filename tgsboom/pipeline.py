from __future__ import annotations

import shutil
import tempfile
import threading
from dataclasses import dataclass, field
from pathlib import Path
from typing import Type

from .errors import CancelledError, TgsBoomError
from .ffmpeg import FFmpeg
from .models import FORMATS, BatchResult, ProgressCallback, ProgressEvent, StickerResult
from .render import LottieRenderer
from .telegram import TelegramClient
from .utils import extract_set_name, sanitize_filename


@dataclass
class ConversionRequest:
    token: str = field(repr=False)
    sticker_set: str
    output_root: Path
    format_id: str = "auto"
    overwrite: bool = False
    ffmpeg_path: str = ""


class ConversionPipeline:
    def __init__(
        self,
        client: TelegramClient | None = None,
        renderer_class: Type[LottieRenderer] = LottieRenderer,
    ) -> None:
        self.client = client
        self.renderer_class = renderer_class

    @staticmethod
    def _emit(callback: ProgressCallback | None, stage: str, message: str, current: int = 0, total: int = 0, sticker: str = "") -> None:
        if callback:
            callback(ProgressEvent(stage, message, current, total, sticker))

    def run(
        self,
        request: ConversionRequest,
        progress: ProgressCallback | None = None,
        cancel: threading.Event | None = None,
    ) -> BatchResult:
        cancel = cancel or threading.Event()
        name = extract_set_name(request.sticker_set)
        client = self.client or TelegramClient(request.token)
        self._emit(progress, "metadata", f"Получаю стикерпак {name}…")
        sticker_set = client.get_sticker_set(name)
        title = str(sticker_set.get("title") or name)
        animated = [item for item in sticker_set["stickers"] if isinstance(item, dict) and item.get("is_animated")]
        base_dir = request.output_root.expanduser().resolve() / sanitize_filename(name)
        result = BatchResult(name, title, base_dir)

        if not animated:
            self._emit(progress, "done", "В этом паке нет анимированных TGS-стикеров.")
            return result

        ffmpeg = FFmpeg(request.ffmpeg_path) if request.format_id != "png" else None
        fmt = ffmpeg.select_format(request.format_id) if ffmpeg else FORMATS["png"]
        total = len(animated)
        tgs_dir = base_dir / "tgs"
        video_dir = base_dir / "video"
        tgs_dir.mkdir(parents=True, exist_ok=True)
        video_dir.mkdir(parents=True, exist_ok=True)
        downloaded: list[tuple[int, Path]] = []

        try:
            for index, sticker in enumerate(animated, 1):
                if cancel.is_set():
                    raise CancelledError("Операция отменена.")
                emoji = str(sticker.get("emoji") or "sticker")
                filename = sanitize_filename(f"{index:03d}_{emoji}.tgs")
                destination = tgs_dir / filename
                self._emit(progress, "download", f"Скачивание {index}/{total}: {filename}", index, total, filename)
                try:
                    if request.overwrite or not destination.exists():
                        file_id = sticker.get("file_id")
                        if not isinstance(file_id, str) or not file_id:
                            raise TgsBoomError("Telegram не вернул file_id.")
                        file_path = client.get_file_path(file_id)
                        client.download(file_path, destination, cancel)
                    downloaded.append((index, destination))
                except CancelledError:
                    raise
                except Exception as exc:
                    result.results.append(StickerResult(filename, "error", error=str(exc)))
                    self._emit(progress, "item", f"Ошибка загрузки {filename}: {exc}", index, total, filename)

            pending: list[tuple[int, Path, Path]] = []
            for index, tgs_path in downloaded:
                output = video_dir / (f"{tgs_path.stem}.{fmt.extension}" if fmt.extension else tgs_path.stem)
                if output.exists() and not request.overwrite:
                    result.results.append(StickerResult(tgs_path.name, "skipped", output))
                    self._emit(progress, "item", f"Пропущен существующий файл: {output.name}", index, total, tgs_path.name)
                else:
                    pending.append((index, tgs_path, output))

            if pending:
                self._emit(progress, "render", f"Выбран формат: {fmt.label}")
                with tempfile.TemporaryDirectory(prefix="tgsboom_") as temporary:
                    workdir = Path(temporary)
                    with self.renderer_class() as renderer:
                        for index, tgs_path, output in pending:
                            if cancel.is_set():
                                raise CancelledError("Операция отменена.")
                            self._emit(progress, "convert", f"Конвертация {index}/{total}: {tgs_path.name}", index, total, tgs_path.name)
                            frames_dir = workdir / f"{index:03d}_frames"
                            try:
                                fps, _frames = renderer.render(tgs_path, frames_dir, cancel, progress)
                                if ffmpeg:
                                    ffmpeg.encode(frames_dir, output, fmt, fps, cancel)
                                else:
                                    from .ffmpeg import export_png_sequence
                                    export_png_sequence(frames_dir, output, cancel)
                                result.results.append(StickerResult(tgs_path.name, "converted", output))
                                self._emit(progress, "item", f"Готово: {output.name}", index, total, tgs_path.name)
                            except CancelledError:
                                raise
                            except Exception as exc:
                                result.results.append(StickerResult(tgs_path.name, "error", output, str(exc)))
                                self._emit(progress, "item", f"Ошибка конвертации {tgs_path.name}: {exc}", index, total, tgs_path.name)
                            finally:
                                shutil.rmtree(frames_dir, ignore_errors=True)
        except CancelledError:
            result.cancelled = True
            self._emit(progress, "done", "Операция отменена.", total=total)
            return result

        self._emit(
            progress, "done",
            f"Готово: {result.converted}; пропущено: {result.skipped}; ошибок: {result.failed}.",
            total=total,
        )
        return result
