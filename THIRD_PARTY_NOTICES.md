# Third-party notices

The [MIT license](LICENSE) covers tgsBoom's own code. It does not relicense FFmpeg, fonts, WebView2 or other dependencies. The Windows installer places these notices in `licenses`, beside `tgsBoom.exe`.

## FFmpeg in the Windows installer

tgsBoom runs `tools/ffmpeg.exe` as a separate process. This project built the Windows x86-64 executable from FFmpeg 9.1, libvpx 1.16.0 and zlib 1.4 using w64devkit 2.12.0. It is a static codec build with FFmpeg networking, GPL features, version-3-only features and nonfree components disabled. `ffmpeg -L` reports **GNU LGPL version 2.1 or later**. The executable includes `prores_ks`, `qtrle`, `libvpx` (VP8) and `libvpx-vp9`.

| Input | SHA-256 |
| --- | --- |
| `packaging/codec/windows-x64.zip` (encoder and licenses) | `fb25c71a94199e492814035e9743d19daefe386a542f70863221460b2c44f222` |
| `tools/ffmpeg.exe` (4,344,320 bytes) | `83a2f2cfd23ad00bf5e9c1220535d215f5082df8d31fe66fba0ad6605ddd2bbe` |
| `tgsBoom-ffmpeg-9.1-win64-lgpl-source.zip` | `f1545a0c789eba8836e241fb8c41b12740c468cbf67c27c3f9a5544b06e60a44` |

`licenses/codec-release.json` identifies every upstream source archive, its hash, the toolchain and the build flags. `licenses/windows-inputs.json` records the SHA-256 of the corresponding-source ZIP. The same manifests are in the source checkout under [packaging/codec](packaging/codec/codec-release.json) and [packaging](packaging/windows-inputs.json).

- FFmpeg: `FFmpeg-LGPL-2.1.txt`, `FFmpeg-license-notes.txt` and the Independent JPEG Group credit in `FFmpeg-IJG-credit.txt`.
- libvpx: `libvpx-LICENSE.txt` (BSD-3-Clause), `libvpx-AUTHORS.txt`, `libvpx-PATENTS.txt` and the upstream `nalloc` and `x86inc` notices.
- zlib: `zlib-LICENSE.txt`. The MinGW-w64 target runtime and winpthreads carry the terms in `MinGW-w64-runtime.txt` and `MinGW-winpthreads.txt`. GCC target libraries carry the licenses and exceptions applicable to each file; see `GCC-GPL-3.0.txt` and `GCC-Runtime-Library-Exception.txt`. These runtime notices do not change FFmpeg's reported license to GPL.

### Before redistributing a binary

Keep **`tgsBoom-ffmpeg-9.1-win64-lgpl-source.zip`** next to the installer and offer recipients equivalent access to both at no additional charge. The release script produces or verifies this archive in `dist`, separately from the installer. It contains the exact FFmpeg, libvpx and zlib sources, GCC and MinGW-w64 runtime sources, toolchain recipes and the scripts for rebuilding the shipped encoder. The checked-in binary ZIP, a link to an FFmpeg release, and the Rust dependency source ZIP are not substitutes.

Keep the license and copyright notices with the executable. For an online distribution, identify the matching source ZIP on the same download page, include its SHA-256, and keep the source accessible for as long as the binary is offered. If you change FFmpeg or the build inputs, provide the corresponding sources, modifications and scripts for **your** executable, and update the hashes. Do not restrict modification, relinking, debugging or replacement of the LGPL component. It can be rebuilt and used with `--ffmpeg` without relinking tgsBoom. See [LGPL 2.1](https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html) and the supplied license texts.

To reconstruct the source ZIP from a checkout, run `python -I packaging/codec/make-source.py C:/temp/tgsboom-codec-source` with a destination that does not yet exist. The generator fetches the pinned inputs; it does not compile or run code from them. The `binary_recipe` in `codec-release.json` explains how to rebuild the standalone executable with the pinned compiler after reviewing the sources and scripts. The matching source is also attached to the [v3.0.0 release](https://github.com/cadmium228/tgsBoom/releases/tag/v3.0.0).

## Renderer and typeface

- [lottie-web 5.12.2](https://github.com/airbnb/lottie-web/tree/v5.12.2) is MIT-licensed. The renderer uses a local copy, not a CDN request. The [upstream minified file](https://cdnjs.cloudflare.com/ajax/libs/lottie-web/5.12.2/lottie.min.js) has SHA-256 `a0757321f974527bda3cc2593bf56cc7ffe4578421249ced6ae49ffb1c529f90`; Git line-ending conversion can change the checkout byte hash. See `licenses/lottie-LICENSE.txt`.
- [Geologica](https://github.com/googlefonts/geologica), from the [Google Fonts distribution](https://github.com/google/fonts/tree/main/ofl/geologica), uses the SIL Open Font License 1.1. `Geologica.ttf` has SHA-256 `9124d9e88ac6c11d761f35241713a51d68e2c4ebedce0edaca834717a00959ec`. See `licenses/Geologica-OFL.txt`.

## Desktop and installer components

- [Tauri](https://github.com/tauri-apps/tauri) and [nsis-tauri-utils](https://github.com/tauri-apps/nsis-tauri-utils) offer MIT or Apache-2.0 terms. The supplied MIT notices are `Tauri-MIT.txt` and `nsis-tauri-utils-MIT.txt`. The npm CLI is a developer tool, not part of the installed application.
- [NSIS](https://nsis.sourceforge.io/License) generates the per-user installer. See `NSIS-COPYING.txt` for the distribution's license texts, including its compression components.
- The installer embeds Microsoft's signed **Evergreen WebView2 bootstrapper**, not a copy of the runtime. If the runtime is absent, the bootstrapper downloads it from Microsoft. See [Microsoft's WebView2 distribution instructions](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution) and [the WebView2 download and license page](https://developer.microsoft.com/en-us/microsoft-edge/webview2/). Microsoft's terms apply, not the tgsBoom MIT license.
- Open `licenses/Rust-NOTICES.zip` for the Windows x64 Cargo inventory. Its `INDEX.txt` lists crate versions, upstream license expressions, source URLs and SHA-256 values. The ZIP includes the license and notice files found in the locked crates.io packages selected as normal or build dependencies. Some crates declare terms in their manifests without a standalone license file.
- `packaging/rust-notices.py` can also produce `dist/tgsBoom-3.0.0-rust-dependency-sources.zip`, a separate local archive of the original `.crate` files verified against `src-tauri/Cargo.lock`. These inventories are evidence for a release review, not a complete legal audit; check native components, redistributable runtime files, and obligations not captured by crate metadata.

## Legacy v2 Python build

The Python implementation in `legacy/python/` is an archive of v2; the Rust/Tauri build does not use or package it. The separate v2 download uses Requests (Apache-2.0), Playwright for Python (Apache-2.0), keyring (MIT), and the PyInstaller bootloader (GPL with a bootloader exception). Its executables do not bundle FFmpeg or Chromium. Those statements describe v2, not the v3 Windows installer.
