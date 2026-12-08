import json

import pytest

from tgsboom.config import AppConfig, SettingsStore
from tgsboom.errors import ConfigError


@pytest.fixture
def settings_store(tmp_path, monkeypatch):
    default_output = tmp_path / "default-output"
    monkeypatch.setattr("tgsboom.config.default_output_dir", lambda: default_output)
    return SettingsStore(tmp_path / "settings" / "settings.json"), default_output


def test_settings_roundtrip(settings_store, tmp_path):
    store, _ = settings_store
    config = AppConfig(
        output_dir=str(tmp_path / "output"),
        last_format="webm-vp9",
        overwrite=True,
        save_token=True,
        ffmpeg_path=str(tmp_path / "tools" / "ffmpeg.exe"),
    )

    store.save(config)

    assert store.load() == config
    assert json.loads(store.path.read_text(encoding="utf-8"))["last_format"] == "webm-vp9"


def test_settings_load_missing_file_uses_isolated_default(settings_store):
    store, default_output = settings_store

    config = store.load()

    assert config == AppConfig(output_dir=str(default_output))


def test_settings_ignores_unknown_fields_and_resets_unknown_format(settings_store, tmp_path):
    store, _ = settings_store
    store.path.parent.mkdir(parents=True)
    store.path.write_text(
        json.dumps(
            {
                "output_dir": str(tmp_path / "output"),
                "last_format": "avi",
                "overwrite": False,
                "save_token": False,
                "unknown": "ignored",
            }
        ),
        encoding="utf-8",
    )

    config = store.load()

    assert config.last_format == "auto"
    assert not hasattr(config, "unknown")


@pytest.mark.parametrize("output_dir", ["", "   ", None, 42])
def test_settings_replaces_missing_or_invalid_output_dir(settings_store, output_dir):
    store, default_output = settings_store
    store.path.parent.mkdir(parents=True)
    store.path.write_text(json.dumps({"output_dir": output_dir}), encoding="utf-8")

    assert store.load().output_dir == str(default_output)


@pytest.mark.parametrize("field", ["overwrite", "save_token"])
@pytest.mark.parametrize("value", [1, 0, "true", None])
def test_settings_rejects_non_boolean_flags(settings_store, field, value):
    store, _ = settings_store
    store.path.parent.mkdir(parents=True)
    store.path.write_text(json.dumps({field: value}), encoding="utf-8")

    with pytest.raises(ConfigError, match="некорректный тип параметра"):
        store.load()


@pytest.mark.parametrize("contents", ["{not json", "[]", "null", '"text"'])
def test_settings_rejects_malformed_or_non_object_json(settings_store, contents):
    store, _ = settings_store
    store.path.parent.mkdir(parents=True)
    store.path.write_text(contents, encoding="utf-8")

    with pytest.raises(ConfigError):
        store.load()
