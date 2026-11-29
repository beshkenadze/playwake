# syntax=docker/dockerfile:1.7
FROM archlinux:base@sha256:375a401bb3c6376b37f40b6dfa25067db37ec78d0b7af67ae6315f43a0184a9d
COPY pacman.conf /etc/pacman.conf
# SteamOS signs its packages with the keys in holo-keyring; the checksum pins the keyring.
ADD --checksum=sha256:cc21dbcbe1b4130438bbb109bb8382a1513c6e116a9e59ad0b139475ccad4252 \
    https://steamdeck-packages.steamos.cloud/archlinux-mirror/holo-3.9/os/x86_64/holo-keyring-20250801-2-any.pkg.tar.zst \
    /tmp/holo-keyring.pkg.tar.zst
# -Syuu moves every package to SteamOS 3.9's version, also downwards.
RUN pacman-key --init && pacman -U --noconfirm /tmp/holo-keyring.pkg.tar.zst \
    && pacman-key --populate holo \
    && pacman -Syuu --noconfirm \
    && pacman -S --noconfirm --needed gcc meson ninja pkgconf glib2-devel gstreamer gst-plugins-base-libs patch \
    && pacman -Scc --noconfirm && rm /tmp/holo-keyring.pkg.tar.zst
