import base64
import gzip
import json
import threading
from pathlib import Path

from tgsboom.errors import CancelledError, TelegramError
from tgsboom.pipeline import ConversionPipeline, ConversionRequest


PNG_BYTES = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJ"
    "AAAADUlEQVQIHWP4z8DwHwAFgAI/ScL9WQAAAABJRU5ErkJggg=="
)


class FakeTelegramClient:
    def __init__(self, stickers, failures=()):
        self.sticker_set = {"title": "Test Animals", "stickers": stickers}
        self.failures = set(failures)
        self.file_requests = []
        self.downloads = []

    def get_sticker_set(self, name):
        self.requested_name = name
        return self.sticker_set

    def get_file_path(self, file_id):
        self.file_requests.append(file_id)
        return f"downloads/{file_id}.tgs"

    def download(self, file_path, destination, cancel):
        file_id = Path(file_path).stem
        self.downloads.append(file_id)
        if file_id in self.failures:
            raise TelegramError(f"download failed for {file_id}")
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(gzip.compress(json.dumps({"op": 2}).encode("utf-8")))


class FakeRenderer:
    def __init__(self, cancel_during_render=False):
        self.cancel_during_render = cancel_during_render
        self.render_calls = []
        self.entered = False
        self.exited = False

    def __enter__(self):
        self.entered = True
        return self

    def __exit__(self, *_args):
        self.exited = True

    def render(self, tgs_path, frames_dir, cancel, progress=None):
        self.render_calls.append(tgs_path)
        if self.cancel_during_render:
            cancel.set()
            raise CancelledError("cancelled by renderer")
        frames_dir.mkdir(parents=True, exist_ok=True)
        for index in range(2):
            (frames_dir / f"frame_{index:05d}.png").write_bytes(PNG_BYTES)
        return 24.0, 2


def animated_sticker(file_id, emoji):
    return {"file_id": file_id, "emoji": emoji, "is_animated": True}


def make_request(tmp_path, overwrite=False):
    return ConversionRequest(
        token="123456:test-token",
        sticker_set="https://t.me/addstickers/Animals",
        output_root=tmp_path / "output",
        format_id="png",
        overwrite=overwrite,
    )


def test_pipeline_converts_tgs_to_png_sequence(tmp_path):
    client = FakeTelegramClient(
        [animated_sticker("one", "fire"), {"file_id": "static", "is_animated": False}]
    )
    renderer = FakeRenderer()
    events = []
    pipeline = ConversionPipeline(client=client, renderer_class=lambda: renderer)

    result = pipeline.run(make_request(tmp_path), events.append, threading.Event())

    assert client.requested_name == "Animals"
    assert client.file_requests == ["one"]
    assert client.downloads == ["one"]
    assert result.converted == 1
    assert result.failed == 0
    assert result.results[0].name == "001_fire.tgs"
    output = result.output_dir / "video" / "001_fire"
    assert sorted(path.name for path in output.iterdir()) == [
        "frame_00000.png",
        "frame_00001.png",
    ]
    assert (result.output_dir / "tgs" / "001_fire.tgs").is_file()
    assert renderer.entered and renderer.exited
    assert events[-1].stage == "done"


def test_pipeline_skips_existing_tgs_and_output(tmp_path):
    request = make_request(tmp_path)
    base_dir = request.output_root.resolve() / "Animals"
    tgs_path = base_dir / "tgs" / "001_fire.tgs"
    output = base_dir / "video" / "001_fire"
    tgs_path.parent.mkdir(parents=True)
    tgs_path.write_bytes(b"existing TGS")
    output.mkdir(parents=True)
    (output / "keep.png").write_bytes(PNG_BYTES)
    client = FakeTelegramClient([animated_sticker("one", "fire")])
    renderer = FakeRenderer()
    pipeline = ConversionPipeline(client=client, renderer_class=lambda: renderer)

    result = pipeline.run(request)

    assert result.skipped == 1
    assert result.results[0].output == output
    assert client.file_requests == []
    assert client.downloads == []
    assert renderer.render_calls == []
    assert not renderer.entered
    assert (output / "keep.png").read_bytes() == PNG_BYTES


def test_pipeline_continues_after_partial_download_failure(tmp_path):
    client = FakeTelegramClient(
        [animated_sticker("bad", "bad"), animated_sticker("good", "good")],
        failures={"bad"},
    )
    renderer = FakeRenderer()
    pipeline = ConversionPipeline(client=client, renderer_class=lambda: renderer)

    result = pipeline.run(make_request(tmp_path))

    assert result.failed == 1
    assert result.converted == 1
    assert [item.status for item in result.results] == ["error", "converted"]
    assert "download failed for bad" in result.results[0].error
    assert result.results[1].output == result.output_dir / "video" / "002_good"
    assert (result.output_dir / "video" / "002_good" / "frame_00000.png").is_file()
    assert [path.name for path in renderer.render_calls] == ["002_good.tgs"]


def test_pipeline_marks_download_cancellation_without_recording_error(tmp_path):
    class CancellingClient(FakeTelegramClient):
        def download(self, file_path, destination, cancel):
            super().download(file_path, destination, cancel)
            cancel.set()
            raise CancelledError("cancelled during download")

    client = CancellingClient([animated_sticker("one", "fire")])
    renderer = FakeRenderer()
    events = []
    pipeline = ConversionPipeline(client=client, renderer_class=lambda: renderer)

    result = pipeline.run(make_request(tmp_path), events.append, threading.Event())

    assert result.cancelled is True
    assert result.results == []
    assert renderer.render_calls == []
    assert not renderer.entered
    assert events[-1].stage == "done"


def test_pipeline_marks_render_cancellation_and_closes_renderer(tmp_path):
    client = FakeTelegramClient([animated_sticker("one", "fire")])
    renderer = FakeRenderer(cancel_during_render=True)
    pipeline = ConversionPipeline(client=client, renderer_class=lambda: renderer)

    result = pipeline.run(make_request(tmp_path), cancel=threading.Event())

    assert result.cancelled is True
    assert result.results == []
    assert renderer.entered and renderer.exited
    assert not (result.output_dir / "video" / "001_fire").exists()
