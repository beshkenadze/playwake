#!/bin/bash
set -euo pipefail

DMG=${1:?usage: check-mac-dmg.sh PATH}
mount_dir=$(mktemp -d "${TMPDIR:-/tmp}/playwake-dmg.XXXXXX")
mounted=0
cleanup() {
    if [[ "$mounted" == 1 ]]; then
        hdiutil detach "$mount_dir" >/dev/null || true
    fi
    rmdir "$mount_dir" 2>/dev/null || true
}
trap cleanup EXIT

hdiutil attach -readonly -nobrowse -mountpoint "$mount_dir" "$DMG" >/dev/null
mounted=1
[[ -x "$mount_dir/Playwake.app/Contents/MacOS/Playwake" ]] || { echo 'Missing Playwake.app in DMG' >&2; exit 1; }
[[ -L "$mount_dir/Applications" && $(readlink "$mount_dir/Applications") == /Applications ]] || {
    echo 'Missing /Applications shortcut in DMG' >&2
    exit 1
}
printf 'DMG contains Playwake.app and the /Applications shortcut.\n'
