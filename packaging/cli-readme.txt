tgsBoom CLI for Windows 10/11 x64

Windows: extract the entire ZIP. Keep tools\ffmpeg.exe and licenses\ next to
 tgsBoom-CLI.exe. There is no tgsBoom installation step. From PowerShell in
 the extracted folder, run:

  .\tgsBoom-CLI.exe --help
  .\tgsBoom-CLI.exe --input-file .\sample.tgs --format webm-vp9 --output .\output
  .\tgsBoom-CLI.exe MyStickerPack --format prores-mov --output .\output

A local file does not need a bot token. For Telegram packs, the CLI prompts for
 a token without echoing it, or reads TELEGRAM_BOT_TOKEN from the environment.

If WebView2 is missing, run MicrosoftEdgeWebview2Setup.exe from this folder
 once. That official bootstrapper needs an Internet connection. No separate
 Chromium download, Python, or FFmpeg on PATH is needed.

Русский: распакуйте весь ZIP. Оставьте tools\ffmpeg.exe и licenses\ рядом с
 tgsBoom-CLI.exe. Запускайте команды из PowerShell в распакованной папке.
 Для локального файла токен не нужен. Если Windows не находит WebView2,
 один раз запустите MicrosoftEdgeWebview2Setup.exe (нужен интернет).

Release, documentation, checksums, and corresponding FFmpeg source:
https://github.com/cadmium228/tgsBoom/releases/tag/v3.0.0

License notices are in licenses\THIRD_PARTY_NOTICES.md.
