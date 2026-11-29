#!/usr/bin/env bash
# Builds the patched libgstcodecs for the SteamOS bundle in Docker (on pc.lan, never on the Mac).
# usage: build.sh <output dir>   result: <output dir>/libgstcodecs-1.0.so.0
# The build is reproducible: the result must match libgstcodecs-1.0.so.0.sha256 here.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
mkdir -p "$1"
out=$(cd -- "$1" && pwd)
docker build --progress=plain -t playwake-gst-codecs "$here"
docker run --rm -v "$here":/recipe:ro -v "$out":/out playwake-gst-codecs \
    bash /recipe/inside.sh /recipe /out
(cd "$out" && sha256sum -c "$here/libgstcodecs-1.0.so.0.sha256")
