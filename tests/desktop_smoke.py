"""Exercise a built Windows distribution, using only its own encoder and WebView2."""

import argparse
import gzip
import json
import os
import subprocess
import tempfile
from fractions import Fraction
from pathlib import Path


SIZE = 64
COUNT = 3


def prop(value):
    return {"a": 0, "k": value}


def animation(fps=25, start=0):
    transform = {"o": prop(50), "r": prop(0), "a": prop([0, 0, 0]), "s": prop([100, 100, 100]),
                 "p": {"a": 1, "k": [{"t": start, "s": [16, 32, 0], "h": 1},
                                      {"t": start + 1, "s": [46, 32, 0], "h": 1}]}}
    shapes = [{"ty": "rc", "d": 1, "s": prop([16, 16]), "p": prop([0, 0]), "r": prop(0)},
              {"ty": "fl", "c": prop([1, 0, 0, 1]), "o": prop(100), "r": 1}]
    return {"v": "5.7.4", "w": SIZE, "h": SIZE, "fr": fps, "ip": start, "op": start + COUNT,
            "assets": [], "layers": [{"ind": 1, "ty": 4, "ddd": 0, "nm": "moving square", "sr": 1,
                                        "ks": transform, "shapes": shapes, "ip": start,
                                        "op": start + COUNT, "st": 0, "bm": 0}]}


def run(args, env=None):
    result = subprocess.run([str(x) for x in args], env=env, capture_output=True, timeout=100)
    if result.returncode:
        raise RuntimeError(f'{Path(args[0]).name} exited {result.returncode}: ' +
                           (result.stdout + result.stderr).decode('utf-8', 'replace'))
    return result.stdout


def verify_pixels(raw):
    stride = SIZE * SIZE * 4
    assert len(raw) == COUNT * stride, f"unexpected byte count: {len(raw)}"
    for frame, center in [(0, 16), (1, 46), (2, 46)]:
        def rgba(x, y):
            start = stride * frame + 4 * (y * SIZE + x)
            return tuple(raw[start:start + 4])
        red = rgba(center, 32)
        assert red[0] > 180 and red[1] < 55 and 108 <= red[3] <= 148, (frame, red)
        assert rgba(2, 2)[3] < 10 and rgba(62 - center, 32)[3] < 10, (frame, 'background/old position')


def verify_scaled(raw):
    size, count, stride = 128, 15, 128 * 128 * 4
    assert len(raw) == count * stride, f"unexpected quality byte count: {len(raw)}"
    for frame, center in [(0, 32), (count - 1, 92)]:
        def rgba(x, y):
            start = stride * frame + 4 * (y * size + x)
            return tuple(raw[start:start + 4])
        red = rgba(center, 64)
        assert red[0] > 180 and red[1] < 55 and 108 <= red[3] <= 148, (frame, red)
        assert rgba(4, 4)[3] < 10, (frame, 'background')


def check(dist, probe, root):
    cli, encoder = dist / 'tgsBoom-CLI.exe', dist / 'tools' / 'ffmpeg.exe'
    assert cli.is_file() and encoder.is_file(), 'expected installed layout with tools/ffmpeg.exe'
    os_root = Path(os.environ['SystemRoot'])
    env = {**os.environ, 'PATH': os.pathsep.join(map(str, [os_root / 'System32', os_root])),
           'APPDATA': str(root / 'roaming'), 'LOCALAPPDATA': str(root / 'local'),
           'WEBVIEW2_USER_DATA_FOLDER': str(root / 'webview')}
    env.pop('TELEGRAM_BOT_TOKEN', None)
    source = root / 'анимация.tgs'
    formats = {'png': ('', 'png', None), 'webm-vp9': ('webm', 'vp9', 'libvpx-vp9'),
               'webm-vp8': ('webm', 'vp8', 'libvpx'), 'prores-mov': ('mov', 'prores', None),
               'qtrle-mov': ('mov', 'qtrle', None), 'prores-mxf': ('mxf', 'prores', None),
               'auto': ('mov', 'prores', None)}
    for fmt, (ext, codec, decoder) in formats.items():
        fps = 29.97 if fmt == 'qtrle-mov' else 25
        source.write_bytes(gzip.compress(json.dumps(animation(fps, start=3)).encode()))
        dest = root / fmt
        result = run([cli, '--input-file', source, '--output', dest, '--format', fmt], env)
        if ext:
            (out,) = dest.rglob(f'*.{ext}')
            stream, = json.loads(run([probe, '-v', 'error', '-select_streams', 'v:0', '-show_streams', '-of', 'json', out]))['streams']
            assert (stream['width'], stream['height'], stream['codec_name']) == (SIZE, SIZE, codec), stream
            assert abs(float(Fraction(stream['r_frame_rate'])) - fps) < 0.001, stream['r_frame_rate']
            inp = [*(['-c:v', decoder] if decoder else []), '-i', out]
        else:
            frames = sorted(dest.rglob('*.png'))
            assert [p.name for p in frames] == [f'frame_{i:05d}.png' for i in range(COUNT)], result.decode('utf-8', 'replace')
            inp = ['-framerate', str(fps), '-i', frames[0].with_name('frame_%05d.png')]
        raw = run([encoder, '-v', 'error', *inp, '-map', '0:v:0', '-pix_fmt', 'rgba', '-f', 'rawvideo', '-'], env)
        verify_pixels(raw)
        print(f'PASS {fmt}: {SIZE}x{SIZE}, {COUNT} moving frames, {fps} fps, transparent + translucent pixels', flush=True)

    source.write_bytes(gzip.compress(json.dumps(animation(25, start=3)).encode()))
    quality = root / 'quality'
    result = run([cli, '--input-file', source, '--output', quality, '--format', 'webm-vp9', '--scale', '2', '--fps', '120'], env)
    (out,) = quality.rglob('*.webm')
    stream, = json.loads(run([probe, '-v', 'error', '-select_streams', 'v:0', '-show_streams', '-of', 'json', out]))['streams']
    assert (stream['width'], stream['height'], stream['codec_name']) == (128, 128, 'vp9'), stream
    assert abs(float(Fraction(stream['r_frame_rate'])) - 120) < 0.001, stream['r_frame_rate']
    raw = run([encoder, '-v', 'error', '-c:v', 'libvpx-vp9', '-i', out, '-map', '0:v:0', '-pix_fmt', 'rgba', '-f', 'rawvideo', '-'], env)
    verify_scaled(raw)
    print('PASS quality: 2x resolution, 120 fps, 15 resampled transparent frames', flush=True)


if __name__ == '__main__':
    args = argparse.ArgumentParser()
    args.add_argument('distribution', type=Path, help='Folder containing the two executables and tools/ffmpeg.exe')
    args.add_argument('ffprobe', type=Path, help='Developer copy of ffprobe (not required by users)')
    parsed = args.parse_args()
    with tempfile.TemporaryDirectory(prefix='tgsboom-smoke-', ignore_cleanup_errors=True) as work:
        check(parsed.distribution.resolve(), parsed.ffprobe.resolve(), Path(work))
