#!/bin/sh
# Builds libvpx for a phone: libvpx.sh <target of its configure> <directory>.
# CC, CXX and AR name the compiler for Android.
set -eu

version=1.15.2
sum=26fcd3db88045dee380e581862a6ef106f49b74b6396ee95c2993a260b4636aa
target=$1
to=$2

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
curl -fsSLo libvpx.tar.gz "https://github.com/webmproject/libvpx/archive/refs/tags/v$version.tar.gz"
if command -v sha256sum > /dev/null; then
    echo "$sum  libvpx.tar.gz" | sha256sum -c -
else
    echo "$sum  libvpx.tar.gz" | shasum -a 256 -c -
fi
tar xf libvpx.tar.gz
mkdir build
cd build
case $target in
    # The clang of Android does not know the assembler that libvpx is in.
    x86_64-android-gcc) export AS=nasm LD="$CC" ;;
    arm64-android-gcc) export AS="$CC" LD="$CC" ;;
esac
"../libvpx-$version/configure" --target="$target" --prefix="$to" --enable-pic --enable-realtime-only \
    --disable-examples --disable-tools --disable-docs --disable-unit-tests --disable-webm-io --disable-libyuv
make -j4
make install
