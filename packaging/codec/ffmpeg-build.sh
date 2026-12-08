#!/bin/sh
# Run with the pinned w64devkit shell, from a fresh FFmpeg build directory.
set -eu
src=${1:?path to the FFmpeg source tree}
export PKG_CONFIG_LIBDIR="$(cd ../prefix/lib && pwd)/pkgconfig"
sh "$src/configure" --arch=x86_64 --target-os=mingw32 --cc=gcc --disable-autodetect \
    --disable-everything --disable-programs --enable-ffmpeg --disable-doc --disable-debug \
    --disable-network --disable-avdevice --disable-x86asm --disable-shared --enable-static \
    --enable-small --disable-gpl --disable-version3 --disable-nonfree --enable-zlib --enable-libvpx \
    --enable-protocol=file,pipe --enable-filter=scale,format \
    --enable-demuxer=image2,image2pipe,rawvideo,matroska,mov,mxf \
    --enable-muxer=image2,image2pipe,rawvideo,webm,mov,mxf --enable-parser=png \
    --enable-decoder=png,rawvideo,libvpx_vp8,libvpx_vp9,prores,qtrle \
    --enable-encoder=png,rawvideo,libvpx_vp8,libvpx_vp9,prores_ks,qtrle \
    --pkg-config-flags=--static --extra-cflags=-I../prefix/include \
    '--extra-ldflags=-L../prefix/lib -static -Wl,--no-insert-timestamp' --extra-version=tgsBoom-9.1
make -j"${JOBS:-6}" ffmpeg.exe
