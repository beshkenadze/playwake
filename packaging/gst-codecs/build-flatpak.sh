#!/usr/bin/env bash
# Builds the patched libgstcodecs for the Flatpak inside org.freedesktop.Sdk//26.08,
# from the gst-plugins-bad release of that runtime. Needs flatpak with the SDK
# installed, as the Flatpak CI job has it. usage: build-flatpak.sh <output dir>
# result: <output dir>/libgstcodecs-1.0.so.0, which packaging/flatpak/build-bundle.sh
# takes from next to the playwake binary.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
sdk=org.freedesktop.Sdk//26.08
version=1.28.6
sha256=6636f2c2289ceda52c4aba971338c81e2b5780d3381bd3673c1c116ec87587c3
mkdir -p "$1"
out=$(cd -- "$1" && pwd)
IFS=. read -r _ minor micro <<<"$version"
expected=libgstcodecs-1.0.so.0.$((minor * 100 + micro)).0
found=$(flatpak run --command=sh "$sdk" -c 'basename "$(readlink -f /usr/lib/x86_64-linux-gnu/libgstcodecs-1.0.so.0)"')
[[ $found == "$expected" ]] || { echo "the SDK has $found, not $expected: update version and sha256" >&2; exit 1; }
flatpak run --share=network --filesystem="$here":ro --filesystem="$out" --command=bash "$sdk" \
    "$here/inside.sh" "$here" "$out" "$version" "$sha256"
