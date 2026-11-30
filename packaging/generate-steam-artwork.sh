#!/usr/bin/env bash
# Rebuild the wide Steam capsule and transparent logo from the shipped brand art.
set -euo pipefail

branding=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../assets/branding" && pwd)
out=${1:-$branding}
mkdir -p -- "$out"

image=magick
if ! command -v magick >/dev/null; then
    image=convert # ImageMagick 6
fi

# Isolate the existing white wordmark. Convert its luminance to opacity;
# the original dark green background becomes transparent.
"$image" "$branding/steam-cover.png" -crop 530x86+35+145 +repage \
    -colorspace gray -level 42%,89% -background white -alpha shape \
    -fuzz 1% -trim +repage -bordercolor none -border 6 \
    -colorspace sRGB -strip "PNG32:$out/steam-logo.png"

"$image" "$branding/steam-hero.png" -resize '920x430^' -gravity east -extent 920x430 \
    \( "$out/steam-logo.png" -resize 420x \) -gravity west -geometry +65+0 \
    -compose over -composite -strip "PNG24:$out/steam-capsule.png"
