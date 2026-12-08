from __future__ import annotations

import tempfile
from pathlib import Path
import tkinter as tk

from PIL import ImageGrab

from tgsboom.config import CredentialStore, SettingsStore
from tgsboom.gui import TgsBoomApp

ROOT = Path(__file__).resolve().parent.parent


class EmptyCredentials(CredentialStore):
    def get(self) -> str:
        return ""


def widget_tree(widget: tk.Widget):
    yield widget
    for child in widget.winfo_children():
        yield from widget_tree(child)


def layout_errors(root: tk.Tk) -> list[str]:
    errors = []
    root_x, root_y = root.winfo_rootx(), root.winfo_rooty()
    width, height = root.winfo_width(), root.winfo_height()
    for widget in widget_tree(root):
        if not widget.winfo_ismapped():
            continue
        left = widget.winfo_rootx() - root_x
        top = widget.winfo_rooty() - root_y
        right = left + widget.winfo_width()
        bottom = top + widget.winfo_height()
        if left < -1 or top < -1 or right > width + 1 or bottom > height + 1:
            errors.append(f"{widget!s}: {(left, top, right, bottom)} outside {(width, height)}")
    return errors


def main() -> None:
    with tempfile.TemporaryDirectory(prefix="tgsboom-gui-") as temporary:
        root = tk.Tk()
        app = TgsBoomApp(
            root,
            settings_store=SettingsStore(Path(temporary) / "settings.json"),
            credential_store=EmptyCredentials(),
        )
        root.update_idletasks()
        root.update()
        print("default", root.winfo_width(), root.winfo_height(), "layout", layout_errors(root))
        root.geometry("760x650")
        root.update_idletasks()
        root.update()
        print("minimum", root.winfo_width(), root.winfo_height(), "layout", layout_errors(root))
        root.geometry("960x760")
        root.update_idletasks()
        root.update()
        root.lift()
        root.attributes("-topmost", True)
        root.update()
        bbox = (
            root.winfo_rootx(), root.winfo_rooty(),
            root.winfo_rootx() + root.winfo_width(),
            root.winfo_rooty() + root.winfo_height(),
        )
        ImageGrab.grab(bbox=bbox, all_screens=True).save(ROOT / "docs" / "gui.png")
        app.start_conversion()
        assert "Укажите токен" in app.status_var.get()
        assert root.focus_get() is app.token_entry
        print("empty-input validation OK; screenshot saved")
        root.destroy()


if __name__ == "__main__":
    main()
