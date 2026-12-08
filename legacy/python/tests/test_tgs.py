import gzip
import json

import pytest

from tgsboom.errors import ValidationError
from tgsboom.tgs import MAX_FRAMES, load_tgs


def write_tgs(path, payload, compressed=True):
    raw = payload if isinstance(payload, bytes) else json.dumps(payload).encode("utf-8")
    path.write_bytes(gzip.compress(raw) if compressed else raw)
    return path


def test_load_tgs_reads_gzip_json_and_metadata(tmp_path):
    payload = {
        "w": 320.0,
        "h": 240,
        "fr": 29.97,
        "ip": 2,
        "op": 12.2,
        "layers": [],
    }
    path = write_tgs(tmp_path / "sticker.tgs", payload)

    metadata = load_tgs(path)

    assert metadata.data == payload
    assert (metadata.width, metadata.height) == (320, 240)
    assert metadata.frames == 11
    assert metadata.fps == pytest.approx(29.97)


def test_load_tgs_accepts_plain_json_and_applies_defaults(tmp_path):
    path = write_tgs(tmp_path / "plain.tgs", {"op": 2}, compressed=False)

    metadata = load_tgs(path)

    assert (metadata.width, metadata.height) == (512, 512)
    assert metadata.frames == 2
    assert metadata.fps == 60


def test_load_tgs_rejects_oversized_compressed_file(tmp_path, monkeypatch):
    monkeypatch.setattr("tgsboom.tgs.MAX_TGS_BYTES", 4)
    path = tmp_path / "large.tgs"
    path.write_bytes(b"12345")

    with pytest.raises(ValidationError, match="16 МиБ"):
        load_tgs(path)


@pytest.mark.parametrize("compressed", [False, True])
def test_load_tgs_rejects_oversized_decoded_json(tmp_path, monkeypatch, compressed):
    monkeypatch.setattr("tgsboom.tgs.MAX_JSON_BYTES", 8)
    path = write_tgs(tmp_path / "expanded.tgs", b'{"op":100}', compressed=compressed)

    with pytest.raises(ValidationError, match="64 МиБ"):
        load_tgs(path)


@pytest.mark.parametrize(
    "contents",
    [
        b"\x1f\x8bnot-a-gzip",
        b"{not json",
        b"\xff",
    ],
)
def test_load_tgs_wraps_malformed_input_in_validation_error(tmp_path, contents):
    path = tmp_path / "broken.tgs"
    path.write_bytes(contents)

    with pytest.raises(ValidationError, match="Не удалось прочитать TGS"):
        load_tgs(path)


def test_load_tgs_wraps_truncated_gzip_in_validation_error(tmp_path):
    path = tmp_path / "truncated.tgs"
    path.write_bytes(gzip.compress(b'{"op": 1}')[:-2])

    with pytest.raises(ValidationError, match="Не удалось прочитать TGS"):
        load_tgs(path)


@pytest.mark.parametrize("payload", [[], None, "text", 42])
def test_load_tgs_requires_json_object(tmp_path, payload):
    path = write_tgs(tmp_path / "non-object.tgs", payload)

    with pytest.raises(ValidationError, match="должен быть объектом"):
        load_tgs(path)


@pytest.mark.parametrize(
    "payload",
    [
        {},
        {"op": 1, "w": True},
        {"op": 1, "h": float("nan")},
        {"op": 1, "fr": float("inf")},
        {"op": 1, "w": 0},
        {"op": 1, "h": 4097},
        {"op": 1, "fr": 0},
        {"op": 1, "fr": 121},
        {"ip": -1, "op": 1},
        {"ip": 2, "op": 2},
        {"ip": 3, "op": 2},
        {"op": MAX_FRAMES + 1},
    ],
)
def test_load_tgs_rejects_invalid_lottie_metadata(tmp_path, payload):
    path = write_tgs(tmp_path / "invalid-metadata.tgs", payload)

    with pytest.raises(ValidationError):
        load_tgs(path)
