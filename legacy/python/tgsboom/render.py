from __future__ import annotations

import base64
import threading
from pathlib import Path

from playwright.sync_api import sync_playwright

from .errors import CancelledError, ConversionError, DependencyError
from .models import ProgressCallback, ProgressEvent
from .resources import resource_path
from .tgs import load_tgs

_HTML = """<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;width:100%;height:100%;overflow:hidden;background:transparent}
#container{width:100%;height:100%;background:transparent}
</style></head><body><div id="container"></div></body></html>"""


class LottieRenderer:
    def __enter__(self) -> "LottieRenderer":
        try:
            self._playwright = sync_playwright().start()
            self._browser = self._playwright.chromium.launch(headless=True)
            return self
        except Exception as exc:
            if hasattr(self, "_playwright"):
                self._playwright.stop()
            raise DependencyError(
                "Chromium для Playwright не найден или не запускается. "
                "Выполните: tgsBoom-CLI.exe --install-browser "
                "или python -m playwright install chromium. "
                f"Подробности: {exc}"
            ) from None

    def __exit__(self, *_args) -> None:
        if hasattr(self, "_browser"):
            self._browser.close()
        if hasattr(self, "_playwright"):
            self._playwright.stop()

    def render(
        self,
        tgs_path: Path,
        frames_dir: Path,
        cancel: threading.Event,
        progress: ProgressCallback | None = None,
    ) -> tuple[float, int]:
        metadata = load_tgs(tgs_path)
        lottie_path = resource_path("lottie.min.js")
        if not lottie_path.is_file():
            raise DependencyError(f"Не найден локальный ресурс: {lottie_path}")
        frames_dir.mkdir(parents=True, exist_ok=True)
        context = self._browser.new_context(
            viewport={"width": metadata.width, "height": metadata.height},
            device_scale_factor=1,
        )
        context.route(
            "**/*",
            lambda route: route.abort() if route.request.url.startswith(("http://", "https://")) else route.continue_(),
        )
        page = context.new_page()
        try:
            page.set_content(_HTML, wait_until="load")
            page.add_script_tag(path=str(lottie_path))
            page.evaluate(
                """data => {
                    window.animReady = false;
                    window.animError = null;
                    try {
                        window.anim = lottie.loadAnimation({
                            container: document.getElementById('container'),
                            renderer: 'canvas', loop: false, autoplay: false,
                            animationData: data,
                            rendererSettings: {clearCanvas: true, preserveAspectRatio: 'xMidYMid meet'}
                        });
                        window.anim.addEventListener('DOMLoaded', () => { window.animReady = true; });
                        window.anim.addEventListener('data_failed', () => { window.animError = 'Lottie data failed'; });
                    } catch (error) { window.animError = String(error); }
                }""",
                metadata.data,
            )
            page.wait_for_function("window.animReady === true || window.animError !== null", timeout=20000)
            error = page.evaluate("window.animError")
            if error:
                raise ConversionError(f"Lottie: {error}")

            for index in range(metadata.frames):
                if cancel.is_set():
                    raise CancelledError("Операция отменена.")
                data_url = page.evaluate(
                    """frame => {
                        window.anim.goToAndStop(frame, true);
                        const canvas = document.querySelector('canvas');
                        if (!canvas) throw new Error('Canvas was not created');
                        return canvas.toDataURL('image/png');
                    }""",
                    index,
                )
                try:
                    png = base64.b64decode(data_url.split(",", 1)[1], validate=True)
                except (ValueError, IndexError):
                    raise ConversionError("Chromium вернул некорректный PNG-кадр.") from None
                if not png.startswith(b"\x89PNG\r\n\x1a\n"):
                    raise ConversionError("Chromium вернул некорректный PNG-кадр.")
                (frames_dir / f"frame_{index:05d}.png").write_bytes(png)
                if progress and (index == 0 or index + 1 == metadata.frames or (index + 1) % 15 == 0):
                    progress(ProgressEvent(
                        "frames", f"Кадр {index + 1}/{metadata.frames}",
                        index + 1, metadata.frames, tgs_path.name,
                    ))
            return metadata.fps, metadata.frames
        except (CancelledError, ConversionError):
            raise
        except Exception as exc:
            raise ConversionError(f"Ошибка рендера {tgs_path.name}: {exc}") from None
        finally:
            context.close()
