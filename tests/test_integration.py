import gzip
import json
import os
import threading

import pytest

from tgsboom.errors import DependencyError
from tgsboom.ffmpeg import FFmpeg
from tgsboom.render import LottieRenderer


pytestmark = [
    pytest.mark.integration,
    pytest.mark.skipif(
        os.environ.get("TGSBOOM_INTEGRATION") != "1",
        reason="set TGSBOOM_INTEGRATION=1 to run renderer and FFmpeg integration tests",
    ),
]


def tiny_lottie():
    return {
        "v": "5.7.4",
        "fr": 12,
        "ip": 0,
        "op": 2,
        "w": 16,
        "h": 16,
        "nm": "tiny-test",
        "ddd": 0,
        "assets": [],
        "layers": [
            {
                "ddd": 0,
                "ind": 1,
                "ty": 4,
                "nm": "square",
                "sr": 1,
                "ks": {
                    "o": {"a": 0, "k": 100},
                    "r": {"a": 0, "k": 0},
                    "p": {"a": 0, "k": [8, 8, 0]},
                    "a": {"a": 0, "k": [0, 0, 0]},
                    "s": {"a": 0, "k": [100, 100, 100]},
                },
                "ao": 0,
                "shapes": [
                    {
                        "ty": "gr",
                        "it": [
                            {
                                "ty": "rc",
                                "d": 1,
                                "s": {"a": 0, "k": [12, 12]},
                                "p": {"a": 0, "k": [0, 0]},
                                "r": {"a": 0, "k": 0},
                            },
                            {
                                "ty": "fl",
                                "c": {"a": 0, "k": [1, 0, 0, 1]},
                                "o": {"a": 0, "k": 100},
                                "r": 1,
                                "bm": 0,
                            },
                            {
                                "ty": "tr",
                                "p": {"a": 0, "k": [0, 0]},
                                "a": {"a": 0, "k": [0, 0]},
                                "s": {"a": 0, "k": [100, 100]},
                                "r": {"a": 0, "k": 0},
                                "o": {"a": 0, "k": 100},
                                "sk": {"a": 0, "k": 0},
                                "sa": {"a": 0, "k": 0},
                            },
                        ],
                    }
                ],
                "ip": 0,
                "op": 2,
                "st": 0,
                "bm": 0,
            }
        ],
    }


def test_real_renderer_and_ffmpeg_create_webm_vp9(tmp_path):
    tgs_path = tmp_path / "tiny.tgs"
    tgs_path.write_bytes(gzip.compress(json.dumps(tiny_lottie()).encode("utf-8")))
    frames_dir = tmp_path / "frames"
    output = tmp_path / "tiny.webm"

    try:
        ffmpeg = FFmpeg()
        output_format = ffmpeg.select_format("webm-vp9")
    except DependencyError as exc:
        pytest.skip(f"FFmpeg or its VP9 encoder is unavailable: {exc}")

    try:
        with LottieRenderer() as renderer:
            fps, frame_count = renderer.render(
                tgs_path, frames_dir, threading.Event()
            )
    except DependencyError as exc:
        pytest.skip(f"Playwright Chromium is unavailable: {exc}")

    frames = sorted(frames_dir.glob("frame_*.png"))
    assert frame_count == 2
    assert len(frames) == 2
    assert all(path.read_bytes().startswith(b"\x89PNG\r\n\x1a\n") for path in frames)

    ffmpeg.encode(frames_dir, output, output_format, fps, threading.Event())

    assert output.is_file()
    assert output.stat().st_size > 0
    assert output.read_bytes().startswith(b"\x1aE\xdf\xa3")
