#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
desktop=packaging/Playwake-Installer.desktop
work=$(mktemp -d)
scenario='prepare the installer fixture'
scenario_log=
cleanup() {
    local status=$1 line=$2 command=$3 log
    if [[ $status != 0 ]]; then
        printf 'error: %s failed (exit %s, line %s): %s\n' "$scenario" "$status" "$line" "$command" >&2
        for log in "$scenario_log" "$work/gio.log" "$work/launcher.log" "$work/launcher.status"; do
            if [[ -f $log ]]; then
                printf '\n--- %s ---\n' "${log##*/}" >&2
                cat -- "$log" >&2 || true
            fi
        done
    fi
    rm -rf -- "$work"
}
trap 'cleanup "$?" "$LINENO" "$BASH_COMMAND"' EXIT

begin() {
    scenario=$1
    scenario_log=${2:-}
}

fail() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

installer="$work/installer.sh"
sed -n 's/^#| //p' "$desktop" > "$installer"
test -s "$installer" || fail "No Bash script was extracted from $desktop"
shellcheck -s bash "$installer" "${BASH_SOURCE[0]}"
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$desktop"
fi

# Put the real archive installer in a tiny release with stub binaries.
release="$work/release"
mkdir -p "$release/tags"
export PLAYWAKE_RELEASE_API="file://$release"
export XDG_RUNTIME_DIR="$work"
export HOME="$work/home"
export XDG_DATA_HOME="$HOME/.local/share"
export ALLY_LSFG_LAYER_DIR="$XDG_DATA_HOME/vulkan/implicit_layer.d"
mkdir -p "$HOME/.local/share/Steam/userdata/123/config"
unset DISPLAY WAYLAND_DISPLAY PLAYWAKE_RELEASE
export LC_ALL=C LANG=C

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
    bash "$installer" --yes --no-gui --dir "$dest" --no-shortcut "$@"
)

begin "install release 1.2.3 with a checksum that has no trailing newline"
make_release 1.2.3
checksum="$release/playwake-1.2.3-steamos-x86_64.tar.gz.sha256"
checksum_line=$(cat "$checksum")
printf '%s' "$checksum_line" > "$checksum"
run_installer
test -x "$dest/launch-steamos.sh"
test -x "$dest/playwake"
begin "update to release 1.2.4"
make_release 1.2.4
run_installer
python3 -c 'import json, sys; assert json.load(open(sys.argv[1]))["version"] == "1.2.4"' "$dest/install.json"
begin "install the explicit v1.2.3 tag"
PLAYWAKE_RELEASE=v1.2.3 run_installer
python3 -c 'import json, sys; assert json.load(open(sys.argv[1]))["version"] == "1.2.3"' "$dest/install.json"
begin 'cancel the Russian update prompt' "$work/cancelled.log"
printf 'n\n' | LANG=ru_RU.UTF-8 bash "$installer" --no-gui --dir "$dest" > "$work/cancelled.log"
grep -F 'Установленная версия: 1.2.3.' "$work/cancelled.log"
grep -F 'Обновить до 1.2.4' "$work/cancelled.log"
python3 -c 'import json, sys; assert json.load(open(sys.argv[1]))["version"] == "1.2.3"' "$dest/install.json"

begin 'prefer Russian Steam language from the fallback registry' "$work/steam-ru.log"
mkdir -p "$HOME/.steam"
printf '"language"\t"russian"' > "$HOME/.local/share/Steam/registry.vdf"
printf 'n\n' | LANG=en_US.UTF-8 bash "$installer" --no-gui --dir "$dest" > "$work/steam-ru.log"
grep -F 'Добро пожаловать!' "$work/steam-ru.log"
begin 'prefer English Steam language from the primary registry' "$work/steam-en.log"
printf '"Language" "english"\n' > "$HOME/.steam/registry.vdf"
printf 'n\n' | LANG=ru_RU.UTF-8 bash "$installer" --no-gui --dir "$dest" > "$work/steam-en.log"
grep -F 'Welcome! Playwake release:' "$work/steam-en.log"
begin "fall back to LANGUAGE without a Steam registry" "$work/language-ru.log"
mv "$HOME/.steam/registry.vdf" "$work/primary-registry.vdf"
mv "$HOME/.local/share/Steam/registry.vdf" "$work/fallback-registry.vdf"
printf 'n\n' | LANG='' LANGUAGE=ru:en bash "$installer" --no-gui --dir "$dest" > "$work/language-ru.log"
grep -F 'Добро пожаловать!' "$work/language-ru.log"

# Build a matching LSFG asset and pin its digest in the extracted test copy.
begin "prepare a pinned LSFG fixture"
layer="$work/fake-layer"
manifest=VkLayer_LSFGVK_frame_generation.json
layer_archive="$release/lsfg-vk-2.x.tar.xz"
mkdir -p "$layer/lib" "$layer/share/vulkan/implicit_layer.d"
printf 'fake Vulkan library\n' > "$layer/lib/liblsfg-vk-layer.so"
printf '{"layer":{"name":"VK_LAYER_LSFGVK_frame_generation","library_path":"../../../lib/liblsfg-vk-layer.so"}}\n' \
    > "$layer/share/vulkan/implicit_layer.d/$manifest"
tar -cJf "$layer_archive" -C "$layer" .
layer_digest=$(sha256sum < "$layer_archive")
sed -e "s|^layer_url=.*|layer_url='file://$layer_archive'|" \
    -e "s/^layer_sha=.*/layer_sha='${layer_digest%% *}'/" "$installer" > "$work/with-layer.sh"
installer="$work/with-layer.sh"
layer_manifest="$ALLY_LSFG_LAYER_DIR/$manifest"

# Neither dependency exists. Install the layer, but leave the Steam purchase to the user.
begin "install the layer without Lossless Scaling" "$work/no-deps.log"
run_installer --lsfg > "$scenario_log" 2>&1
test -L "$layer_manifest"
test -s "$dest/lsfg-vk/liblsfg-vk-layer.so"
grep -F 'LSFG: Lossless Scaling on the lsfg-vk branch is required.' "$work/no-deps.log"
grep -F 'LSFG: the Vulkan layer is installed.' "$work/no-deps.log"
grep -Fx 'steam://store/993090' "$work/no-deps.log"

# From here on a fresh LSFG download would fail checksum verification.
printf 'corrupt asset' >> "$layer_archive"
mv "$layer_manifest" "$work/detached-layer-link"
printf 'unmanaged file\n' > "$layer_manifest"
begin "preserve a conflicting Vulkan manifest" "$work/conflicting-layer.log"
run_installer --lsfg > "$scenario_log" 2>&1
grep -F 'LSFG: could not register the layer in the user folder.' "$work/conflicting-layer.log"
grep -Fx 'unmanaged file' "$layer_manifest"
mv "$layer_manifest" "$work/conflicting-layer.json"
begin "restore the managed layer without downloading it again"
run_installer --lsfg
test -L "$layer_manifest"

begin "report that only the Lossless Scaling DLL is missing" "$work/no-dll.log"
run_installer --lsfg > "$scenario_log" 2>&1
grep -F 'LSFG: Lossless Scaling on the lsfg-vk branch is required.' "$work/no-dll.log"
if grep -Fq 'Downloading and checking the LSFG Vulkan layer' "$work/no-dll.log"; then
    echo 'error: installer redownloaded the LSFG layer when only the DLL was missing' >&2
    exit 1
fi
dll="$HOME/.local/share/Steam/steamapps/common/Lossless Scaling/lsfg-vk.dll"
mkdir -p -- "$(dirname -- "$dll")"
printf 'fake steam dll\n' > "$dll"
begin "detect LSFG when both components are present" "$work/ready.log"
run_installer --no-lsfg > "$scenario_log" 2>&1
grep -F 'LSFG: ready.' "$work/ready.log"
if grep -Fq 'Downloading and checking the LSFG Vulkan layer' "$work/ready.log"; then
    echo 'error: installer redownloaded the LSFG layer when both dependencies were present' >&2
    exit 1
fi

begin "uninstall Playwake and its managed layer"
"$dest/packaging/uninstall.sh" --yes --dir "$dest"
test ! -L "$layer_manifest"
test ! -e "$dest"
test -s "$dll"

# An unmanaged copy of the layer is preserved through installation and removal.
begin "preserve the unmanaged layer during install and uninstall"
mkdir -p "$ALLY_LSFG_LAYER_DIR"
printf '%s\n' '{"layer":{"name":"VK_LAYER_LSFGVK_frame_generation","library_path":"liblsfg-vk-layer.so"}}' \
    > "$layer_manifest"
run_installer --lsfg
test ! -e "$dest/lsfg-vk/registration"
"$dest/packaging/uninstall.sh" --yes --dir "$dest"
test -f "$layer_manifest"
mv "$layer_manifest" "$work/unmanaged.json"

begin "reject an incorrect LSFG SHA-256" "$work/layer-mismatch.log"
status=0
run_installer --lsfg > "$scenario_log" 2>&1 || status=$?
[[ $status == 1 ]] || fail "Expected LSFG checksum rejection to exit 1, got $status"
grep -F 'LSFG layer SHA-256 mismatch.' "$work/layer-mismatch.log"
test ! -e "$dest"
test ! -e "$layer_manifest"

# Keep a valid archive paired with the wrong digest so tar errors cannot pass this test.
(
    cd "$release"
    printf '%064d  %s\n' 0 playwake-1.2.4-steamos-x86_64.tar.gz > playwake-1.2.4-steamos-x86_64.tar.gz.sha256
)
dest="$work/must not be created"
begin "reject an incorrect Playwake SHA-256" "$work/mismatch.log"
status=0
run_installer > "$scenario_log" 2>&1 || status=$?
[[ $status == 1 ]] || fail "Expected Playwake checksum rejection to exit 1, got $status"
grep -F 'SHA-256 mismatch. Installation stopped.' "$work/mismatch.log"
test ! -e "$dest"

# Ask a desktop launcher to expand Exec and %k with a filename containing spaces.
# A terminal substitute lets the launch run in headless CI.
if command -v gio >/dev/null; then
    begin "launch the desktop entry through GIO with a filename containing spaces"
    mkdir "$work/bin"
    cat > "$work/bin/gnome-terminal" <<'TERMINAL'
#!/usr/bin/env bash
case $1 in --|-e|-x) shift ;; esac
{
    printf 'Terminal command:'
    printf ' %q' "$@"
    printf '\n'
    "$@" --yes --no-gui --no-shortcut --dir "$PLAYWAKE_TEST_DEST"
} > "$XDG_RUNTIME_DIR/launcher.log" 2>&1
printf '%s\n' "$?" > "$XDG_RUNTIME_DIR/launcher.status.tmp"
mv "$XDG_RUNTIME_DIR/launcher.status.tmp" "$XDG_RUNTIME_DIR/launcher.status"
TERMINAL
    chmod +x "$work/bin/gnome-terminal"
    ln -s gnome-terminal "$work/bin/xdg-terminal-exec"
    cp "$desktop" "$work/Playwake Installer.desktop"
    # Older gio launch reads a keyfile. The file-backed API retains the path
    # needed to expand %k, as it does when a file manager opens the launcher.
    PLAYWAKE_TEST_DEST="$dest" PATH="$work/bin:$PATH" \
        python3 - "$work/Playwake Installer.desktop" > "$work/gio.log" 2>&1 <<'PYTHON'
import ctypes as c
import os
import sys

class GError(c.Structure):
    _fields_ = [("domain", c.c_uint), ("code", c.c_int), ("message", c.c_char_p)]

gio = c.CDLL("libgio-2.0.so.0")
gio.g_desktop_app_info_new_from_filename.argtypes = [c.c_char_p]
gio.g_desktop_app_info_new_from_filename.restype = c.c_void_p
gio.g_app_info_launch.argtypes = [c.c_void_p, c.c_void_p, c.c_void_p, c.POINTER(c.POINTER(GError))]
gio.g_app_info_launch.restype = c.c_int

app = gio.g_desktop_app_info_new_from_filename(os.fsencode(sys.argv[1]))
if not app:
    sys.exit(f"GIO could not load {sys.argv[1]}")
error = c.POINTER(GError)()
if not gio.g_app_info_launch(app, None, None, c.byref(error)):
    message = os.fsdecode(error.contents.message) if error else "unknown error"
    sys.exit(f"GIO could not launch {sys.argv[1]}: {message}")
PYTHON
    for _ in {1..150}; do
        [[ ! -f $work/launcher.status ]] || break
        sleep 0.1
    done
    if [[ ! -f $work/launcher.status ]]; then
        fail 'The desktop command did not report its exit status within 15 seconds'
    fi
    status=$(cat "$work/launcher.status")
    [[ $status == 1 ]] || fail "Expected the desktop command to exit 1, got $status"
    grep -F 'SHA-256 mismatch. Installation stopped.' "$work/launcher.log" ||
        fail 'The desktop command did not report a checksum mismatch'
    test ! -e "$dest" || fail 'The desktop command created the install directory after checksum rejection'
else
    echo 'Skipping the desktop launch check because gio is unavailable.'
fi

echo 'Desktop installer tests passed.'
