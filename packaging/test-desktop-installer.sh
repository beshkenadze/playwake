#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
desktop=packaging/Playwake-Installer.desktop
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

installer="$work/installer.sh"
sed -n 's/^#| //p' "$desktop" > "$installer"
test -s "$installer"
shellcheck -s bash "$installer" "${BASH_SOURCE[0]}"
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$desktop"
fi

# Put the real archive installer in a tiny release with stub binaries.
release="$work/release"
mkdir -p "$release/tags"
export PLAYWAKE_RELEASE_API="file://$release"
export XDG_RUNTIME_DIR="$work"
unset DISPLAY WAYLAND_DISPLAY PLAYWAKE_RELEASE
export LC_ALL=C

make_release() {
    local version=$1 bundle="playwake-$1-steamos-x86_64"
    local payload="$work/$bundle" archive="$bundle.tar.gz"
    mkdir -p "$payload"/{assets/branding,packaging,runtime}
    cp packaging/{install.sh,uninstall.sh,steam_shortcut.py,steam_input_neptune.vdf} "$payload/packaging/"
    touch "$payload/assets/branding/icon.png"
    printf '%s\n' "$version" > "$payload/VERSION"
    printf '#!/bin/sh\nexit 0\n' > "$payload/playwake"
    cp "$payload/playwake" "$payload/playwake-media"
    cp launch-steamos.sh "$payload/"
    tar -czf "$release/$archive" -C "$work" "$bundle"
    (cd "$release" && sha256sum "$archive" > "$archive.sha256")
    cat > "$release/tags/v$version" <<JSON
{"tag_name": "v$version", "assets": [
  {"name": "$archive", "browser_download_url": "file://$release/$archive"},
  {"name": "$archive.sha256", "browser_download_url": "file://$release/$archive.sha256"}
]}
JSON
    cp "$release/tags/v$version" "$release/latest"
}

dest="$work/installed app"
launch_dir="$work/launch dir"
mkdir "$launch_dir"
printf 'raise RuntimeError("local modules must not be imported")\n' > "$launch_dir/json.py"
run_installer() (
    cd -- "$launch_dir"
    bash "$installer" --dir "$dest" --no-shortcut
)

make_release 1.2.3
checksum="$release/playwake-1.2.3-steamos-x86_64.tar.gz.sha256"
checksum_line=$(cat "$checksum")
printf '%s' "$checksum_line" > "$checksum"
run_installer
test -x "$dest/launch-steamos.sh"
test -x "$dest/playwake"
make_release 1.2.4
run_installer
python3 -c 'import json, sys; assert json.load(open(sys.argv[1]))["version"] == "1.2.4"' "$dest/install.json"
PLAYWAKE_RELEASE=v1.2.3 run_installer
python3 -c 'import json, sys; assert json.load(open(sys.argv[1]))["version"] == "1.2.3"' "$dest/install.json"

# Keep a valid archive paired with the wrong digest so tar errors cannot pass this test.
(
    cd "$release"
    printf '%064d  %s\n' 0 playwake-1.2.4-steamos-x86_64.tar.gz > playwake-1.2.4-steamos-x86_64.tar.gz.sha256
)
dest="$work/must not be created"
if run_installer > "$work/mismatch.log" 2>&1; then
    echo 'error: installer accepted an incorrect SHA-256' >&2
    exit 1
fi
grep -F 'SHA-256 mismatch. Installation stopped.' "$work/mismatch.log"
test ! -e "$dest"

# Ask a desktop launcher to expand Exec and %k with a filename containing spaces.
# A terminal substitute lets the launch run in headless CI.
if command -v gio >/dev/null; then
    mkdir "$work/bin"
    cat > "$work/bin/gnome-terminal" <<'TERMINAL'
#!/usr/bin/env bash
case $1 in --|-e|-x) shift ;; esac
"$@" > "$XDG_RUNTIME_DIR/launcher.log" 2>&1
printf '%s\n' "$?" > "$XDG_RUNTIME_DIR/launcher.status.tmp"
mv "$XDG_RUNTIME_DIR/launcher.status.tmp" "$XDG_RUNTIME_DIR/launcher.status"
TERMINAL
    chmod +x "$work/bin/gnome-terminal"
    ln -s gnome-terminal "$work/bin/xdg-terminal-exec"
    cp "$desktop" "$work/Playwake Installer.desktop"
    PATH="$work/bin:$PATH" gio launch "$work/Playwake Installer.desktop"
    for _ in {1..150}; do
        [[ ! -f $work/launcher.status ]] || break
        sleep 0.1
    done
    if [[ ! -f $work/launcher.status ]]; then
        echo 'error: gio launch did not finish within 15 seconds' >&2
        exit 1
    fi
    test "$(cat "$work/launcher.status")" = 1
    grep -F 'SHA-256 mismatch. Installation stopped.' "$work/launcher.log"
else
    echo 'Skipping the desktop launch check because gio is unavailable.'
fi

echo 'Desktop installer tests passed.'
