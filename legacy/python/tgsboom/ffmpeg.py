from __future__ import annotations

import os
import shutil
import subprocess
import threading
import time
import uuid
from pathlib import Path

from .errors import CancelledError, ConversionError, DependencyError
from .models import FORMATS, OutputFormat


class FFmpeg:
    def __init__(self, executable: str = "") -> None:
        self.executable = executable or shutil.which("ffmpeg") or ""
        if not self.executable or not Path(self.executable).is_file() and not shutil.which(self.executable):
            raise DependencyError("FFmpeg не найден. Установите его и добавьте в PATH или укажите путь к ffmpeg.exe.")

    def _run(self, args: list[str], timeout: int = 30) -> subprocess.CompletedProcess:
        try:
            return subprocess.run(
                [self.executable, *args], capture_output=True, text=True,
                encoding="utf-8", errors="replace", timeout=timeout,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
        except (OSError, subprocess.TimeoutExpired) as exc:
            raise DependencyError(f"Не удалось запустить FFmpeg: {exc}") from None

    def encoders(self) -> str:
        result = self._run(["-hide_banner", "-encoders"])
        if result.returncode != 0:
            raise DependencyError("FFmpeg не смог вернуть список кодировщиков.")
        return result.stdout

    def select_format(self, format_id: str) -> OutputFormat:
        if format_id == "png":
            return FORMATS["png"]
        available = self.encoders()
        if format_id == "auto":
            for candidate in ("prores-mov", "webm-vp9", "qtrle-mov", "webm-vp8"):
                if FORMATS[candidate].codec in available:
                    return FORMATS[candidate]
            raise DependencyError("В FFmpeg нет поддерживаемых кодировщиков. Выберите PNG или установите полную сборку FFmpeg.")
        if format_id not in FORMATS:
            raise DependencyError(f"Неизвестный формат: {format_id}")
        fmt = FORMATS[format_id]
        if fmt.codec not in available:
            raise DependencyError(f"FFmpeg собран без кодировщика {fmt.codec}. Выберите другой формат.")
        return fmt

    def encode(
        self,
        frames_dir: Path,
        output_path: Path,
        fmt: OutputFormat,
        fps: float,
        cancel: threading.Event,
    ) -> Path:
        if fmt.extension is None:
            return export_png_sequence(frames_dir, output_path, cancel)

        output_path.parent.mkdir(parents=True, exist_ok=True)
        temporary = output_path.with_name(f".{output_path.stem}-{uuid.uuid4().hex}.tmp.{fmt.extension}")
        command = [
            self.executable, "-hide_banner", "-loglevel", "error", "-n",
            "-framerate", f"{fps:g}", "-i", str(frames_dir / "frame_%05d.png"),
            "-c:v", fmt.codec, "-pix_fmt", fmt.pixel_format,
            *fmt.ffmpeg_args, str(temporary),
        ]
        try:
            process = subprocess.Popen(
                command, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                text=True, encoding="utf-8", errors="replace",
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
        except OSError as exc:
            raise ConversionError(f"Не удалось запустить FFmpeg: {exc}") from None

        started = time.monotonic()
        try:
            while True:
                if cancel.is_set():
                    process.kill()
                    process.communicate()
                    raise CancelledError("Операция отменена.")
                if time.monotonic() - started > 600:
                    process.kill()
                    process.communicate()
                    raise ConversionError("FFmpeg превысил ограничение 10 минут на один стикер.")
                try:
                    _stdout, stderr = process.communicate(timeout=0.25)
                    break
                except subprocess.TimeoutExpired:
                    continue
            if process.returncode != 0:
                details = stderr[-4000:].strip() or f"код {process.returncode}"
                raise ConversionError(f"FFmpeg: {details}")
            os.replace(temporary, output_path)
            return output_path
        finally:
            temporary.unlink(missing_ok=True)


def export_png_sequence(frames_dir: Path, output_dir: Path, cancel: threading.Event) -> Path:
    output_dir.parent.mkdir(parents=True, exist_ok=True)
    temporary = output_dir.with_name(f".{output_dir.name}-{uuid.uuid4().hex}.tmp")
    temporary.mkdir()
    try:
        for frame in sorted(frames_dir.glob("frame_*.png")):
            if cancel.is_set():
                raise CancelledError("Операция отменена.")
            shutil.copy2(frame, temporary / frame.name)
        if output_dir.exists():
            shutil.rmtree(output_dir)
        os.replace(temporary, output_dir)
        return output_dir
    finally:
        shutil.rmtree(temporary, ignore_errors=True)
