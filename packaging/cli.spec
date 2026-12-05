from pathlib import Path

from PyInstaller.utils.hooks import collect_all

ROOT = Path(SPECPATH).resolve().parent
playwright_datas, playwright_binaries, playwright_hidden = collect_all("playwright")
assets = [(str(ROOT / "tgsboom" / "assets"), "tgsboom/assets")]

analysis = Analysis(
    [str(ROOT / "cli.py")],
    pathex=[str(ROOT)],
    binaries=playwright_binaries,
    datas=playwright_datas + assets,
    hiddenimports=playwright_hidden + ["keyring.backends.Windows"],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[],
    noarchive=False,
)
pyz = PYZ(analysis.pure)

exe = EXE(
    pyz,
    analysis.scripts,
    analysis.binaries,
    analysis.datas,
    [],
    name="tgsBoom-CLI",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    console=True,
    disable_windowed_traceback=False,
    icon=str(ROOT / "tgsboom" / "assets" / "tgsboom.ico"),
)
