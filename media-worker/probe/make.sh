#!/usr/bin/env bash
# Makes the decoder probe's clips (src/probe.rs) in Docker: two 128×128 frames
# per codec, encoded like a game stream (no B-frames, one reference frame),
# each frame in its own file. usage: make.sh   (on a Docker host, not the Mac)
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
docker run --rm -v "$here":/probe archlinux:base@sha256:375a401bb3c6376b37f40b6dfa25067db37ec78d0b7af67ae6315f43a0184a9d bash -c '
set -euo pipefail
pacman -Sy --noconfirm --needed ffmpeg python >/dev/null
cd /tmp
src="-f lavfi -i testsrc2=size=128x128:rate=60 -frames:v 2 -pix_fmt yuv420p -threads 1"
ffmpeg -loglevel error $src -c:v libx264 -preset ultrafast -bf 0 -refs 1 -g 60 \
    -bsf:v filter_units=remove_types=6 -f h264 h264.es
ffmpeg -loglevel error $src -c:v libx265 -preset ultrafast -x265-params bframes=0:ref=1:keyint=60:log-level=error \
    -bsf:v "filter_units=remove_types=35|39|40" -f hevc hevc.es
python3 /probe/split.py h264 h264.es /probe/h264
python3 /probe/split.py hevc hevc.es /probe/hevc'
