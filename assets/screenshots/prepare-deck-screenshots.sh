#!/usr/bin/env bash
set -euo pipefail

# Pass the private capture directory with library.png, steam.png, video.png,
# and stream.png from gamescopectl. Requires ImageMagick, OxiPNG and the
# Deck's Noto Sans font (set PLAYWAKE_SCREENSHOT_FONT to its path if needed).
if [[ $# != 1 ]]; then
    printf 'Usage: %s <private-capture-directory>\n' "$0" >&2
    exit 2
fi

captures=${1%/}
destination=$(cd -- "$(dirname -- "$0")" && pwd)
font=${PLAYWAKE_SCREENSHOT_FONT:-Noto-Sans-Medium}

for capture in library steam video stream; do
    if [[ $(magick identify -format '%wx%h' "$captures/$capture.png") != 1280x800 ]]; then
        printf 'Expected a 1280×800 capture: %s.png\n' "$capture" >&2
        exit 1
    fi
done

# Replace the private PC name and move the original game count beside it.
# The source count and header bounds are specific to this capture.
pc_name='Gaming PC'
name_width=$(magick -font "$font" -pointsize 34 "label:$pc_name" -format '%w' info:)
magick "$captures/library.png" \
    \( +clone -crop 30x32+327+121 +repage -write mpr:count +delete \) \
    -fill '#161818' -draw 'rectangle 33,115 358,160' \
    -font "$font" -pointsize 34 -fill '#f5f5f5' -annotate +38+150 "$pc_name" \
    mpr:count -geometry "+$((38 + name_width + 12))+121" -composite \
    -strip "$destination/deck-pc-library.png"

# Keep only the Playwake tile and its caption. The crop excludes private UI.
magick "$captures/steam.png" -crop 693x368+12+128 +repage \
    -strip "$destination/deck-steam-home.png"

magick "$captures/video.png" -strip "$destination/deck-video-settings.png"
magick "$captures/stream.png" -strip "$destination/deck-xbox-cloud-stream.png"

oxipng -o 4 \
    "$destination/deck-pc-library.png" \
    "$destination/deck-steam-home.png" \
    "$destination/deck-video-settings.png" \
    "$destination/deck-xbox-cloud-stream.png"
