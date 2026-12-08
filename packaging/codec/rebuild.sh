#!/usr/bin/env bash
# Git Bash: bash rebuild.sh EXTRACTED_SOURCE W64DEVKIT_7Z_EXE NEW_BUILD_DIRECTORY
set -euo pipefail
if [[ $# != 3 ]]; then
    printf 'Usage: bash %s EXTRACTED_SOURCE W64DEVKIT_7Z_EXE NEW_BUILD_DIRECTORY\n' "$0" >&2
    exit 2
fi
pkg=$(/usr/bin/realpath "$1")
archive=$(/usr/bin/realpath "$2")
root=$(/usr/bin/realpath -m "$3")
[[ ! -e "$root" ]] || { printf 'Build directory already exists: %s\n' "$root" >&2; exit 1; }
[[ $root =~ ^[a-zA-Z0-9_./:-]+$ ]] || { printf 'Use a build path without spaces or Make metacharacters.\n' >&2; exit 1; }
seven=${SEVEN_ZIP:-'/c/Program Files/7-Zip/7z.exe'}
[[ -x "$seven" ]] || { printf 'Set SEVEN_ZIP to your local 7z.exe.\n' >&2; exit 1; }
while read -r hash name; do
    printf '%s  %s\n' "$hash" "$pkg/$name" | /usr/bin/sha512sum -c -
done < "$pkg/build/sources.sha512"
printf '%s  %s\n' '1d4842404cc394b15e49978707e8995c8ba29da366bcd2c34561381ddd556d5e' "$archive" | /usr/bin/sha256sum -c -
mkdir -p "$root"/{tmp,unpacked/{ffmpeg,libvpx,zlib,w64devkit},work/{vpx,ffmpeg,zlib,prefix/{lib,include}}}
cd "$root/work"
MSYS2_ARG_CONV_EXCL='*' "$seven" x -bso0 -bsp0 "-o$(cygpath -am "$root/unpacked/w64devkit")" "$(cygpath -am "$archive")"
for input in ffmpeg/ffmpeg-n9.1 libvpx/libvpx-v1.16.0 zlib/zlib-v1.4; do
    /usr/bin/tar --no-same-owner --no-same-permissions -xzf "$pkg/upstream/${input#*/}.tar.gz" -C "$root/unpacked/${input%/*}"
done
kit="$root/unpacked/w64devkit/w64devkit/bin"
export TEMP="$(cygpath -am "$root/tmp")" SOURCE_DATE_EPOCH=1700000000 JOBS="${JOBS:-6}"
export TMP="$TEMP" TMPDIR="$TEMP"
unset CC CXX AR AS LD CFLAGS CPPFLAGS CXXFLAGS LDFLAGS LIBRARY_PATH CPATH PKG_CONFIG_PATH PKG_CONFIG_LIBDIR MAKEFLAGS BASH_ENV ENV
export PATH="$kit:/usr/bin:/c/Windows/System32"
cd "$root/work/zlib"
z=../../unpacked/zlib/zlib-1.4
"$kit/make.exe" -j"$JOBS" -f "$z/win32/Makefile.gcc" "VPATH=$z" "CFLAGS=-Os -I$z" libz.a
/usr/bin/cp libz.a ../prefix/lib/
/usr/bin/cp "$z/zlib.h" "$z/zconf.h" ../prefix/include/
cd "$root/work/vpx"
# libvpx checks GNU diff --version; the portable BusyBox diff does not implement it.
PATH="/usr/bin:$kit:/c/Windows/System32" /usr/bin/sh ../../unpacked/libvpx/libvpx-1.16.0/configure \
    --target=generic-gnu --prefix=/usr/local --disable-examples --disable-tools --disable-docs \
    --disable-unit-tests --disable-webm-io --disable-libyuv --disable-vp9-highbitdepth --enable-vp8 --enable-vp9
"$kit/make.exe" -j"$JOBS" DIST_DIR=../prefix install
cd "$root/work/ffmpeg"
MSYS2_ARG_CONV_EXCL='*' "$kit/sh.exe" "$(/usr/bin/cygpath -am "$pkg/build/ffmpeg-build.sh")" ../../unpacked/ffmpeg/FFmpeg-n9.1
/usr/bin/sha256sum "$root/work/ffmpeg/ffmpeg.exe"
