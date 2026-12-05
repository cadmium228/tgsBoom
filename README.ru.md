<div align="center">
  <img src="docs/icon.png" width="112" alt="tgsBoom">
  <h1>tgsBoom</h1>
  <p>Конвертер анимированных стикеров Telegram в WebM, ProRes, Animation или PNG.</p>
  <p><a href="README.md">English</a> · <a href="README.ru.md"><strong>Русский</strong></a></p>
  <p><a href="https://github.com/cadmium228/tgsBoom/releases/latest">Последний релиз</a> · <a href="#командная-строка">Командная строка</a> · <a href="#форматы">Форматы</a></p>
  <p>
    <img src="https://img.shields.io/badge/Windows-10%2F11-5A67D8?style=flat-square" alt="Windows 10/11">
    <img src="https://img.shields.io/badge/Python-3.11%2B-4B8BBE?style=flat-square" alt="Python 3.11+">
    <img src="https://img.shields.io/badge/version-2.0.0-6B7280?style=flat-square" alt="Версия 2.0.0">
    <a href="LICENSE"><img src="https://img.shields.io/badge/MIT-License-3A7D44?style=flat-square" alt="Лицензия MIT"></a>
  </p>
</div>

![Интерфейс tgsBoom](docs/gui.png)

## Возможности

- Скачивает анимированные `.tgs` из стикерпака через Telegram Bot API.
- Сохраняет прозрачность при рендере и конвертации.
- Предлагает отдельные **GUI** и **CLI** для Windows с общей логикой.
- Показывает прогресс, поддерживает отмену и продолжает пакет после ошибки отдельного стикера.
- Не перезаписывает готовые файлы без явного разрешения.
- Работает с локальным `lottie-web`: CDN во время рендера не нужен.
- Хранит токен по выбору пользователя в Windows Credential Manager, а не в JSON.

## Быстрый запуск на Windows

### 1. Установите FFmpeg

```powershell
winget install --id Gyan.FFmpeg -e
```

Закройте и снова откройте терминал после установки. Проверка:

```powershell
ffmpeg -version
```

Для PNG-последовательности FFmpeg не требуется.

### 2. Установите Chromium для рендера

Скачайте из [последнего релиза](https://github.com/cadmium228/tgsBoom/releases/latest) файлы `tgsBoom-CLI.exe` и `tgsBoom-GUI.exe`, затем выполните один раз:

```powershell
.\tgsBoom-CLI.exe --install-browser
```

Chromium скачивается официальным установщиком Playwright в пользовательский кэш. В `.exe` он не встроен.

### 3. Запустите GUI

Откройте `tgsBoom-GUI.exe`, вставьте токен и ссылку на стикерпак, выберите папку и формат, затем нажмите **«Начать конвертацию»**.

Токен выдаёт [@BotFather](https://t.me/BotFather) командой `/newbot`. Боту не нужно вступать в чаты или получать сообщения: используется только публичная информация о стикерпаке и файлах.

## Командная строка

При первом интерактивном запуске токен запрашивается скрыто. Флаг `--save-token` сохраняет его в Windows Credential Manager после успешного обращения к Telegram.

```powershell
# Автовыбор формата и скрытый ввод токена
.\tgsBoom-CLI.exe "https://t.me/addstickers/ИмяПака" --save-token

# WebM VP9, отдельная папка результатов
.\tgsBoom-CLI.exe "ИмяПака" --format webm-vp9 --output "D:\Stickers"

# PNG-кадры без FFmpeg
.\tgsBoom-CLI.exe "ИмяПака" --format png

# Перезапись существующих TGS и результатов
.\tgsBoom-CLI.exe "ИмяПака" --format prores-mov --overwrite

# Явный путь к FFmpeg
.\tgsBoom-CLI.exe "ИмяПака" --ffmpeg "C:\ffmpeg\bin\ffmpeg.exe"

# Удалить токен из Windows Credential Manager
.\tgsBoom-CLI.exe --clear-saved-token
```

Полная справка:

```powershell
.\tgsBoom-CLI.exe --help
```

### Неинтерактивный запуск

Для автоматизации задайте токен в переменной среды `TELEGRAM_BOT_TOKEN`. Не передавайте его аргументом командной строки: аргументы могут попасть в историю и список процессов.

```powershell
tgsBoom-CLI.exe "ИмяПака" --format webm-vp9 --output "D:\Stickers"
```

### Коды выхода

| Код | Значение |
| --- | --- |
| `0` | Все элементы обработаны или пропущены; также пак без TGS |
| `1` | Часть элементов обработана, часть завершилась ошибкой |
| `2` | Ошибка аргументов, зависимости, Telegram или всех элементов |
| `130` | Операция отменена пользователем |

## Форматы

| Ключ | Результат | Прозрачность | Когда выбирать |
| --- | --- | --- | --- |
| `auto` | ProRes MOV, VP9, Animation или VP8 | Да | Нужен доступный в FFmpeg предпочтительный вариант |
| `webm-vp9` | `.webm`, VP9 | Да | Небольшие файлы и современные редакторы |
| `prores-mov` | `.mov`, ProRes 4444 | Да | Монтаж и дальнейшая обработка |
| `qtrle-mov` | `.mov`, QuickTime Animation | Да | Lossless и совместимость с QuickTime |
| `prores-mxf` | `.mxf`, ProRes 4444 | Зависит от проигрывателя | Вещательный рабочий процесс |
| `webm-vp8` | `.webm`, VP8 | Да | Совместимость со старыми инструментами |
| `png` | Папка с `frame_00000.png`, … | Да | Собственный монтажный или обработочный конвейер |

Альфаканал в контейнере не гарантирует, что конкретный проигрыватель отобразит его. Для проверки прозрачности используйте монтажную программу, а не только предпросмотр Windows.

## Где искать результат

По умолчанию используется `Документы\tgsBoom`. Внутри корневой папки создаётся структура:

```text
tgsBoom/
└── ИмяПака/
    ├── tgs/                 исходные стикеры
    └── video/               видео или папки PNG-кадров
```

Существующие результаты по умолчанию пропускаются. Опция `--overwrite` или флажок в GUI разрешает их замену. Существующие исходные `.tgs` используются повторно без лишнего скачивания.

## Токен и настройки

Порядок получения токена:

1. `TELEGRAM_BOT_TOKEN`;
2. Windows Credential Manager;
3. скрытый интерактивный ввод в CLI или маскированное поле GUI.

Настройки без секретов сохраняются в `%APPDATA%\tgsBoom\settings.json`. `config.example.json` показывает только формат полей; рабочий файл в каталоге программы не требуется.

Токен не записывается в журнал и не включается в сборку. Сообщения сетевых ошибок дополнительно очищаются от секрета. Если токен раньше хранился в открытом файле или был опубликован, перевыпустите его через BotFather.

## Устранение неполадок

### «FFmpeg не найден»

Установите FFmpeg через `winget`, перезапустите терминал или GUI. Альтернатива: `--ffmpeg "полный\путь\ffmpeg.exe"`.

### «Chromium не найден или не запускается»

Выполните `tgsBoom-CLI.exe --install-browser`. При работе из исходников используйте `python -m playwright install chromium`.

### «401 Unauthorized» от Telegram

Проверьте токен целиком, без пробелов и кавычек. При необходимости перевыпустите его через BotFather и обновите сохранённое значение.

### «В паке нет анимированных TGS-стикеров»

Обычные статические и видеостикеры не конвертируются. Нужен пак, созданный именно из анимированных `.tgs`.

### Некорректный цвет или прозрачность после монтажа

Проверьте интерпретацию альфаканала и цветовой диапазон в редакторе. Для максимальной совместимости попробуйте `qtrle-mov` или PNG.

## Запуск из исходников

Требуются Python 3.11+, FFmpeg и Chromium.

```powershell
py -3.11 -m venv .venv
.\.venv\Scripts\Activate.ps1
python -m pip install -r requirements.txt
python -m playwright install chromium

python main.py --help
python gui.py
```

## Тесты

```powershell
python -m pip install -r requirements-dev.txt
python -m pytest -q
```

Реальный локальный рендер и кодирование, без Telegram и сетевых запросов к Bot API:

```powershell
$env:TGSBOOM_INTEGRATION = "1"
python -m pytest -q -m integration
```

## Сборка `.exe`

```powershell
python -m pip install -r requirements-dev.txt
python build_executables.py
```

Результат:

```text
dist/
├── tgsBoom-CLI.exe
├── tgsBoom-GUI.exe
└── SHA256SUMS.txt
```

Сборка включает Python, Playwright driver, Lottie, шрифт и ресурсы. FFmpeg, Chromium, настройки и токены в `.exe` не включаются.

## Устройство проекта

```text
tgsboom/          общий движок, Telegram, рендер, FFmpeg, настройки
cli.py            консольная точка входа
gui.py            графическая точка входа
main.py           совместимый запуск CLI
packaging/        PyInstaller-спецификации
tests/            автономные и интеграционные тесты
docs/             изображения документации
```

## Лицензия

Проект распространяется по лицензии [MIT](LICENSE). Сторонние ресурсы и их лицензии перечислены в [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
