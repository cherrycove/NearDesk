#!/usr/bin/env bash
set -euo pipefail
umask 022
cd "$(dirname "$0")/../.."
version=$(awk -F'"' '/^version =/{print $2;exit}' Cargo.toml)
arch=$(dpkg --print-architecture)
mkdir -p target/dist
stage=$(mktemp -d target/dist/stage.XXXXXX)
chmod 755 "$stage"
trap 'rm -rf "$stage"' EXIT
if [[ -z ${RA_BIN:-} ]]; then
  cargo build --locked --release -p remote-assist-app --all-features
fi
install -Dm755 "${RA_BIN:-target/release/remote-assist}" "$stage/usr/bin/remote-assist"
strip --strip-unneeded "$stage/usr/bin/remote-assist"
install -Dm644 packaging/linux/remote-assist.desktop "$stage/usr/share/applications/remote-assist.desktop"
install -Dm644 docs/USER-GUIDE.md "$stage/usr/share/doc/remote-assist/USER-GUIDE.md"
install -Dm644 packaging/icon.png "$stage/usr/share/icons/hicolor/256x256/apps/remote-assist.png"
mkdir -p "$stage/DEBIAN"
cat >"$stage/DEBIAN/control" <<CONTROL
Package: remote-assist
Version: $version
Section: net
Priority: optional
Architecture: $arch
Maintainer: Remote Assist <maintainer@example.invalid>
Depends: libc6 (>= 2.39), libstdc++6, libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libxcb1, libwayland-client0, libvulkan1, libegl1
Recommends: mesa-vulkan-drivers, wl-clipboard, xdg-desktop-portal, pipewire, python3-dbus, python3-gi, gir1.2-gstreamer-1.0, gstreamer1.0-pipewire, gstreamer1.0-plugins-base
Suggests: ffmpeg, vainfo, mesa-va-drivers
Description: Interactive desktop assistance with per-connection consent
 Supports direct connections and optional relays.
CONTROL
dpkg-deb -Zzstd --root-owner-group --build "$stage" "target/dist/remote-assist_${version}_${arch}.deb"
