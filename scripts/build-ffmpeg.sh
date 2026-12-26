#!/usr/bin/env bash
# Builds the small ffmpeg that ships with smolsend. The normal builds are over 100 MB,
# this one only has what the app uses.
#
#   scripts/build-ffmpeg.sh x86_64-unknown-linux-gnu
#
# Windows is built from Linux with mingw. Needs a compiler, nasm, meson, ninja and pkg-config.
set -euo pipefail

target=$1
root=$(cd "$(dirname "$0")/.." && pwd)
out=$root/src-tauri/binaries
work=${WORK:-$root/src-tauri/target/ffmpeg}
prefix=$work/$target
jobs=$(getconf _NPROCESSORS_ONLN)

x264=b35605ace3ddf7c1a5d67a2eb553f034aef41d55

mkdir -p "$work/sources" "$prefix" "$out/licenses"
export PKG_CONFIG_LIBDIR=$prefix/lib/pkgconfig
export MACOSX_DEPLOYMENT_TARGET=11.0

exe=
host=()
x264_flags=()
meson_flags=()
ffmpeg_flags=()
case $target in
  *-windows-*)
    exe=.exe
    cross=x86_64-w64-mingw32
    host=(--host=$cross)
    x264_flags=(--cross-prefix=$cross-)
    ffmpeg_flags=(--enable-cross-compile --cross-prefix=$cross- --target-os=mingw32 --arch=x86_64 --extra-ldflags=-static)
    cat > "$work/mingw.txt" <<END
[binaries]
c = '$cross-gcc'
ar = '$cross-ar'
strip = '$cross-strip'
windres = '$cross-windres'
[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
END
    meson_flags=(--cross-file "$work/mingw.txt")
    ;;
esac

# get <url> <sha256>, leaves you in the unpacked folder
get() {
  local file=$work/sources/${1##*/}
  [ -f "$file" ] || curl -fL --retry 3 -o "$file" "$1"
  echo "$2  $file" | shasum -a 256 -c -
  cd "$prefix"
  tar xf "$file"
  file=${file##*/}
  cd "${file%.tar.*}"
}

get https://downloads.sourceforge.net/project/lame/lame/3.100/lame-3.100.tar.gz \
  ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e
./configure --prefix="$prefix" "${host[@]+"${host[@]}"}" --disable-shared --disable-frontend --disable-decoder
make -j"$jobs" install
cp COPYING "$out/licenses/lame.txt"

get https://storage.googleapis.com/downloads.webmproject.org/releases/webp/libwebp-1.6.0.tar.gz \
  e4ab7009bf0629fd11982d4c2aa83964cf244cffba7347ecd39019a9e38c4564
./configure --prefix="$prefix" "${host[@]+"${host[@]}"}" --disable-shared --disable-libwebpdemux \
  --disable-gl --disable-sdl --disable-png --disable-jpeg --disable-tiff --disable-gif --disable-wic
make -j"$jobs" install
cp COPYING "$out/licenses/libwebp.txt"

get https://downloads.videolan.org/pub/videolan/dav1d/1.6.0/dav1d-1.6.0.tar.xz \
  bf6e056c1260cd0de03bacc41a49c738809750c7c3544ec2629070dc512562b7
meson setup build --prefix="$prefix" --libdir=lib --buildtype=release --default-library=static \
  -Denable_tools=false -Denable_tests=false "${meson_flags[@]+"${meson_flags[@]}"}"
ninja -C build install
cp COPYING "$out/licenses/dav1d.txt"

# x264 has no releases, so it's a fixed commit instead.
cd "$work/sources"
if [ ! -f x264-$x264.tar.gz ]; then
  git clone --branch stable https://code.videolan.org/videolan/x264.git "$prefix/x264-git"
  git -C "$prefix/x264-git" archive --prefix=x264/ -o "$work/sources/x264-$x264.tar.gz" $x264
fi
cd "$prefix"
tar xf "$work/sources/x264-$x264.tar.gz"
cd x264
./configure --prefix="$prefix" "${host[@]+"${host[@]}"}" "${x264_flags[@]+"${x264_flags[@]}"}" \
  --enable-static --enable-pic --disable-cli --disable-opencl
make -j"$jobs" install
cp COPYING "$out/licenses/x264.txt"

# It can open anything, but only write what smolsend makes. png, flac and lavfi are for the tests.
get https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz \
  1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433
./configure --prefix="$prefix" "${ffmpeg_flags[@]+"${ffmpeg_flags[@]}"}" \
  --pkg-config=pkg-config --pkg-config-flags=--static \
  --extra-cflags="-I$prefix/include" --extra-ldflags="-L$prefix/lib" \
  --disable-autodetect --disable-network --disable-doc --disable-debug --disable-ffplay \
  --enable-gpl --enable-zlib --enable-libx264 --enable-libmp3lame --enable-libwebp --enable-libdav1d \
  --disable-encoders --enable-encoder=libx264,aac,libmp3lame,mjpeg,libwebp,png,flac,wrapped_avframe,pcm_s16le \
  --disable-muxers --enable-muxer=mp4,mp3,image2,webp,flac,null \
  --disable-devices --enable-indev=lavfi
make -j"$jobs"
cp COPYING.GPLv2 "$out/licenses/ffmpeg.txt"

for name in ffmpeg ffprobe; do
  cp $name$exe "$out/smolsend-$name-$target$exe"
done
ls -lh "$out"
