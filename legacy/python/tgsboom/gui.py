from __future__ import annotations

import ctypes
from ctypes import wintypes
from datetime import datetime
import os
from pathlib import Path
import queue
import re
import sys
import threading
import tkinter as tk
from tkinter import filedialog, font as tkfont, messagebox, ttk
from typing import Callable
from urllib.parse import quote

from .config import AppConfig, CredentialStore, SettingsStore
from .errors import TgsBoomError
from .models import FORMATS, BatchResult, ProgressEvent
from .pipeline import ConversionPipeline, ConversionRequest
from .resources import resource_path
from .utils import default_output_dir, redact_secret

CANVAS = "#000000"
SURFACE = "#161617"
SURFACE_RAISED = "#1d1d1f"
SURFACE_HOVER = "#2c2c2e"
TEXT = "#f5f5f7"
TEXT_SECONDARY = "#a1a1a6"
TEXT_DISABLED = "#6e6e73"
FIELD_BORDER = "#86868b"
ACTION = "#f5f5f7"
ACTION_HOVER = "#ffffff"
ACTION_PRESSED = "#d9d9de"
ON_ACTION = "#000000"
FOCUS = "#2997ff"
DANGER = "#ff453a"
SUCCESS = "#30d158"

SPACE_4 = 4
SPACE_8 = 8
SPACE_12 = 12
SPACE_16 = 16
SPACE_20 = 20
SPACE_24 = 24
SPACE_32 = 32

WINDOW_WIDTH = 960
WINDOW_HEIGHT = 760
MIN_WIDTH = 760
MIN_HEIGHT = 650
LABEL_COLUMN = 104
PROGRESS_THICKNESS = 8
POLL_INTERVAL_MS = 80
MAX_LOG_LINES = 1000
FR_PRIVATE = 0x10

AUTO_LABEL = "Автоматически"
TOKEN_PATTERN = re.compile(r"(?<![\w:-])\d{4,16}:[A-Za-z0-9_-]{16,}")


class TgsBoomApp:
    def __init__(
        self,
        root: tk.Tk,
        settings_store: SettingsStore | None = None,
        credential_store: CredentialStore | None = None,
        pipeline_factory: Callable[[], ConversionPipeline] = ConversionPipeline,
    ) -> None:
        self.root = root
        self.settings_store = settings_store or SettingsStore()
        self.credential_store = credential_store or CredentialStore()
        self.pipeline_factory = pipeline_factory
        self.event_queue: queue.Queue[tuple[str, object]] = queue.Queue()
        self.cancel_event = threading.Event()
        self._worker: threading.Thread | None = None
        self._running = False
        self._closing = False
        self._destroyed = False
        self._poll_after: str | None = None
        self._active_token = ""
        self._last_output_dir: Path | None = None
        self._current_sticker_index = 0
        self._total_stickers = 0
        self._startup_messages: list[str] = []
        self._gdi32: ctypes.WinDLL | None = None
        self._font_registered = False

        self._register_font()
        self.config = self._load_settings()
        initial_token = os.environ.get("TELEGRAM_BOT_TOKEN", "").strip()
        if not initial_token:
            try:
                initial_token = self.credential_store.get().strip()
            except Exception as exc:
                self._startup_messages.append(f"Не удалось прочитать сохранённый токен: {exc}")

        self._create_variables(initial_token)
        self._configure_window()
        self._create_fonts()
        self._configure_styles()
        self._build_ui()
        self._bind_shortcuts()
        self._set_running(False)
        self._update_open_state()
        self._poll_after = self.root.after(POLL_INTERVAL_MS, self._drain_queue)

        for message in self._startup_messages:
            self._append_log(message, "error")
        self.root.after_idle(self._set_initial_focus)

    def _load_settings(self) -> AppConfig:
        try:
            return self.settings_store.load()
        except (TgsBoomError, OSError, ValueError, TypeError) as exc:
            self._startup_messages.append(f"Настройки не загружены: {exc}")
            return AppConfig(output_dir=str(default_output_dir()))

    def _create_variables(self, token: str) -> None:
        self.token_var = tk.StringVar(self.root, value=token)
        self.save_token_var = tk.BooleanVar(self.root, value=self.config.save_token)
        self.pack_var = tk.StringVar(self.root)
        self.output_var = tk.StringVar(self.root, value=self.config.output_dir)
        self._format_ids = {AUTO_LABEL: "auto", **{fmt.label: key for key, fmt in FORMATS.items()}}
        self._format_labels = {key: label for label, key in self._format_ids.items()}
        self.format_var = tk.StringVar(
            self.root,
            value=self._format_labels.get(self.config.last_format, AUTO_LABEL),
        )
        self.overwrite_var = tk.BooleanVar(self.root, value=self.config.overwrite)
        self.status_var = tk.StringVar(self.root, value="Готов к работе.")
        self.progress_var = tk.DoubleVar(self.root, value=0.0)
        self.progress_text_var = tk.StringVar(self.root, value="0%")

    def _configure_window(self) -> None:
        self.root.title("tgsBoom — монтажный стол TGS")
        try:
            self.root.iconbitmap(str(resource_path("tgsboom.ico")))
        except tk.TclError:
            pass
        self.root.minsize(MIN_WIDTH, MIN_HEIGHT)
        self.root.configure(background=CANVAS)
        screen_width = self.root.winfo_screenwidth()
        screen_height = self.root.winfo_screenheight()
        width = min(WINDOW_WIDTH, max(MIN_WIDTH, screen_width - 2 * SPACE_32))
        height = min(WINDOW_HEIGHT, max(MIN_HEIGHT, screen_height - 2 * SPACE_32))
        x = max(0, (screen_width - width) // 2)
        y = max(0, (screen_height - height) // 2)
        self.root.geometry(f"{width}x{height}+{x}+{y}")
        self.root.protocol("WM_DELETE_WINDOW", self.on_close)
        self.root.bind("<Destroy>", self._on_root_destroy, add="+")

    def _register_font(self) -> None:
        if os.name != "nt" or sys.platform != "win32":
            return
        font_path = resource_path("Geologica.ttf")
        if not font_path.is_file():
            return
        try:
            gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
            add_font = gdi32.AddFontResourceExW
            add_font.argtypes = (wintypes.LPCWSTR, wintypes.DWORD, wintypes.LPVOID)
            add_font.restype = ctypes.c_int
            remove_font = gdi32.RemoveFontResourceExW
            remove_font.argtypes = add_font.argtypes
            remove_font.restype = ctypes.c_int
            if add_font(str(font_path), FR_PRIVATE, None) > 0:
                self._gdi32 = gdi32
                self._font_registered = True
        except (AttributeError, OSError, TypeError, ValueError):
            self._gdi32 = None
            self._font_registered = False

    def _create_fonts(self) -> None:
        families = set(tkfont.families(self.root))
        family = "Geologica" if "Geologica" in families else "Segoe UI"
        self.title_font = tkfont.Font(self.root, family=family, size=24, weight="normal")
        self.section_font = tkfont.Font(self.root, family=family, size=14, weight="normal")
        self.body_font = tkfont.Font(self.root, family=family, size=11, weight="normal")
        self.small_font = tkfont.Font(self.root, family=family, size=10, weight="normal")
        self.caption_font = tkfont.Font(self.root, family=family, size=9, weight="normal")

    def _configure_styles(self) -> None:
        style = ttk.Style(self.root)
        if "clam" in style.theme_names():
            style.theme_use("clam")
        self.style = style

        style.configure("TFrame", background=CANVAS)
        style.configure("Surface.TFrame", background=SURFACE)
        style.configure("TLabel", background=CANVAS, foreground=TEXT, font=self.body_font)
        style.configure("Title.TLabel", font=self.title_font)
        style.configure("Section.TLabel", background=SURFACE, foreground=TEXT, font=self.section_font)
        style.configure("Form.TLabel", background=SURFACE, foreground=TEXT_SECONDARY, font=self.small_font)
        style.configure("SurfaceBody.TLabel", background=SURFACE, foreground=TEXT, font=self.body_font)
        style.configure("Secondary.TLabel", foreground=TEXT_SECONDARY, font=self.small_font)
        style.configure("Caption.TLabel", foreground=TEXT_SECONDARY, font=self.caption_font)
        style.configure("SurfaceCaption.TLabel", background=SURFACE, foreground=TEXT_SECONDARY, font=self.caption_font)
        style.configure("StatusError.TLabel", background=SURFACE, foreground=DANGER, font=self.body_font)
        style.configure("StatusSuccess.TLabel", background=SURFACE, foreground=SUCCESS, font=self.body_font)
        style.configure("StatusMuted.TLabel", background=SURFACE, foreground=TEXT_SECONDARY, font=self.body_font)

        style.configure(
            "TEntry",
            fieldbackground=SURFACE_RAISED,
            background=SURFACE_RAISED,
            foreground=TEXT,
            insertcolor=TEXT,
            bordercolor=FIELD_BORDER,
            lightcolor=SURFACE_RAISED,
            darkcolor=SURFACE_RAISED,
            borderwidth=1,
            padding=SPACE_8,
            font=self.body_font,
        )
        style.map(
            "TEntry",
            bordercolor=[("focus", FOCUS), ("disabled", SURFACE_HOVER)],
            lightcolor=[("focus", FOCUS)],
            darkcolor=[("focus", FOCUS)],
            fieldbackground=[("disabled", SURFACE), ("readonly", SURFACE_RAISED)],
            foreground=[("disabled", TEXT_DISABLED)],
        )
        style.configure(
            "TCombobox",
            fieldbackground=SURFACE_RAISED,
            background=SURFACE_RAISED,
            foreground=TEXT,
            insertcolor=TEXT,
            bordercolor=FIELD_BORDER,
            lightcolor=SURFACE_RAISED,
            darkcolor=SURFACE_RAISED,
            arrowcolor=TEXT,
            borderwidth=1,
            padding=SPACE_8,
            font=self.body_font,
        )
        style.map(
            "TCombobox",
            bordercolor=[("focus", FOCUS), ("disabled", SURFACE_HOVER)],
            lightcolor=[("focus", FOCUS)],
            darkcolor=[("focus", FOCUS)],
            fieldbackground=[("disabled", SURFACE), ("readonly", SURFACE_RAISED)],
            foreground=[("disabled", TEXT_DISABLED)],
            arrowcolor=[("disabled", TEXT_DISABLED)],
            selectbackground=[("readonly", SURFACE_RAISED)],
            selectforeground=[("readonly", TEXT)],
        )
        self.root.option_add("*TCombobox*Listbox*Background", SURFACE_RAISED)
        self.root.option_add("*TCombobox*Listbox*Foreground", TEXT)
        self.root.option_add("*TCombobox*Listbox*selectBackground", FOCUS)
        self.root.option_add("*TCombobox*Listbox*selectForeground", ON_ACTION)
        self.root.option_add("*TCombobox*Listbox*Font", self.caption_font)

        style.configure(
            "TCheckbutton",
            background=SURFACE,
            foreground=TEXT,
            font=self.small_font,
            indicatorbackground=SURFACE_RAISED,
            indicatorforeground=ON_ACTION,
            indicatormargin=SPACE_4,
            indicatorsize=SPACE_16,
            padding=(0, SPACE_4),
        )
        style.map(
            "TCheckbutton",
            background=[("active", SURFACE)],
            foreground=[("disabled", TEXT_DISABLED)],
            indicatorbackground=[("selected", ACTION), ("active", SURFACE_HOVER), ("disabled", SURFACE)],
            indicatorforeground=[("selected", ON_ACTION), ("disabled", TEXT_DISABLED)],
        )

        common_button = {
            "font": self.body_font,
            "padding": (SPACE_16, SPACE_8),
            "borderwidth": 1,
            "relief": "flat",
            "anchor": "center",
        }
        style.configure(
            "Primary.TButton",
            **common_button,
            background=ACTION,
            foreground=ON_ACTION,
            bordercolor=ACTION,
            lightcolor=ACTION,
            darkcolor=ACTION,
            focuscolor=FOCUS,
        )
        style.map(
            "Primary.TButton",
            background=[("pressed", ACTION_PRESSED), ("active", ACTION_HOVER), ("disabled", SURFACE_HOVER)],
            foreground=[("disabled", TEXT_DISABLED)],
            bordercolor=[("focus", FOCUS), ("disabled", SURFACE_HOVER)],
            lightcolor=[("focus", FOCUS)],
            darkcolor=[("focus", FOCUS)],
        )
        style.configure(
            "Secondary.TButton",
            **common_button,
            background=SURFACE_RAISED,
            foreground=TEXT,
            bordercolor=SURFACE_HOVER,
            lightcolor=SURFACE_HOVER,
            darkcolor=SURFACE_HOVER,
            focuscolor=FOCUS,
        )
        style.map(
            "Secondary.TButton",
            background=[("pressed", SURFACE_HOVER), ("active", SURFACE_HOVER), ("disabled", SURFACE)],
            foreground=[("disabled", TEXT_DISABLED)],
            bordercolor=[("focus", FOCUS), ("disabled", SURFACE)],
            lightcolor=[("focus", FOCUS)],
            darkcolor=[("focus", FOCUS)],
        )
        style.configure(
            "Horizontal.TProgressbar",
            troughcolor=SURFACE_RAISED,
            background=ACTION,
            bordercolor=SURFACE_RAISED,
            lightcolor=ACTION,
            darkcolor=ACTION,
            thickness=PROGRESS_THICKNESS,
            borderwidth=0,
        )
        style.configure(
            "TScrollbar",
            background=SURFACE_RAISED,
            troughcolor=CANVAS,
            bordercolor=CANVAS,
            arrowcolor=TEXT_SECONDARY,
            darkcolor=CANVAS,
            lightcolor=CANVAS,
        )
        style.map(
            "TScrollbar",
            background=[("active", SURFACE_HOVER), ("pressed", SURFACE_HOVER)],
            arrowcolor=[("disabled", TEXT_DISABLED)],
        )

    def _build_ui(self) -> None:
        content = ttk.Frame(self.root, padding=(SPACE_32, SPACE_24))
        content.grid(row=0, column=0, sticky="nsew")
        self.root.rowconfigure(0, weight=1)
        self.root.columnconfigure(0, weight=1)
        content.columnconfigure(0, weight=1)
        content.rowconfigure(1, weight=1)

        header = ttk.Frame(content)
        header.grid(row=0, column=0, sticky="ew", pady=(0, SPACE_20))
        header.columnconfigure(0, weight=1)
        ttk.Label(header, text="tgsBoom", style="Title.TLabel").grid(row=0, column=0, sticky="w")
        ttk.Label(
            header,
            text="TGS → WebM, MOV, MXF и PNG",
            style="Secondary.TLabel",
        ).grid(row=1, column=0, sticky="w", pady=(SPACE_4, 0))

        workspace = ttk.Frame(content)
        workspace.grid(row=1, column=0, sticky="nsew")
        workspace.columnconfigure(0, weight=11, uniform="workspace")
        workspace.columnconfigure(1, weight=7, uniform="workspace")
        workspace.rowconfigure(0, weight=1)

        self._build_form(workspace)
        self._build_operation_panel(workspace)
        self._build_actions(content)

        self.dependency_label = ttk.Label(
            content,
            text=(
                "Видео: FFmpeg в PATH; PNG работает без FFmpeg.  "
                "Рендер: Chromium — tgsBoom-CLI.exe --install-browser "
                "или python -m playwright install chromium"
            ),
            style="Caption.TLabel",
            justify="left",
        )
        self.dependency_label.grid(row=3, column=0, sticky="ew", pady=(SPACE_12, 0))
        self.dependency_label.bind("<Configure>", self._wrap_to_width, add="+")

        self.output_var.trace_add("write", lambda *_args: self._update_open_state())
        self._tab_widgets = [
            self.token_entry,
            self.save_token_check,
            self.pack_entry,
            self.output_entry,
            self.browse_button,
            self.format_combo,
            self.overwrite_check,
            self.start_button,
            self.cancel_button,
            self.open_button,
            self.log,
        ]
        self._bind_focus_chain()

    def _build_form(self, parent: ttk.Frame) -> None:
        form = ttk.Frame(parent, style="Surface.TFrame", padding=SPACE_20)
        form.grid(row=0, column=0, sticky="nsew", padx=(0, SPACE_12))
        form.columnconfigure(0, minsize=LABEL_COLUMN)
        form.columnconfigure(1, weight=1)

        ttk.Label(form, text="Исходник и результат", style="Section.TLabel").grid(
            row=0, column=0, columnspan=2, sticky="w", pady=(0, SPACE_16)
        )
        self._form_label(form, 1, "Токен бота")
        self.token_entry = ttk.Entry(form, textvariable=self.token_var, show="•")
        self.token_entry.grid(row=1, column=1, sticky="ew")
        self.save_token_check = ttk.Checkbutton(
            form,
            text="Сохранить токен в Windows",
            variable=self.save_token_var,
        )
        self.save_token_check.grid(row=2, column=1, sticky="w", pady=(SPACE_4, SPACE_12))

        self._form_label(form, 3, "Ссылка / имя")
        self.pack_entry = ttk.Entry(form, textvariable=self.pack_var)
        self.pack_entry.grid(row=3, column=1, sticky="ew", pady=(0, SPACE_12))

        self._form_label(form, 4, "Папка")
        output_group = ttk.Frame(form, style="Surface.TFrame")
        output_group.grid(row=4, column=1, sticky="ew", pady=(0, SPACE_12))
        output_group.columnconfigure(0, weight=1)
        self.output_entry = ttk.Entry(output_group, textvariable=self.output_var)
        self.output_entry.grid(row=0, column=0, sticky="ew")
        self.browse_button = ttk.Button(
            output_group,
            text="Обзор…",
            style="Secondary.TButton",
            command=self.browse_output,
        )
        self.browse_button.grid(row=0, column=1, padx=(SPACE_8, 0))

        self._form_label(form, 5, "Формат")
        self.format_combo = ttk.Combobox(
            form,
            textvariable=self.format_var,
            values=tuple(self._format_ids),
            state="readonly",
        )
        self.format_combo.grid(row=5, column=1, sticky="ew", pady=(0, SPACE_12))
        self.overwrite_check = ttk.Checkbutton(
            form,
            text="Перезаписывать существующие файлы",
            variable=self.overwrite_var,
        )
        self.overwrite_check.grid(row=6, column=1, sticky="w")
        self._input_widgets = [
            self.token_entry,
            self.save_token_check,
            self.pack_entry,
            self.output_entry,
            self.browse_button,
            self.format_combo,
            self.overwrite_check,
        ]

    def _form_label(self, parent: ttk.Frame, row: int, text: str) -> ttk.Label:
        label = ttk.Label(
            parent,
            text=text,
            style="Form.TLabel",
            anchor="w",
            wraplength=LABEL_COLUMN,
        )
        label.grid(row=row, column=0, sticky="w", padx=(0, SPACE_12))
        return label

    def _build_operation_panel(self, parent: ttk.Frame) -> None:
        panel = ttk.Frame(parent)
        panel.grid(row=0, column=1, sticky="nsew", padx=(SPACE_12, 0))
        panel.columnconfigure(0, weight=1)
        panel.rowconfigure(2, weight=1)

        status_box = ttk.Frame(panel, style="Surface.TFrame", padding=SPACE_20)
        status_box.grid(row=0, column=0, sticky="ew", pady=(0, SPACE_20))
        status_box.columnconfigure(0, weight=1)
        ttk.Label(status_box, text="Текущая операция", style="Section.TLabel").grid(
            row=0, column=0, columnspan=2, sticky="w", pady=(0, SPACE_12)
        )
        self.status_label = ttk.Label(
            status_box,
            textvariable=self.status_var,
            style="SurfaceBody.TLabel",
            justify="left",
        )
        self.status_label.grid(row=1, column=0, columnspan=2, sticky="ew", pady=(0, SPACE_16))
        self.status_label.bind("<Configure>", self._wrap_to_width, add="+")
        self.progress = ttk.Progressbar(
            status_box,
            orient="horizontal",
            mode="determinate",
            variable=self.progress_var,
            maximum=1,
        )
        self.progress.grid(row=2, column=0, sticky="ew", padx=(0, SPACE_8))
        self.progress_bar = self.progress
        ttk.Label(
            status_box,
            textvariable=self.progress_text_var,
            style="SurfaceCaption.TLabel",
            anchor="e",
        ).grid(row=2, column=1, sticky="e")

        ttk.Label(panel, text="Журнал", style="Secondary.TLabel").grid(
            row=1, column=0, sticky="w", pady=(0, SPACE_8)
        )
        log_frame = ttk.Frame(panel)
        log_frame.grid(row=2, column=0, sticky="nsew")
        log_frame.columnconfigure(0, weight=1)
        log_frame.rowconfigure(0, weight=1)
        self.log = tk.Text(
            log_frame,
            width=24,
            height=6,
            wrap="word",
            state="disabled",
            takefocus=True,
            exportselection=False,
            background=CANVAS,
            foreground=TEXT,
            insertbackground=TEXT,
            selectbackground=FOCUS,
            selectforeground=ON_ACTION,
            highlightthickness=2,
            highlightbackground=FIELD_BORDER,
            highlightcolor=FOCUS,
            borderwidth=0,
            padx=SPACE_12,
            pady=SPACE_12,
            font=self.caption_font,
        )
        self.log.grid(row=0, column=0, sticky="nsew")
        self.log.tag_configure("time", foreground=TEXT_SECONDARY)
        self.log.tag_configure("error", foreground=DANGER)
        self.log.tag_configure("success", foreground=SUCCESS)
        scrollbar = ttk.Scrollbar(log_frame, orient="vertical", command=self.log.yview)
        scrollbar.grid(row=0, column=1, sticky="ns")
        self.log.configure(yscrollcommand=scrollbar.set)

    def _build_actions(self, parent: ttk.Frame) -> None:
        actions = ttk.Frame(parent)
        actions.grid(row=2, column=0, sticky="ew", pady=(SPACE_20, 0))
        actions.columnconfigure(2, weight=1)
        self.start_button = ttk.Button(
            actions,
            text="Начать конвертацию",
            style="Primary.TButton",
            command=self.start_conversion,
        )
        self.start_button.grid(row=0, column=0, sticky="w")
        self.cancel_button = ttk.Button(
            actions,
            text="Отменить",
            style="Secondary.TButton",
            command=self.cancel_conversion,
        )
        self.cancel_button.grid(row=0, column=1, sticky="w", padx=(SPACE_12, 0))
        self.open_button = ttk.Button(
            actions,
            text="Открыть папку",
            style="Secondary.TButton",
            command=self.open_output,
        )
        self.open_button.grid(row=0, column=3, sticky="e")
        self.open_output_button = self.open_button

    def _bind_shortcuts(self) -> None:
        self.root.bind("<F5>", lambda _event: self.start_conversion())
        self.root.bind("<Escape>", lambda _event: self.cancel_conversion() if self._running else None)
        self.root.bind("<Control-o>", lambda _event: self.open_output())
        for label, widget in (
            (self.token_entry, self.token_entry),
            (self.pack_entry, self.pack_entry),
        ):
            widget.bind("<Control-a>", self._select_all)

    def _bind_focus_chain(self) -> None:
        for widget in self._tab_widgets:
            widget.bind("<Tab>", lambda event, current=widget: self._move_focus(current, 1))
            widget.bind("<Shift-Tab>", lambda event, current=widget: self._move_focus(current, -1))

    def _move_focus(self, current: tk.Widget, step: int) -> str:
        available = [widget for widget in self._tab_widgets if self._can_focus(widget)]
        if not available:
            return "break"
        try:
            index = available.index(current)
        except ValueError:
            index = 0 if step > 0 else len(available) - 1
        else:
            index = (index + step) % len(available)
        available[index].focus_set()
        return "break"

    @staticmethod
    def _can_focus(widget: tk.Widget) -> bool:
        if isinstance(widget, tk.Text):
            return True
        try:
            return str(widget.cget("state")) != "disabled"
        except tk.TclError:
            return True

    @staticmethod
    def _select_all(event: tk.Event) -> str:
        event.widget.selection_range(0, "end")
        event.widget.icursor("end")
        return "break"

    def _set_initial_focus(self) -> None:
        if self._destroyed:
            return
        target = self.pack_entry if self.token_var.get().strip() else self.token_entry
        target.focus_set()
        if target is self.pack_entry:
            target.icursor("end")

    @staticmethod
    def _wrap_to_width(event: tk.Event) -> None:
        if event.width > 0:
            event.widget.configure(wraplength=event.width)

    def _set_status(self, message: object, tone: str = "normal") -> None:
        self.status_var.set(self._safe_text(message))
        styles = {
            "normal": "SurfaceBody.TLabel",
            "error": "StatusError.TLabel",
            "success": "StatusSuccess.TLabel",
            "muted": "StatusMuted.TLabel",
        }
        self.status_label.configure(style=styles.get(tone, "SurfaceBody.TLabel"))

    def _set_running(self, running: bool) -> None:
        self._running = running
        for widget in self._input_widgets:
            if running:
                widget.state(["disabled"])
            elif widget is self.format_combo:
                widget.state(["!disabled", "readonly"])
            else:
                widget.state(["!disabled"])
        if running or self._closing:
            self.start_button.state(["disabled"])
        else:
            self.start_button.state(["!disabled"])
        if running and not self._closing:
            self.cancel_button.state(["!disabled"])
        else:
            self.cancel_button.state(["disabled"])
        self._update_open_state()

    def start_conversion(self) -> None:
        if self._running or self._closing:
            return
        token = self.token_var.get().strip()
        sticker_set = self.pack_var.get().strip()
        output_dir = self.output_var.get().strip()
        if not token:
            self._validation_error("Укажите токен бота из BotFather.", self.token_entry)
            return
        if not sticker_set:
            self._validation_error("Укажите ссылку или имя стикерпака.", self.pack_entry)
            return
        if not output_dir:
            self._validation_error("Укажите папку вывода.", self.output_entry)
            return

        format_id = self._format_ids.get(self.format_var.get(), "auto")
        request = ConversionRequest(
            token=token,
            sticker_set=sticker_set,
            output_root=Path(output_dir).expanduser(),
            format_id=format_id,
            overwrite=bool(self.overwrite_var.get()),
            ffmpeg_path=self.config.ffmpeg_path,
        )
        self.cancel_event = threading.Event()
        self._active_token = token
        self._last_output_dir = None
        self._current_sticker_index = 0
        self._total_stickers = 0
        self._clear_log()
        self._set_progress(0, 1)
        self._set_status("Запуск конвертации…")
        self._append_log("Запуск конвертации.")
        settings_error = self._persist_settings()
        if settings_error:
            self._append_log(settings_error, "error")
        self._set_running(True)

        def work() -> None:
            try:
                result = self.pipeline_factory().run(
                    request,
                    progress=lambda event: self.event_queue.put(("progress", event)),
                    cancel=self.cancel_event,
                )
            except Exception as exc:
                self.event_queue.put(("fatal", exc))
            else:
                self.event_queue.put(("result", result))

        self._worker = threading.Thread(target=work, name="tgsboom-conversion", daemon=True)
        self._worker.start()

    def _validation_error(self, message: str, widget: ttk.Entry) -> None:
        self._set_status(message, "error")
        widget.focus_set()

    def cancel_conversion(self) -> None:
        if not self._running:
            return
        self.cancel_event.set()
        self.cancel_button.state(["disabled"])
        self._set_status("Отмена запрошена. Завершаю текущую операцию…", "muted")
        self._append_log("Запрошена отмена.")

    def browse_output(self) -> None:
        if self._running:
            return
        current = Path(self.output_var.get().strip() or str(default_output_dir())).expanduser()
        initial = current if current.is_dir() else Path(default_output_dir())
        selected = filedialog.askdirectory(
            parent=self.root,
            title="Папка вывода",
            initialdir=str(initial),
            mustexist=False,
        )
        if selected:
            self.output_var.set(selected)
            self.output_entry.focus_set()
            self.output_entry.icursor("end")

    def _output_candidate(self) -> Path:
        if self._last_output_dir is not None:
            return self._last_output_dir
        value = self.output_var.get().strip() or str(default_output_dir())
        try:
            return Path(value).expanduser()
        except (OSError, TypeError, ValueError):
            return Path(default_output_dir())

    def _update_open_state(self) -> None:
        if not hasattr(self, "open_button"):
            return
        try:
            available = self._output_candidate().is_dir()
        except (OSError, TypeError, ValueError):
            available = False
        if available:
            self.open_button.state(["!disabled"])
        else:
            self.open_button.state(["disabled"])

    def open_output(self) -> None:
        path = self._output_candidate()
        try:
            if not path.is_dir():
                self._set_status("Папка вывода ещё не создана.", "error")
                return
            os.startfile(str(path))  # type: ignore[attr-defined]
        except (OSError, TypeError, ValueError) as exc:
            message = self._safe_text(f"Не удалось открыть папку: {exc}")
            self._set_status(message, "error")
            self._append_log(message, "error")
            return
        self._append_log("Папка вывода открыта.")
        if not self._running:
            self._set_status("Папка вывода открыта.")

    def _drain_queue(self) -> None:
        if self._destroyed:
            return
        try:
            while True:
                kind, payload = self.event_queue.get_nowait()
                if kind == "progress":
                    self._handle_progress(payload)
                elif kind == "result":
                    self._finish_result(payload)
                elif kind == "fatal":
                    self._finish_fatal(payload)
        except queue.Empty:
            pass
        if not self._destroyed:
            self._poll_after = self.root.after(POLL_INTERVAL_MS, self._drain_queue)

    def _handle_progress(self, payload: object) -> None:
        if not isinstance(payload, ProgressEvent) or self._closing:
            return
        event = payload
        self._set_status(event.message)
        if event.total > 0:
            self._total_stickers = max(self._total_stickers, event.total) if event.stage != "frames" else self._total_stickers

        if event.stage in {"download", "convert", "item"} and event.total > 0:
            self._total_stickers = event.total
            if event.stage in {"download", "convert"}:
                self._current_sticker_index = event.current if event.stage == "convert" else self._current_sticker_index
                value = max(0, event.current - 1)
            else:
                value = event.current
            self._set_progress(value, event.total)
        elif event.stage == "frames" and event.total > 0 and self._total_stickers > 0:
            index = max(1, self._current_sticker_index)
            completed = max(0.0, min(1.0, event.current / event.total))
            self._set_progress(index - 1 + completed, self._total_stickers)
        elif event.stage == "done" and event.total > 0 and not self.cancel_event.is_set():
            self._set_progress(event.total, event.total)
        elif self.progress["maximum"] == 1 and self.progress_var.get() == 0:
            self._set_progress(0, 1)

        if event.stage != "frames":
            tone = "error" if event.message.startswith("Ошибка") else "normal"
            self._append_log(event.message, tone)

    def _set_progress(self, value: float, total: int) -> None:
        total = max(1, total)
        value = max(0.0, min(float(total), value))
        self.progress.configure(maximum=total)
        self.progress_var.set(value)
        percent = round(value * 100 / total)
        self.progress_text_var.set(f"{percent}%")

    def _finish_result(self, payload: object) -> None:
        if not isinstance(payload, BatchResult):
            self._finish_fatal(TypeError("Конвейер вернул неожиданный результат."))
            return
        result = payload
        self._running = False
        self._last_output_dir = result.output_dir
        if not result.cancelled and not self.cancel_event.is_set():
            self._set_progress(1, 1)

        issues: list[str] = []
        settings_error = self._persist_settings()
        if settings_error:
            issues.append(settings_error)
            self._append_log(settings_error, "error")
        credential_error = self._apply_credential_choice()
        if credential_error:
            issues.append(credential_error)
            self._append_log(credential_error, "error")
        self._active_token = ""

        if result.cancelled:
            self._set_status("Операция отменена.", "muted")
        else:
            summary = (
                f"Готово: {result.converted}; пропущено: {result.skipped}; "
                f"ошибок: {result.failed}."
            )
            self._set_status(summary, "error" if result.failed else "success")

        if self._closing:
            self.root.destroy()
            return
        self._set_running(False)
        if issues:
            messagebox.showwarning(
                "Завершено с предупреждением",
                "\n\n".join(self._safe_text(issue) for issue in issues),
                parent=self.root,
            )

    def _finish_fatal(self, payload: object) -> None:
        self._running = False
        self._active_token = ""
        if self._closing:
            self.root.destroy()
            return
        self._set_running(False)
        if isinstance(payload, TgsBoomError):
            detail = self._safe_text(payload)
        elif isinstance(payload, Exception):
            detail = self._safe_text(f"{type(payload).__name__}: {payload}")
        else:
            detail = self._safe_text(payload)
        if not detail or detail == "None":
            detail = "Неизвестная ошибка. Проверьте параметры и повторите попытку."
        self._set_status(detail, "error")
        self._append_log(detail, "error")
        messagebox.showerror("Конвертация не выполнена", detail, parent=self.root)

    def _apply_credential_choice(self) -> str | None:
        try:
            if self.save_token_var.get():
                self.credential_store.save(self._active_token)
                self._append_log("Токен сохранён в Диспетчере учётных данных Windows.", "success")
            else:
                self.credential_store.delete()
                self._append_log("Сохранённый токен удалён.")
        except Exception as exc:
            action = "сохранить" if self.save_token_var.get() else "удалить"
            return self._safe_text(f"Не удалось {action} токен: {exc}")
        return None

    def _persist_settings(self) -> str | None:
        config = AppConfig(
            output_dir=self.output_var.get().strip() or str(default_output_dir()),
            last_format=self._format_ids.get(self.format_var.get(), "auto"),
            overwrite=bool(self.overwrite_var.get()),
            save_token=bool(self.save_token_var.get()),
            ffmpeg_path=self.config.ffmpeg_path,
        )
        try:
            self.settings_store.save(config)
        except Exception as exc:
            return self._safe_text(f"Не удалось сохранить настройки: {exc}")
        self.config = config
        return None

    def _append_log(self, message: object, tone: str = "normal") -> None:
        if self._destroyed:
            return
        text = self._safe_text(message)
        at_end = self.log.yview()[1] >= 0.999
        self.log.configure(state="normal")
        timestamp = datetime.now().strftime("%H:%M:%S")
        self.log.insert("end", f"{timestamp}  ", ("time",))
        tags = (tone,) if tone in {"error", "success"} else ()
        self.log.insert("end", f"{text}\n", tags)
        line_count = int(self.log.index("end-1c").split(".", 1)[0])
        if line_count > MAX_LOG_LINES:
            self.log.delete("1.0", f"{line_count - MAX_LOG_LINES + 1}.0")
        self.log.configure(state="disabled")
        if at_end:
            self.log.see("end")

    def _clear_log(self) -> None:
        self.log.configure(state="normal")
        self.log.delete("1.0", "end")
        self.log.configure(state="disabled")

    def _safe_text(self, value: object) -> str:
        token = self._active_token
        try:
            current = self.token_var.get()
        except (AttributeError, tk.TclError):
            current = ""
        secrets = [token, current]
        secrets.extend(item.strip() for item in (token, current) if item.strip())
        secrets.extend(quote(item, safe="") for item in (token, current) if item)
        return TOKEN_PATTERN.sub("<скрыто>", redact_secret(value, *secrets))

    def on_close(self) -> None:
        if self._destroyed:
            return
        if self._running:
            if self._closing:
                return
            close = messagebox.askyesno(
                "Конвертация выполняется",
                "Запросить отмену и закрыть программу после остановки?",
                parent=self.root,
            )
            if not close:
                return
            self._closing = True
            self.cancel_event.set()
            self._set_running(True)
            self._set_status("Ожидаю остановку перед закрытием…", "muted")
            return
        error = self._persist_settings()
        if error:
            messagebox.showwarning("Настройки не сохранены", error, parent=self.root)
        self.root.destroy()

    def _on_root_destroy(self, event: tk.Event) -> None:
        if event.widget is not self.root or self._destroyed:
            return
        self._destroyed = True
        if self._running:
            self.cancel_event.set()
        if self._poll_after is not None:
            try:
                self.root.after_cancel(self._poll_after)
            except tk.TclError:
                pass
            self._poll_after = None
        if self._font_registered and self._gdi32 is not None:
            try:
                self._gdi32.RemoveFontResourceExW(str(resource_path("Geologica.ttf")), FR_PRIVATE, None)
            except (AttributeError, OSError, TypeError, ValueError):
                pass
            self._font_registered = False


def main() -> int:
    root = tk.Tk()
    TgsBoomApp(root)
    root.mainloop()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
