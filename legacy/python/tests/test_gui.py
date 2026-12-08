import tkinter as tk

import pytest

from tgsboom.config import CredentialStore, SettingsStore
from tgsboom.gui import TgsBoomApp
from tgsboom.models import BatchResult


class MemoryCredentials(CredentialStore):
    def __init__(self):
        self.saved = ""
        self.deleted = False

    def get(self):
        return self.saved

    def save(self, token):
        self.saved = token

    def delete(self):
        self.saved = ""
        self.deleted = True


@pytest.fixture
def app(tmp_path, monkeypatch):
    monkeypatch.delenv("TELEGRAM_BOT_TOKEN", raising=False)
    root = tk.Tk()
    credentials = MemoryCredentials()
    application = TgsBoomApp(
        root,
        settings_store=SettingsStore(tmp_path / "settings.json"),
        credential_store=credentials,
    )
    root.update_idletasks()
    root.update()
    yield application
    if root.winfo_exists():
        root.destroy()


def test_gui_layout_and_empty_input_validation(app):
    root = app.root
    assert root.winfo_width() >= 760
    assert root.winfo_height() >= 650

    app.start_conversion()

    assert "Укажите токен" in app.status_var.get()
    assert root.focus_get() is app.token_entry
    root.geometry("760x650")
    root.update_idletasks()
    root.update()
    assert app.start_button.winfo_rootx() + app.start_button.winfo_width() <= root.winfo_rootx() + root.winfo_width()
    assert app.log.winfo_rooty() + app.log.winfo_height() <= root.winfo_rooty() + root.winfo_height()


def test_gui_result_restores_controls_and_deletes_token_when_not_saving(app):
    app._running = True
    app._active_token = "123456:secret-token-value"
    app.save_token_var.set(False)
    result = BatchResult("Animals", "Animals", app._output_candidate())

    app._finish_result(result)

    assert not app._running
    assert app.credential_store.deleted
    assert "Готово: 0" in app.status_var.get()
    assert "disabled" not in app.start_button.state()


def test_gui_redacts_current_and_url_encoded_token(app):
    app.token_var.set("123456:secret-token-value")
    app._active_token = "123456:secret-token-value"

    assert "123456" not in app._safe_text("failed for 123456:secret-token-value")
    assert app._safe_text("123456%3Asecret-token-value") == "<скрыто>"
