#!/bin/bash
set -euo pipefail

USAGE="usage: pkg/stage.sh DESTINATION [RELEASE_DIR]"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="${1:?$USAGE}"
BUILD="${2:-$ROOT/target/release}"
ETC="${ETC:-${DEST%/usr*}/etc}"
case "$DEST" in
    */usr) PREFIX=/usr ;;
    *) PREFIX="$DEST" ;;
esac

install -Dm755 -t "$DEST/bin" "$BUILD"/{zestwm,zestwm-watch,zwmctl}
install -Dm644 -t "$DEST/share/zestshell/settings" "$ROOT/data/settings/zestwm.toml"
install -Dm644 -t "$DEST/share/wayland-sessions" "$ROOT/data/wayland-sessions/zestwm.desktop"
install -Dm644 -t "$DEST/share/xdg-desktop-portal" "$ROOT/data/xdg-desktop-portal/zestwm-portals.conf"
install -Dm644 -t "$DEST/share/xdg-desktop-portal/portals" "$ROOT/data/xdg-desktop-portal/portals/zestwm.portal"
install -Dm644 -t "$DEST/lib/systemd/user" "$ROOT/data/systemd/zestwm-session.target"
install -Dm644 -t "$ETC/xdg/xdg-desktop-portal-wlr" "$ROOT/data/xdg-desktop-portal-wlr/zestwm"
install -Dm644 -t "$DEST/share/doc/zestwm" "$ROOT/README.md"
sed -i "s|/usr/bin/zestwm|$PREFIX/bin/zestwm|g" "$DEST/share/wayland-sessions/zestwm.desktop"
