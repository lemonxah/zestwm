#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/../.."
[ "${ZESTWM_INNER:-}" = 1 ] || exec pkg/container.sh tarball "${1:-ubuntu:22.04}" pkg/tarball/build-tarball.sh

VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/')
NAME="zestwm-$VERSION-linux-$(uname -m)"
OUT="$PWD/target/packages"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
TREE="$WORK/$NAME"

cargo build --release --locked
pkg/stage.sh "$WORK/usr" "$CARGO_TARGET_DIR/release"
mkdir -p "$OUT"
mv "$WORK/usr" "$TREE"
mv "$WORK/etc" "$TREE/etc"
install -Dm644 -t "$TREE/share/doc/zestwm" LICENSE
install -m644 LICENSE README.md "$TREE/"
install -m755 pkg/tarball/install.sh "$TREE/install.sh"

tar -C "$WORK" --sort=name --owner=0 --group=0 --numeric-owner -cf - "$NAME" | xz -T0 -6 > "$OUT/$NAME.tar.xz"
echo "$OUT/$NAME.tar.xz"
