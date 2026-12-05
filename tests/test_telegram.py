import threading
from unittest.mock import Mock, call

import pytest
import requests

from tgsboom.errors import CancelledError, TelegramError, ValidationError
from tgsboom.telegram import TelegramClient


TOKEN = "123456:secret-token"


def make_session():
    return Mock(spec=requests.Session)


def make_response(payload=None, chunks=(), headers=None):
    response = Mock(spec=requests.Response)
    response.raise_for_status.return_value = None
    response.json.return_value = payload
    response.headers = headers or {}
    response.iter_content.return_value = iter(chunks)
    return response


@pytest.mark.parametrize("token", ["", "missing-colon", "  ", "123:has space", "123:line\nbreak"])
def test_client_rejects_invalid_tokens(token):
    with pytest.raises(ValidationError):
        TelegramClient(token, session=make_session())


def test_api_methods_use_expected_urls_and_parameters():
    session = make_session()
    sticker_set = {"title": "Animals", "stickers": [{"file_id": "one"}]}
    session.get.side_effect = [
        make_response({"ok": True, "result": sticker_set}),
        make_response({"ok": True, "result": {"file_path": "stickers/one.tgs"}}),
    ]
    client = TelegramClient(TOKEN, session=session)

    assert client.get_sticker_set("Animals") == sticker_set
    assert client.get_file_path("one") == "stickers/one.tgs"
    assert session.get.call_args_list == [
        call(
            f"https://api.telegram.org/bot{TOKEN}/getStickerSet",
            params={"name": "Animals"},
            timeout=(10, 30),
        ),
        call(
            f"https://api.telegram.org/bot{TOKEN}/getFile",
            params={"file_id": "one"},
            timeout=(10, 30),
        ),
    ]


@pytest.mark.parametrize(
    ("payload", "message"),
    [
        ([], "неожиданный ответ|неизвестная ошибка"),
        ({"ok": False, "description": "denied"}, "denied"),
        ({"ok": True, "result": []}, "неожиданный ответ"),
    ],
)
def test_api_rejects_invalid_payloads(payload, message):
    session = make_session()
    session.get.return_value = make_response(payload)
    client = TelegramClient(TOKEN, session=session)

    with pytest.raises(TelegramError, match=message):
        client.get_file_path("one")


def test_api_rejects_non_json_response():
    session = make_session()
    response = make_response()
    response.json.side_effect = ValueError("not JSON")
    session.get.return_value = response
    client = TelegramClient(TOKEN, session=session)

    with pytest.raises(TelegramError, match="некорректный JSON"):
        client.get_file_path("one")


@pytest.mark.parametrize("stickers", [None, {}, "not-a-list"])
def test_get_sticker_set_requires_sticker_list(stickers):
    session = make_session()
    session.get.return_value = make_response(
        {"ok": True, "result": {"title": "Broken", "stickers": stickers}}
    )
    client = TelegramClient(TOKEN, session=session)

    with pytest.raises(TelegramError, match="списка стикеров"):
        client.get_sticker_set("Broken")


@pytest.mark.parametrize("file_path", [None, "", 42])
def test_get_file_path_requires_nonempty_string(file_path):
    session = make_session()
    session.get.return_value = make_response(
        {"ok": True, "result": {"file_path": file_path}}
    )
    client = TelegramClient(TOKEN, session=session)

    with pytest.raises(TelegramError, match="путь к файлу"):
        client.get_file_path("one")


def test_connection_errors_redact_token():
    session = make_session()
    session.get.side_effect = requests.ConnectionError(
        f"failed at https://api.telegram.org/bot{TOKEN}/getFile"
    )
    client = TelegramClient(TOKEN, session=session)

    with pytest.raises(TelegramError) as caught:
        client.get_file_path("one")

    assert TOKEN not in str(caught.value)
    assert "<скрыто>" in str(caught.value)


def test_http_errors_redact_token():
    session = make_session()
    response = make_response()
    response.raise_for_status.side_effect = requests.HTTPError(
        f"403 for bot{TOKEN}/getFile"
    )
    session.get.return_value = response
    client = TelegramClient(TOKEN, session=session)

    with pytest.raises(TelegramError) as caught:
        client.get_file_path("one")

    assert TOKEN not in str(caught.value)
    assert "<скрыто>" in str(caught.value)


def test_download_streams_to_destination_and_closes_response(tmp_path):
    session = make_session()
    response = make_response(
        chunks=[b"first", b"", b"-second"],
        headers={"Content-Length": "12"},
    )
    session.get.return_value = response
    client = TelegramClient(TOKEN, session=session)
    destination = tmp_path / "nested" / "sticker.tgs"

    client.download("stickers/one.tgs", destination)

    assert destination.read_bytes() == b"first-second"
    assert not destination.with_suffix(".tgs.part").exists()
    response.close.assert_called_once_with()
    session.get.assert_called_once_with(
        f"https://api.telegram.org/file/bot{TOKEN}/stickers/one.tgs",
        stream=True,
        timeout=(10, 60),
    )


def test_download_rejects_oversized_content_length_before_reading(tmp_path, monkeypatch):
    monkeypatch.setattr("tgsboom.telegram.MAX_DOWNLOAD_BYTES", 5)
    session = make_session()
    response = make_response(headers={"Content-Length": "6"})
    session.get.return_value = response
    client = TelegramClient(TOKEN, session=session)
    destination = tmp_path / "sticker.tgs"

    with pytest.raises(TelegramError, match="16 МиБ"):
        client.download("stickers/one.tgs", destination)

    response.iter_content.assert_not_called()
    response.close.assert_called_once_with()
    assert not destination.exists()


def test_download_enforces_streamed_limit_and_removes_partial_file(tmp_path, monkeypatch):
    monkeypatch.setattr("tgsboom.telegram.MAX_DOWNLOAD_BYTES", 5)
    session = make_session()
    response = make_response(chunks=[b"1234", b"56"])
    session.get.return_value = response
    client = TelegramClient(TOKEN, session=session)
    destination = tmp_path / "sticker.tgs"

    with pytest.raises(TelegramError, match="16 МиБ"):
        client.download("stickers/one.tgs", destination)

    response.close.assert_called_once_with()
    assert not destination.exists()
    assert not destination.with_suffix(".tgs.part").exists()


def test_download_cancellation_removes_partial_file_and_closes_response(tmp_path):
    session = make_session()
    response = make_response(chunks=[b"data"])
    session.get.return_value = response
    client = TelegramClient(TOKEN, session=session)
    destination = tmp_path / "sticker.tgs"
    cancel = threading.Event()
    cancel.set()

    with pytest.raises(CancelledError):
        client.download("stickers/one.tgs", destination, cancel)

    response.close.assert_called_once_with()
    assert not destination.exists()
    assert not destination.with_suffix(".tgs.part").exists()
