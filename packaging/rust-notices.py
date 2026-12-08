"""Generate notices from the registry archives actually selected for Windows x64."""

import argparse
import hashlib
import io
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import tomllib
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED, ZIP_STORED


ROOT = Path(__file__).resolve().parents[1]
REGISTRY = Path(os.getenv('CARGO_HOME', Path.home() / '.cargo')) / 'registry' / 'cache'


def put(archive, name, data, level=ZIP_DEFLATED):
    member = ZipInfo(name, (1980, 1, 1, 0, 0, 0))
    member.compress_type = level
    member.external_attr = 0o100644 << 16
    archive.writestr(member, data)


def is_notice(path):
    name = path.name.lower()
    return (name.startswith(('license', 'licence', 'copying', 'notice', 'copyright', 'patents')) or
            any(p.lower() in ('license', 'licenses', 'licences', 'copyright') for p in path.parts[:-1]))


def collect(output, sources):
    manifest = ROOT / 'src-tauri' / 'Cargo.toml'
    lock = tomllib.loads(manifest.with_name('Cargo.lock').read_text(encoding='utf-8'))
    pinned = {(p['name'], p['version']): p['checksum'] for p in lock['package'] if 'checksum' in p}
    tree = subprocess.check_output(['cargo', 'tree', '--offline', '--locked', '--manifest-path', str(manifest),
                                    '--target', 'x86_64-pc-windows-msvc', '-e', 'normal,build',
                                    '--prefix', 'none', '--format', '{p}'], text=True, encoding='utf-8')
    selected = set(re.findall(r'^([\w-]+) v([^\s]+)', tree, re.M)) & pinned.keys()
    if not selected:
        raise SystemExit('No Windows registry packages found')
    catalog = ['Windows x64 dependency sources and notices (normal and build dependencies).',
               'Archives are the unmodified crates.io packages identified by Cargo.lock.', '']
    missing = []
    output.parent.mkdir(parents=True, exist_ok=True)
    bundle = ZipFile(sources, 'w') if sources else None
    try:
        with ZipFile(output, 'w') as notices:
            for name, version in sorted(selected):
                ident = f'{name}-{version}'
                (path, *_) = REGISTRY.glob(f'*/{ident}.crate')
                raw = path.read_bytes()
                digest = hashlib.sha256(raw).hexdigest()
                if digest != pinned[name, version]:
                    raise ValueError(f'{ident}: Cargo.lock checksum mismatch')
                if bundle:
                    put(bundle, f'crates/{ident}.crate', raw, ZIP_STORED)
                with tarfile.open(fileobj=io.BytesIO(raw), mode='r:gz') as tar:
                    metadata = tomllib.loads(tar.extractfile(f'{ident}/Cargo.toml').read().decode())['package']
                    expr = metadata.get('license') or metadata.get('license-file', '')
                    catalog.extend([f'{name} {version}: {expr}', f'  https://static.crates.io/crates/{name}/{ident}.crate', f'  SHA-256 {digest}'])
                    found = False
                    for member in tar.getmembers():
                        relative = PurePosixPath(member.name)
                        if not member.isfile() or relative.is_absolute() or '..' in relative.parts or relative.parts[0] != ident:
                            continue
                        if is_notice(relative) or '/'.join(relative.parts[1:]) == metadata.get('license-file'):
                            put(notices, str(relative), tar.extractfile(member).read())
                            found = True
                    if not found:
                        missing.append(ident)
            text = ('\n'.join(catalog) + '\n').encode()
            put(notices, 'INDEX.txt', text)
            if bundle:
                put(bundle, 'INDEX.txt', text)
                put(bundle, 'Cargo.lock', manifest.with_name('Cargo.lock').read_bytes())
    finally:
        if bundle:
            bundle.close()
    print(f'{len(selected)} registry packages; license/notice files packaged in {output.name}.')
    if missing:
        print('No standalone license file in the upstream package (source and terms indexed): ' + ', '.join(missing))


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--output', type=Path, default=ROOT / 'packaging/licenses/Rust-NOTICES.zip')
    parser.add_argument('--sources', type=Path, help='Also write the exact locked registry source archives for release')
    opts = parser.parse_args()
    collect(opts.output, opts.sources)
