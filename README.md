<div align="center">
  <img src="docs/icon.png" width="112" alt="tgsBoom">
  <h1>tgsBoom</h1>
  <p>Convert animated Telegram stickers to WebM, ProRes, Animation, or PNG.</p>
  <p><a href="README.md">English</a> · <a href="README.ru.md">Русский</a></p>
  <p><a href="https://github.com/cadmium228/tgsBoom/releases/latest">Latest release</a> · <a href="#command-line-interface">CLI</a> · <a href="#formats">Formats</a></p>
  <p>
    <img src="https://img.shields.io/badge/Windows-10%2F11-5A67D8?style=flat-square" alt="Windows 10/11">
    <img src="https://img.shields.io/badge/Python-3.11%2B-4B8BBE?style=flat-square" alt="Python 3.11+">
    <img src="https://img.shields.io/badge/version-2.0.0-6B7280?style=flat-square" alt="Version 2.0.0">
    <a href="LICENSE"><img src="https://img.shields.io/badge/MIT-License-3A7D44?style=flat-square" alt="MIT License"></a>
  </p>
</div>

![tgsBoom interface](docs/gui.png)

## Features

- Downloads animated `.tgs` files from a sticker pack through the Telegram Bot API.
- Preserves transparency during rendering and conversion.
- Provides separate **GUI** and **CLI** applications for Windows with shared logic.
- Shows progress, supports cancellation, and continues processing the pack after an individual sticker fails.
- Does not overwrite completed files without explicit permission.
- Uses a local copy of `lottie-web`: no CDN is required during rendering.
- Stores the token in Windows Credential Manager at the user's discretion instead of in JSON.

## Quick start on Windows

### 1. Install FFmpeg

```powershell
winget install --id Gyan.FFmpeg -e
```

Close and reopen the terminal after installation. To verify the installation:

```powershell
ffmpeg -version
```

FFmpeg is not required for PNG sequences.

### 2. Install Chromium for rendering

Download `tgsBoom-CLI.exe` and `tgsBoom-GUI.exe` from the [latest release](https://github.com/cadmium228/tgsBoom/releases/latest), then run the following command once:

```powershell
.\tgsBoom-CLI.exe --install-browser
```

The official Playwright installer downloads Chromium to the user cache. It is not bundled into the `.exe` files.

### 3. Launch the GUI

Open `tgsBoom-GUI.exe`, paste the token and sticker pack link, select a folder and format, then click **“Start conversion”**.

[@BotFather](https://t.me/BotFather) issues the token with the `/newbot` command. The bot does not need to join chats or receive messages: only public information about the sticker pack and its files is used.

## Command-line interface

On the first interactive run, the CLI prompts for the token without displaying it. The `--save-token` flag saves it to Windows Credential Manager after a successful Telegram request.

```powershell
# Automatic format selection and hidden token prompt
.\tgsBoom-CLI.exe "https://t.me/addstickers/ИмяПака" --save-token

# WebM VP9, separate output directory
.\tgsBoom-CLI.exe "ИмяПака" --format webm-vp9 --output "D:\Stickers"

# PNG frames without FFmpeg
.\tgsBoom-CLI.exe "ИмяПака" --format png

# Overwrite existing TGS files and results
.\tgsBoom-CLI.exe "ИмяПака" --format prores-mov --overwrite

# Explicit FFmpeg path
.\tgsBoom-CLI.exe "ИмяПака" --ffmpeg "C:\ffmpeg\bin\ffmpeg.exe"

# Remove the token from Windows Credential Manager
.\tgsBoom-CLI.exe --clear-saved-token
```

Full help:

```powershell
.\tgsBoom-CLI.exe --help
```

### Non-interactive use

For automation, set the token in the `TELEGRAM_BOT_TOKEN` environment variable. Do not pass it as a command-line argument: arguments may end up in the history and process list.

```powershell
tgsBoom-CLI.exe "ИмяПака" --format webm-vp9 --output "D:\Stickers"
```

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | All items processed or skipped; also a pack without TGS files |
| `1` | Some items processed, some failed |
| `2` | Argument, dependency, or Telegram error, or all items failed |
| `130` | Operation canceled by the user |

## Formats

| Key | Output | Transparency | When to use |
| --- | --- | --- | --- |
| `auto` | ProRes MOV, VP9, Animation, or VP8 | Yes | Preferred option available in FFmpeg |
| `webm-vp9` | `.webm`, VP9 | Yes | Small files and modern editors |
| `prores-mov` | `.mov`, ProRes 4444 | Yes | Editing and further processing |
| `qtrle-mov` | `.mov`, QuickTime Animation | Yes | Lossless output and QuickTime compatibility |
| `prores-mxf` | `.mxf`, ProRes 4444 | Depends on the player | Broadcast workflows |
| `webm-vp8` | `.webm`, VP8 | Yes | Compatibility with older tools |
| `png` | Folder containing `frame_00000.png`, … | Yes | Custom editing or processing pipeline |

An alpha channel in the container does not guarantee that a particular player will display it. To verify transparency, use editing software rather than relying solely on Windows preview.

## Where to find the output

By default, `Документы\tgsBoom` is used. The following structure is created inside the root folder:

```text
tgsBoom/
└── ИмяПака/
    ├── tgs/                 source stickers
    └── video/               videos or PNG frame folders
```

Existing results are skipped by default. The `--overwrite` option or the GUI checkbox allows them to be replaced. Existing source `.tgs` files are reused without downloading them again.

## Token and settings

Token lookup order:

1. `TELEGRAM_BOT_TOKEN`;
2. Windows Credential Manager;
3. hidden interactive prompt in the CLI or masked field in the GUI.

Settings without secrets are stored in `%APPDATA%\tgsBoom\settings.json`. `config.example.json` shows only the field format; no working file is required in the application directory.

The token is not written to logs or included in builds. Network error messages are also sanitized to remove the secret. If the token was previously stored in an unprotected file or published, reissue it through BotFather.

## Troubleshooting

### “FFmpeg not found”

Install FFmpeg through `winget`, then restart the terminal or GUI. Alternative: `--ffmpeg "полный\путь\ffmpeg.exe"`.

### “Chromium not found or fails to start”

Run `tgsBoom-CLI.exe --install-browser`. When running from source, use `python -m playwright install chromium`.

### “401 Unauthorized” from Telegram

Check the entire token, with no spaces or quotes. If necessary, reissue it through BotFather and update the saved value.

### “The pack contains no animated TGS stickers”

Regular static and video stickers are not converted. You need a pack created specifically from animated `.tgs` files.

### Incorrect colors or transparency after editing

Check the alpha channel interpretation and color range in the editor. For maximum compatibility, try `qtrle-mov` or PNG.

## Running from source

Python 3.11+, FFmpeg, and Chromium are required.

```powershell
py -3.11 -m venv .venv
.\.venv\Scripts\Activate.ps1
python -m pip install -r requirements.txt
python -m playwright install chromium

python main.py --help
python gui.py
```

## Tests

```powershell
python -m pip install -r requirements-dev.txt
python -m pytest -q
```

Real local rendering and encoding, without Telegram or network requests to the Bot API:

```powershell
$env:TGSBOOM_INTEGRATION = "1"
python -m pytest -q -m integration
```

## Building the `.exe` files

```powershell
python -m pip install -r requirements-dev.txt
python build_executables.py
```

Output:

```text
dist/
├── tgsBoom-CLI.exe
├── tgsBoom-GUI.exe
└── SHA256SUMS.txt
```

The build includes Python, the Playwright driver, Lottie, the font, and resources. FFmpeg, Chromium, settings, and tokens are not included in the `.exe` files.

## Project structure

```text
tgsboom/          shared engine, Telegram, rendering, FFmpeg, settings
cli.py            console entry point
gui.py            graphical entry point
main.py           CLI compatibility entry point
packaging/        PyInstaller specifications
tests/            standalone and integration tests
docs/             documentation images
```

## License

The project is licensed under [MIT](LICENSE). Third-party resources and their licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
