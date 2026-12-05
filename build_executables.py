from __future__ import annotations

import hashlib
from pathlib import Path

from PyInstaller.__main__ import run

ROOT = Path(__file__).resolve().parent


def main() -> None:
    for spec in ("cli.spec", "gui.spec"):
        run([
            str(ROOT / "packaging" / spec),
            "--noconfirm",
            "--clean",
            "--distpath", str(ROOT / "dist"),
            "--workpath", str(ROOT / "build" / "work" / spec.removesuffix(".spec")),
        ])
    checksums = []
    for executable in sorted((ROOT / "dist").glob("*.exe")):
        digest = hashlib.sha256(executable.read_bytes()).hexdigest()
        checksums.append(f"{digest}  {executable.name}")
    with (ROOT / "dist" / "SHA256SUMS.txt").open("w", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(checksums) + "\n")


if __name__ == "__main__":
    main()
