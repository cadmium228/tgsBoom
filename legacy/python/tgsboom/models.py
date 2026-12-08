from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Literal


@dataclass(frozen=True)
class OutputFormat:
    id: str
    label: str
    extension: str | None
    codec: str | None = None
    pixel_format: str | None = None
    ffmpeg_args: tuple[str, ...] = ()


FORMATS = {
    "webm-vp9": OutputFormat(
        "webm-vp9",
        "WebM VP9 — прозрачность, небольшой размер",
        "webm",
        "libvpx-vp9",
        "yuva420p",
        ("-b:v", "0", "-crf", "28", "-auto-alt-ref", "0"),
    ),
    "prores-mov": OutputFormat(
        "prores-mov",
        "MOV ProRes 4444 — монтаж, прозрачность",
        "mov",
        "prores_ks",
        "yuva444p10le",
        ("-profile:v", "4444", "-qscale:v", "9"),
    ),
    "qtrle-mov": OutputFormat(
        "qtrle-mov",
        "MOV Animation — без потерь, прозрачность",
        "mov",
        "qtrle",
        "argb",
    ),
    "prores-mxf": OutputFormat(
        "prores-mxf",
        "MXF ProRes 4444 — вещательный формат",
        "mxf",
        "prores_ks",
        "yuva444p10le",
        ("-profile:v", "4444", "-qscale:v", "9"),
    ),
    "webm-vp8": OutputFormat(
        "webm-vp8",
        "WebM VP8 — прозрачность, совместимость",
        "webm",
        "libvpx",
        "yuva420p",
        ("-b:v", "2M"),
    ),
    "png": OutputFormat("png", "PNG — последовательность кадров", None),
}

FORMAT_LABELS = {fmt.label: fmt.id for fmt in FORMATS.values()}


@dataclass(frozen=True)
class ProgressEvent:
    stage: str
    message: str
    current: int = 0
    total: int = 0
    sticker: str = ""


ProgressCallback = Callable[[ProgressEvent], None]


@dataclass
class StickerResult:
    name: str
    status: Literal["converted", "skipped", "error"]
    output: Path | None = None
    error: str = ""


@dataclass
class BatchResult:
    pack_name: str
    pack_title: str
    output_dir: Path
    results: list[StickerResult] = field(default_factory=list)
    cancelled: bool = False

    @property
    def converted(self) -> int:
        return sum(item.status == "converted" for item in self.results)

    @property
    def skipped(self) -> int:
        return sum(item.status == "skipped" for item in self.results)

    @property
    def failed(self) -> int:
        return sum(item.status == "error" for item in self.results)

    @property
    def total(self) -> int:
        return len(self.results)
