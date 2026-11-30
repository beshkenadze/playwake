#!/usr/bin/env bash
# Runs in the build image: gst-plugins-bad's libgstcodecs with the patches here, and its test.
# usage: inside.sh <recipe dir> <output dir> [version sha256]   (default: SteamOS 3.9's 1.28.5)
set -euo pipefail
recipe=$1; out=$2
version=${3:-1.28.5}
sha256=${4:-d8af55faef2958c1a8663751475ee46f5164877cf4d8c5913ea906ef180aeb71}
work=$(mktemp -d)
cd "$work"
curl -fsSLO "https://gstreamer.freedesktop.org/src/gst-plugins-bad/gst-plugins-bad-$version.tar.xz"
echo "$sha256  gst-plugins-bad-$version.tar.xz" | sha256sum -c -
tar --no-same-owner -xf "gst-plugins-bad-$version.tar.xz"
cd "gst-plugins-bad-$version"
for p in "$recipe"/*.patch; do patch -p3 < "$p"; done
meson setup _build --buildtype=plain -Dc_args='-O2 -g0' -Dauto_features=disabled -Dtests=enabled \
    -Dexamples=disabled -Dintrospection=disabled -Dnls=disabled
meson compile -C _build gst-libs/gst/codecs/gstcodecs-1.0 libs_h264picture
meson test -C _build --no-rebuild --print-errorlogs libs_h264picture
lib=$(readlink -f _build/gst-libs/gst/codecs/libgstcodecs-1.0.so.0)
strip --strip-unneeded -o "$out/libgstcodecs-1.0.so.0" "$lib"
cp COPYING "$out/COPYING"
