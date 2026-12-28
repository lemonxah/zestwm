#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/../.."
[ "${ZESTWM_INNER:-}" = 1 ] || exec pkg/container.sh appimage "${1:-ubuntu:22.04}" pkg/appimage/build-appimage.sh

VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/')
APPDIR="$CARGO_TARGET_DIR/AppDir"
OUT="$PWD/target/packages"
NAME="zestwm-$VERSION-x86_64.AppImage"

cargo build --release --locked
rm -rf "$APPDIR"
mkdir -p "$OUT"
pkg/stage.sh "$APPDIR/usr" "$CARGO_TARGET_DIR/release"
pkg/tarball/build-tarball.sh "$APPDIR/usr" "$VERSION"

SYSTEM="/usr/lib/$(gcc -print-multiarch)"
for lib in \
    libxkbcommon.so.0 libxkbcommon-x11.so.0 libwayland-client.so.0 libwayland-egl.so.1 libwayland-server.so.0 \
    libseat.so.1 libinput.so.10 libevdev.so.2 libmtdev.so.1 libwacom.so.9 libgudev-1.0.so.0 libudev.so.1 libgbm.so.1; do
    install -Dm644 "$SYSTEM/$lib" "$APPDIR/usr/lib/fallback/$lib/$lib"
done
for package in \
    libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libwayland-egl1 libwayland-server0 \
    libseat1 libinput10 libevdev2 libmtdev1 libwacom9 libgudev-1.0-0 libudev1 libgbm1; do
    install -Dm644 "/usr/share/doc/$package/copyright" "$APPDIR/usr/share/doc/$package/copyright"
done

install -Dm644 LICENSE "$APPDIR/usr/share/doc/zestwm/LICENSE"
install -m755 pkg/appimage/AppRun "$APPDIR/AppRun"
install -m644 pkg/appimage/zestwm.desktop "$APPDIR/zestwm.desktop"
rsvg-convert -w 256 -h 256 pkg/appimage/zestwm.svg -o "$APPDIR/zestwm.png"
cp "$APPDIR/zestwm.png" "$APPDIR/.DirIcon"

cd "$OUT"
rm -f "$NAME" "$NAME.zsync"
ARCH=x86_64 VERSION="$VERSION" appimagetool --runtime-file /opt/runtime-x86_64 "$APPDIR" "$NAME"
