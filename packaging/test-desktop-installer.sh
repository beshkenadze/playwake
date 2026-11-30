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
printf 'n\n' | LANG=ru_RU.UTF-8 bash "$installer" --no-gui --dir "$dest" > "$work/cancelled.log"
grep -F 'Установленная версия: 1.2.3.' "$work/cancelled.log"
grep -F 'Обновить до 1.2.4' "$work/cancelled.log"
python3 -c 'import json, sys; assert json.load(open(sys.argv[1]))["version"] == "1.2.3"' "$dest/install.json"

mkdir -p "$HOME/.steam"
printf '"language"\t"russian"' > "$HOME/.local/share/Steam/registry.vdf"
printf 'n\n' | LANG=en_US.UTF-8 bash "$installer" --no-gui --dir "$dest" > "$work/steam-ru.log"
grep -F 'Добро пожаловать!' "$work/steam-ru.log"
printf '"Language" "english"\n' > "$HOME/.steam/registry.vdf"
printf 'n\n' | LANG=ru_RU.UTF-8 bash "$installer" --no-gui --dir "$dest" > "$work/steam-en.log"
grep -F 'Welcome! Playwake release:' "$work/steam-en.log"
mv "$HOME/.steam/registry.vdf" "$work/primary-registry.vdf"
mv "$HOME/.local/share/Steam/registry.vdf" "$work/fallback-registry.vdf"
printf 'n\n' | LANG='' LANGUAGE=ru:en bash "$installer" --no-gui --dir "$dest" > "$work/language-ru.log"
grep -F 'Добро пожаловать!' "$work/language-ru.log"

# Build a matching LSFG asset and pin its digest in the extracted test copy.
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
run_installer --lsfg > "$work/no-deps.log"
test -L "$layer_manifest"
test -s "$dest/lsfg-vk/liblsfg-vk-layer.so"
grep -F 'LSFG: Lossless Scaling on the lsfg-vk branch is required.' "$work/no-deps.log"
grep -F 'LSFG: the Vulkan layer is installed.' "$work/no-deps.log"
grep -Fx 'steam://store/993090' "$work/no-deps.log"

# From here on a fresh LSFG download would fail checksum verification.
printf 'corrupt asset' >> "$layer_archive"
mv "$layer_manifest" "$work/detached-layer-link"
printf 'unmanaged file\n' > "$layer_manifest"
run_installer --lsfg > "$work/conflicting-layer.log"
grep -F 'LSFG: could not register the layer in the user folder.' "$work/conflicting-layer.log"
grep -Fx 'unmanaged file' "$layer_manifest"
mv "$layer_manifest" "$work/conflicting-layer.json"
run_installer --lsfg
test -L "$layer_manifest"

run_installer --lsfg > "$work/no-dll.log"
grep -F 'LSFG: Lossless Scaling on the lsfg-vk branch is required.' "$work/no-dll.log"
if grep -Fq 'Downloading and checking the LSFG Vulkan layer' "$work/no-dll.log"; then
    echo 'error: installer redownloaded the LSFG layer when only the DLL was missing' >&2
    exit 1
fi
dll="$HOME/.local/share/Steam/steamapps/common/Lossless Scaling/lsfg-vk.dll"
mkdir -p -- "$(dirname -- "$dll")"
printf 'fake steam dll\n' > "$dll"
run_installer --no-lsfg > "$work/ready.log"
grep -F 'LSFG: ready.' "$work/ready.log"
if grep -Fq 'Downloading and checking the LSFG Vulkan layer' "$work/ready.log"; then
    echo 'error: installer redownloaded the LSFG layer when both dependencies were present' >&2
    exit 1
fi

"$dest/packaging/uninstall.sh" --yes --dir "$dest"
test ! -L "$layer_manifest"
test ! -e "$dest"
test -s "$dll"

# An unmanaged copy of the layer is preserved through installation and removal.
mkdir -p "$ALLY_LSFG_LAYER_DIR"
printf '%s\n' '{"layer":{"name":"VK_LAYER_LSFGVK_frame_generation","library_path":"liblsfg-vk-layer.so"}}' \
    > "$layer_manifest"
run_installer --lsfg
test ! -e "$dest/lsfg-vk/registration"
"$dest/packaging/uninstall.sh" --yes --dir "$dest"
test -f "$layer_manifest"
mv "$layer_manifest" "$work/unmanaged.json"

if run_installer --lsfg > "$work/layer-mismatch.log" 2>&1; then
    echo 'error: installer accepted an incorrect LSFG SHA-256' >&2
    exit 1
fi
grep -F 'LSFG layer SHA-256 mismatch.' "$work/layer-mismatch.log"
test ! -e "$dest"
test ! -e "$layer_manifest"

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
"$@" --yes --no-gui --no-shortcut > "$XDG_RUNTIME_DIR/launcher.log" 2>&1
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
