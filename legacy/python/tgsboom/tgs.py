from __future__ import annotations

import gzip
import json
import math
from dataclasses import dataclass
from pathlib import Path

from .errors import ValidationError

MAX_TGS_BYTES = 16 * 1024 * 1024
MAX_JSON_BYTES = 64 * 1024 * 1024
MAX_DIMENSION = 4096
MAX_FRAMES = 1800
MAX_FPS = 120


@dataclass(frozen=True)
class TgsMetadata:
    data: dict
    width: int
    height: int
    frames: int
    fps: float


def _finite_number(data: dict, key: str, default: float | None = None) -> float:
    value = data.get(key, default)
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value):
        raise ValidationError(f"Lottie содержит некорректное значение {key}.")
    return float(value)


def load_tgs(path: Path) -> TgsMetadata:
    try:
        if path.stat().st_size > MAX_TGS_BYTES:
            raise ValidationError("TGS-файл превышает ограничение 16 МиБ.")
        raw = path.read_bytes()
        if raw[:2] == b"\x1f\x8b":
            with path.open("rb") as compressed:
                with gzip.GzipFile(fileobj=compressed) as archive:
                    decoded = archive.read(MAX_JSON_BYTES + 1)
        else:
            decoded = raw
        if len(decoded) > MAX_JSON_BYTES:
            raise ValidationError("Распакованный Lottie превышает ограничение 64 МиБ.")
        data = json.loads(decoded)
    except ValidationError:
        raise
    except (OSError, EOFError, gzip.BadGzipFile, UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise ValidationError(f"Не удалось прочитать TGS: {exc}") from None

    if not isinstance(data, dict):
        raise ValidationError("Lottie JSON должен быть объектом.")
    width = _finite_number(data, "w", 512)
    height = _finite_number(data, "h", 512)
    fps = _finite_number(data, "fr", 60)
    first = _finite_number(data, "ip", 0)
    last = _finite_number(data, "op")
    if not 1 <= width <= MAX_DIMENSION or not 1 <= height <= MAX_DIMENSION:
        raise ValidationError(f"Размер кадра должен быть от 1 до {MAX_DIMENSION} пикселей.")
    if not 1 <= fps <= MAX_FPS:
        raise ValidationError(f"FPS должен быть от 1 до {MAX_FPS}.")
    if first < 0 or last <= first:
        raise ValidationError("Lottie содержит некорректный диапазон кадров.")
    frames = int(math.ceil(last - first))
    if frames > MAX_FRAMES:
        raise ValidationError(f"Анимация длиннее {MAX_FRAMES} кадров и не может быть обработана.")
    return TgsMetadata(data, int(width), int(height), frames, fps)
