from __future__ import annotations

import subprocess

from playwright._impl._driver import compute_driver_executable

from .errors import DependencyError


def install_chromium() -> None:
    node, cli = compute_driver_executable()
    try:
        result = subprocess.run([str(node), str(cli), "install", "chromium"], check=False)
    except OSError as exc:
        raise DependencyError(f"Не удалось запустить установщик Chromium: {exc}") from None
    if result.returncode != 0:
        raise DependencyError(f"Установка Chromium завершилась с кодом {result.returncode}.")
