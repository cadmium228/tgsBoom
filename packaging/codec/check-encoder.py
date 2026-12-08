"""Verify the standalone encoder with actual application formats and frame timestamps."""
import argparse
import json
import os
import subprocess
from fractions import Fraction
from pathlib import Path


def require(test, msg):
    if not test:
        raise ValueError(msg)


def check(encoder, probe, output):
    encoder, probe, output = (Path(p).resolve() for p in (encoder, probe, output))
    output.mkdir(exist_ok=False)
    system = Path(os.environ['SystemRoot'])
    env = dict(os.environ, PATH=os.pathsep.join(map(str, (system / 'System32', system))))

    def run(exe, *args, data=None):
        res = subprocess.run([exe, '-v', 'error', *args], input=data, capture_output=True,
                             cwd=output, env=env, timeout=30)
        if res.returncode:
            raise RuntimeError(f'{exe.name} {args}: {res.stderr.decode(errors="replace")}')
        return res.stdout

    size, centers = 64, (16, 32, 48)
    stride = size * size * 4
    source = bytearray(stride * len(centers))
    for n, cx in enumerate(centers):
        for y in range(20, 44):
            for x in range(cx - 8, cx + 8):
                index = n * stride + (y * size + x) * 4
                source[index:index + 4] = bytes((255, 0, 0, 128))
        for y in range(4, 12):
            for x in range(4, 12):
                index = n * stride + (y * size + x) * 4
                source[index:index + 4] = bytes((0, 255, 0, 255))
    seq = 'frame_%05d.png'
    run(encoder, '-f', 'rawvideo', '-pixel_format', 'rgba', '-video_size', '64x64', '-framerate', '25',
        '-i', 'pipe:0', '-frames:v', '3', '-c:v', 'png', '-start_number', '0', seq, data=source)
    decoded = run(encoder, '-f', 'image2', '-framerate', '25', '-start_number', '0', '-i', seq,
                  '-pix_fmt', 'rgba', '-f', 'rawvideo', 'pipe:1')
    require(decoded == source, 'lossless PNG/RGBA round trip failed')
    print('PASS PNG sequence: 3 exact raw RGBA frames')
    prores = ('-profile:v', '4444', '-qscale:v', '9')
    for filename, codec, name, fmt, extra, fps, decoder in [
        ('vp8.webm', 'libvpx', 'vp8', 'yuva420p', ('-b:v', '2M', '-auto-alt-ref', '0'), '25', 'libvpx'),
        ('vp9.webm', 'libvpx-vp9', 'vp9', 'yuva420p', ('-b:v', '0', '-crf', '28', '-auto-alt-ref', '0'), '30000/1001', 'libvpx-vp9'),
        ('prores.mov', 'prores_ks', 'prores', 'yuva444p10le', prores, '25', None),
        ('qtrle.mov', 'qtrle', 'qtrle', 'argb', (), '29.97', None),
        ('prores.mxf', 'prores_ks', 'prores', 'yuva444p10le', prores, '25', None)]:
        run(encoder, '-nostdin', '-n', '-f', 'image2', '-framerate', fps, '-start_number', '0', '-i', seq,
            '-frames:v', '3', '-an', '-c:v', codec, '-vf', f'scale=iw:ih,format={fmt}',
            '-pix_fmt', '+' + fmt, *extra, filename)
        meta = json.loads(run(probe, '-select_streams', 'v:0', '-show_entries',
            'stream=codec_name,width,height,r_frame_rate,time_base:packet=pts', '-of', 'json', filename))
        stream, = meta['streams']
        rate = Fraction(fps)
        require((stream['codec_name'], stream['width'], stream['height'], Fraction(stream['r_frame_rate'])) ==
                (name, size, size, rate), (filename, stream))
        tick = Fraction(stream['time_base'])
        pts = [int(p['pts']) * tick for p in meta['packets']]
        require(len(pts) == 3 and all(abs(t - n / rate) <= tick for n, t in enumerate(pts)), (filename, pts))
        opts = ('-c:v', decoder) if decoder else ()
        raw = run(encoder, *opts, '-i', filename, '-map', '0:v:0', '-pix_fmt', 'rgba', '-f', 'rawvideo', 'pipe:1')
        require(len(raw) == len(source), (filename, len(raw)))
        if codec == 'qtrle':
            require(raw == source, 'qtrle was not lossless')
        for n, cx in enumerate(centers):
            def pixel(x, y):
                i = n * stride + 4 * (y * size + x)
                return raw[i:i + 4]
            r, g, b, a = pixel(cx, 32)
            require(r > 180 and g < 55 and b < 55 and 108 <= a <= 148, (filename, n, (r, g, b, a)))
            require(pixel(7, 7)[3] >= 245 and pixel(60, 60)[3] <= 10, (filename, n, 'opaque/transparent'))
            require(all(pixel(x, 32)[3] <= 10 for x in centers if x != cx), (filename, n, 'motion/alpha'))
        print(f'PASS {filename}: {name}, {rate} fps, 3 timestamped frames, motion and 3 alpha levels')


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('ffmpeg'); p.add_argument('ffprobe'); p.add_argument('new_output_dir')
    a = p.parse_args()
    check(a.ffmpeg, a.ffprobe, a.new_output_dir)
