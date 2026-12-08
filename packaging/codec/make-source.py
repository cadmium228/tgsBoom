"""Build the release's corresponding-source ZIP from pinned official inputs (Python 3.11+)."""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tarfile
import zipfile
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
RECIPE = ('codec-release.json', 'sources.sha512', 'ffmpeg-build.sh', 'rebuild.sh', 'check-encoder.py', 'make-source.py', 'recipe-LICENSE.txt')
VPX = 'libvpx-1.16.0/'
MINGW = 'mingw-w64-v14.0.0/'
GCC = 'gcc-16.2.0/'


def digest(path, algorithm='sha256'):
    with path.open('rb') as f:
        return hashlib.file_digest(f, algorithm).hexdigest()


def verify(path, expected, algorithm='sha256'):
    actual = digest(path, algorithm)
    if actual != expected:
        raise ValueError(f'{path.name}: expected {expected}, got {actual}')


def notices(archive, names):
    pending, result = dict(names), {}
    with tarfile.open(archive, 'r:*') as tar:
        for m in tar:
            if m.name not in pending:
                continue
            if not m.isfile() or m.size > 4_000_000:
                raise ValueError(f'Unexpected notice member: {m.name}')
            with tar.extractfile(m) as f:
                result[pending.pop(m.name)] = f.read()
            if not pending:
                break
    if pending:
        raise ValueError(f'Missing notices in {archive}: {pending}')
    return result


def build(root, cache):
    lock = json.loads((SCRIPTS / 'codec-release.json').read_text(encoding='utf-8'))
    root.mkdir(parents=True, exist_ok=False)
    items, inputs = {}, {}
    curl = str(Path(os.environ['SystemRoot']) / 'System32' / 'curl.exe') if os.name == 'nt' else 'curl'
    for key, spec in lock['inputs'].items():
        name = spec['file']
        if cache is not None:
            path = cache / key / name
        else:
            path = root / 'downloads' / key / name
            path.parent.mkdir(parents=True, exist_ok=False)
            subprocess.run([curl, '-q', '--proto', '=https', '--proto-redir', '=https', '--fail', '--silent',
                            '--show-error', '--location', '--connect-timeout', '15', '--max-time', '180',
                            '--output', str(path), spec['url']], check=True, cwd=root)
        verify(path, spec['sha256'])
        inputs[key] = path
    for line in (SCRIPTS / 'sources.sha512').read_text(encoding='ascii').splitlines():
        sha, target = line.split()
        path = next(p for p in inputs.values() if p.name == Path(target).name)
        verify(path, sha, 'sha512')
        items[target] = path
    items['toolchain/' + inputs['w64devkit-tag'].name] = inputs['w64devkit-tag']
    with tarfile.open(inputs['w64devkit-source'], 'r:') as tar:
        for name, sha in lock['runtime_members'].items():
            member = tar.getmember('source/' + name)
            if not member.isfile():
                raise ValueError(f'Invalid toolchain source member: {member.name}')
            path = root / 'runtime' / name / name
            path.parent.mkdir(parents=True, exist_ok=False)
            with tar.extractfile(member) as src, path.open('xb') as dst:
                shutil.copyfileobj(src, dst, 1024 * 1024)
            verify(path, sha)
            items['toolchain/' + name] = inputs[name] = path

    licenses = notices(inputs['ffmpeg'], {'FFmpeg-n9.1/COPYING.LGPLv2.1': 'FFmpeg-LGPL-2.1.txt',
                                         'FFmpeg-n9.1/LICENSE.md': 'FFmpeg-license-notes.txt'})
    licenses['FFmpeg-IJG-credit.txt'] = (b'This software is based in part on the work of the Independent JPEG Group.\n'
                                        b'No local changes were made to the upstream FFmpeg source.\n')
    licenses.update(notices(inputs['libvpx'], {VPX + 'LICENSE': 'libvpx-LICENSE.txt', VPX + 'PATENTS': 'libvpx-PATENTS.txt',
        VPX + 'AUTHORS': 'libvpx-AUTHORS.txt', VPX + 'third_party/nalloc/LICENSE': 'libvpx-nalloc.txt',
        VPX + 'third_party/x86inc/LICENSE': 'libvpx-x86inc.txt'}))
    licenses.update(notices(inputs['zlib'], {'zlib-1.4/LICENSE': 'zlib-LICENSE.txt'}))
    licenses.update(notices(inputs['gcc-16.2.0.tar.xz'], {GCC + 'COPYING3': 'GCC-GPL-3.0.txt',
                                        GCC + 'COPYING.RUNTIME': 'GCC-Runtime-Library-Exception.txt'}))
    licenses.update(notices(inputs['mingw-w64-v14.0.0.tar.bz2'], {
        MINGW + 'COPYING.MinGW-w64-runtime/COPYING.MinGW-w64-runtime.txt': 'MinGW-w64-runtime.txt',
        MINGW + 'mingw-w64-libraries/winpthreads/COPYING': 'MinGW-winpthreads.txt'}))
    licenses['MinGW-w64-runtime.txt'] += b'\n===========\nwinpthreads\n===========\n\n' + licenses['MinGW-winpthreads.txt']
    out_licenses = root / 'licenses'
    out_licenses.mkdir()
    for name, data in licenses.items():
        (out_licenses / name).write_bytes(data)
        items['licenses/' + name] = data
    for name in RECIPE:
        items['build/' + name] = (SCRIPTS / name).read_bytes().replace(b'\r\n', b'\n')

    output = root / lock['source_zip']
    with zipfile.ZipFile(output, 'x') as out:
        for name, source in sorted(items.items()):
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = (0o100755 if name.endswith('.sh') else 0o100644) << 16
            with out.open(info, 'w') as entry:
                if isinstance(source, Path):
                    with source.open('rb') as f:
                        shutil.copyfileobj(f, entry, 1024 * 1024)
                else:
                    entry.write(source)
    with zipfile.ZipFile(output) as check:
        bad = check.testzip()
        if bad is not None:
            raise ValueError(f'ZIP CRC failed for {bad}')
    print(f'{digest(output)}  {output}  ({output.stat().st_size} bytes)', flush=True)


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('new_directory', type=Path)
    p.add_argument('--cache', type=Path, help='Offline inputs: DIRECTORY/INPUT_ID/FILENAME from codec-release.json')
    a = p.parse_args()
    build(a.new_directory.resolve(), a.cache.resolve() if a.cache else None)
