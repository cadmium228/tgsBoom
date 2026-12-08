from __future__ import annotations

import sys
from pathlib import Path


def resource_path(filename: str) -> Path:
    if getattr(sys, "frozen", False):
        base = Path(getattr(sys, "_MEIPASS")) / "tgsboom" / "assets"
    else:
        base = Path(__file__).resolve().parent / "assets"
    return base / filename
