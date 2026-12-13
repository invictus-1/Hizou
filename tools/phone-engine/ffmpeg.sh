#!/bin/bash -e
# Builds FFmpeg for the phone's player (Linux or WSL), as mpv-android does, and with what Hizou needs to make
# videos again (src-tauri/src/make.rs): the phone's own encoders and AAC. hdr.patch lets those encoders take
# 10-bit pictures, so HDR stays HDR.
#
#   tools/phone-engine/ffmpeg.sh <mpv-android's buildscripts folder> <where the .so files go>
#
# mpv-android has to be built first (./buildall.sh --arch arm64 mpv): its NDK, its FFmpeg source (n9.1) and the
# libraries FFmpeg needs are used, and nothing in that folder changes. Copy the .so files over the ones in
# vendor/android/arm64-v8a.
from=$(realpath "$1"); to=$(realpath -m "$2"); here=$(dirname "$(realpath "$0")")
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
git clone -q --shared "$from/deps/ffmpeg" "$work/ffmpeg"
cd "$work/ffmpeg"
git apply "$here/hdr.patch"
prefix=$from/prefix/arm64
export PATH="$(ls -d "$from"/sdk/android-ndk-*/toolchains/llvm/prebuilt/linux-x86_64/bin | tail -n 1):$PATH"
export PKG_CONFIG_SYSROOT_DIR="$prefix" PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig"
export LDFLAGS="-Wl,-O1,--icf=safe -Wl,-z,max-page-size=16384"
mkdir out && cd out
../configure --target-os=android --enable-cross-compile --cross-prefix=aarch64-linux-android- \
	--cc=aarch64-linux-android23-clang --pkg-config=pkg-config --nm=llvm-nm --arch=aarch64 --cpu=armv8-a \
	--extra-cflags="-I$prefix/include" --extra-ldflags="-L$prefix/lib" \
	--enable-{jni,mediacodec,mbedtls,libdav1d,libxml2} --disable-vulkan \
	--disable-static --enable-shared --enable-{gpl,version3} \
	--disable-{stripping,doc,programs} --disable-{muxers,encoders,devices} \
	--enable-encoder=mjpeg,png,h264_mediacodec,hevc_mediacodec,aac --enable-muxer=mov,matroska,mpegts
# FFmpeg remembers how it was built. No folders of this computer in that.
sed -i "/FFMPEG_CONFIGURATION/s#$HOME#~#g" config.h
make -j"$(nproc)"
make DESTDIR="$work/made" install
mkdir -p "$to"
for l in "$work"/made/usr/local/lib/*.so; do llvm-strip --strip-unneeded -o "$to/$(basename "$l")" "$l"; done
