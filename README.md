# tgsBoom for Windows

[Русский](README.ru.md)

tgsBoom converts animated Telegram stickers (`.tgs`) to transparent video or PNG frames. Version 3 is built on Rust and Tauri for Windows 10/11 x64.

- [Download the GUI installer](https://github.com/cadmium228/tgsBoom/releases/download/v3.1.0/tgsBoom-3.1.0-windows-x64-setup.exe)
- [Download the portable CLI ZIP](https://github.com/cadmium228/tgsBoom/releases/download/v3.1.0/tgsBoom-3.1.0-windows-x64-cli.zip)
- [Release notes, checksums, and corresponding source](https://github.com/cadmium228/tgsBoom/releases/tag/v3.1.0)

![tgsBoom desktop window with sample conversion settings](docs/gui-tauri.png)

## Convert a sticker pack in the desktop app

1. Open the downloaded `tgsBoom-3.1.0-windows-x64-setup.exe`. It installs for the current Windows user. Launch **tgsBoom** from Start, or open `tgsBoom.exe` in the installation folder.
2. Paste a bot token from [BotFather](https://t.me/BotFather) into **Токен бота** and a pack name or `https://t.me/addstickers/...` link into **Стикерпак**. Check **Сохранить токен в Windows** only if you want to remember the token.
3. Choose the output folder and format, then click **Начать конвертацию** or press **F5**. **Открыть папку** opens the result. Finished files are skipped unless you enable overwrite.

The installer includes FFmpeg and the local Lottie renderer. You do not need a separate browser, a Python runtime, or `ffmpeg` on `PATH`. The app uses Microsoft Edge WebView2: setup embeds the **bootstrapper, not the runtime**. If WebView2 is missing, setup needs an Internet connection to download it. Telegram packs also need a connection to the Bot API. The CLI can convert a local file without contacting Telegram.

By default, output goes under `Documents\tgsBoom` (or `tgsBoom` in your home folder if `Documents` is absent). For a pack, `<pack>\tgs` holds the source stickers and `<pack>\video` holds videos or frame folders. Non-secret settings live in `%APPDATA%\tgsBoom\settings.json`. Saved tokens use Windows Credential Manager. For automation, pass the token through `TELEGRAM_BOT_TOKEN`, not a command-line argument.

## Choose an output format

| Format | Output | Use it for |
| --- | --- | --- |
| `auto` | First available: ProRes MOV, VP9, Animation, VP8 | Default when you have no delivery constraint |
| `prores-mov` | MOV, ProRes 4444 | Editing with an alpha channel |
| `webm-vp9`, `webm-vp8` | WebM, VP9 or VP8 | Compressed video with transparency |
| `qtrle-mov` | MOV, QuickTime Animation | Lossless animation |
| `prores-mxf` | MXF, ProRes 4444 | Editors that support this profile and frame rate; use MOV if MXF rejects it |
| `png` | Directory starting at `frame_00000.png` | Individual transparent frames; does not use FFmpeg |

Only animated TGS stickers are converted. Static and video stickers are skipped. To check transparency, place the export over a colored background in your editor; a black preview alone does not mean there is no alpha channel.

## Quality and frame rate

The **Качество** row sets the render size and output frame rate. Resolution presets are source, 2×, 4× and maximum (up to 4096 px on the long side). FPS presets are source, 60 and 120. Raising FPS samples the Lottie animation between its source frames: playback becomes smoother, but detail that was never authored does not appear. Higher settings take more time and disk space.

The CLI accepts `--scale 1|2|4|max` and `--fps source|60|120`.

## Use the optional command line

Extract the portable CLI ZIP in full, or use the `tgsBoom-CLI.exe` that setup puts next to `tgsBoom.exe`. Neither option adds the executable to `PATH`. Run these PowerShell examples from the resulting folder. If WebView2 is missing and you use the ZIP, run the included `MicrosoftEdgeWebview2Setup.exe` once. Replace `sample.tgs` with a file you already have:

```powershell
.\tgsBoom-CLI.exe --help
.\tgsBoom-CLI.exe --input-file .\sample.tgs --format png --output "$env:TEMP\tgsBoom-smoke"
.\tgsBoom-CLI.exe MyStickerPack --format webm-vp9 --output D:\Stickers
```

`--input-file` needs no token; it writes directly under `--output`. For a pack, the CLI can prompt for a token without echoing it. `--save-token` remembers it, `--clear-saved-token` removes it, `--overwrite` replaces results, and `--ffmpeg` selects an explicit encoder binary. Exit codes: `0` completed or skipped, `1` partial failure, `2` error or all items failed, `130` canceled.

## Build the Windows installer

Use a native x64 Windows developer machine with:

- Visual Studio Build Tools with **Desktop development with C++**, the x64 MSVC toolset and a Windows SDK. See [Tauri's Windows prerequisites](https://v2.tauri.app/start/prerequisites/#windows).
- An x64 MSVC Rust toolchain. The reference build uses `1.99.1-x86_64-pc-windows-msvc`. With rustup, `rustup toolchain install 1.99.1-x86_64-pc-windows-msvc` installs that toolchain; set `$env:RUSTUP_TOOLCHAIN = '1.99.1-x86_64-pc-windows-msvc'` to select it for this shell.
- Node.js and npm (reference: Node `22.23.2`, npm `10.9.8`), Windows PowerShell 5.1 or later, Windows `curl.exe`, and [7-Zip](https://www.7-zip.org/) to inspect the installer.
- Python 3.11+ to assemble the **separate source archive** on a fresh checkout. Python is not part of the app or its installer. WebView2 is needed to run the app and rendering tests, not to compile the binaries.

From the checkout root, run:

```powershell
.\packaging\build-windows.ps1
```

The script restores the local npm Tauri CLI **2.12.4** if absent, verifies the pinned packaging inputs, then runs a release `tauri build` with the Cargo lockfile. It installs no application and publishes nothing. It uses `src-tauri\target` for the native build; leave `CARGO_BUILD_TARGET` unset. It extracts the resulting NSIS package with 7-Zip and compares the GUI, CLI, FFmpeg, licenses and embedded bootstrapper against their build inputs.

| Local output in `dist\` | Contents |
| --- | --- |
| `tgsBoom-3.1.0-windows-x64-setup.exe` | Per-user installer |
| `tgsBoom-3.1.0-windows-x64-cli.zip` | Portable CLI with FFmpeg, license notices, and the WebView2 bootstrapper |
| `*.sha256` | Checksums; compare with `Get-FileHash` |
| `tgsBoom-3.1.0-windows-x64-build.json` | Tool versions, input and installed-file hashes |
| `tgsBoom-ffmpeg-9.1-win64-lgpl-source.zip` and `.zip.sha256` | Exact encoder sources, runtime sources, notices and rebuild scripts; not embedded in the installer |

The build script verifies the FFmpeg source ZIP, assembling it from pinned inputs if it is missing. For redistribution, provide this archive alongside the installer as described in the [third-party notices](THIRD_PARTY_NOTICES.md#before-redistributing-a-binary). It is not needed to install or use the app.

The installer includes `licenses\Rust-NOTICES.zip` with the Windows x64 Cargo inventory and available license texts. To regenerate it and a separate archive of locked `.crate` sources after a build, use Python 3.11+ with the populated Cargo cache:

```powershell
python -I .\packaging\rust-notices.py --sources .\dist\tgsBoom-3.1.0-rust-dependency-sources.zip
```

This reproduces the selected inputs and installer layout, not necessarily a byte-identical setup file across Windows SDKs, toolchains and timestamps. The Rust source archive and the FFmpeg corresponding-source archive serve different components; keep both for a release review.

### Stage or build separately

For development, stage resources without compiling, then start the GUI from source:

```powershell
.\packaging\prepare-windows.ps1
npm ci --ignore-scripts --include=dev --include=optional
.\node_modules\.bin\tauri.cmd dev
```

Preparation uses the compact [Windows codec ZIP](packaging/codec/windows-x64.zip) from the checkout. It verifies the archive, checks `ffmpeg.exe` against its [build provenance](packaging/codec/codec-release.json), stages the licenses and probes for ProRes, VP8, VP9 and qtrle. It does not download FFmpeg, consult `PATH`, or run a compiler. Generated resources go in `src-tauri\vendor` and stay out of Git.

For a manual release build, use the local CLI and the project-local tools overlay. The last step verifies and collects that build without compiling again:

```powershell
.\packaging\prepare-windows.ps1 -BundleTools
.\node_modules\.bin\tauri.cmd build --bundles nsis --config packaging/windows-bundle.json -- --locked
.\packaging\build-windows.ps1 -CollectOnly
```

`-BundleTools` verifies NSIS, its Tauri plugin and the Microsoft bootstrapper. Their downloads are cached by SHA-256 in `.staging\windows-inputs`; the tools go in `src-tauri\target\.tauri`, not `Program Files`. For `build-windows.ps1 -Offline`, populate the packaging, npm and Cargo caches and keep the matching FFmpeg source ZIP in `dist`. A missing or mismatched input stops the build. Maintainers can also run the manual [Windows GUI workflow](.github/workflows/windows-gui.yml); it produces build artifacts, not a GitHub release.

For Rust tests, run `cargo test --manifest-path src-tauri/Cargo.toml --locked` after staging. The [desktop smoke test](tests/desktop_smoke.py) takes a built app directory and a developer copy of `ffprobe`; it generates a local animation and checks motion, frame rate and alpha across all output formats. Users do not need Python or `ffprobe`.

## Licensing

See the [project license](LICENSE) and [third-party notices](THIRD_PARTY_NOTICES.md).
