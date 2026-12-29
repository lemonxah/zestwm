#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/../.."
[ "${ZESTWM_INNER:-}" = 1 ] || exec pkg/container.sh deb "${1:-debian:12}" pkg/deb/build-deb.sh

VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/; s/-/~/')
ARCH=$(dpkg --print-architecture)
FULL="$VERSION-$SUFFIX"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
TREE="$WORK/zestwm"
OUT="$PWD/target/packages"

DIALS=()
if pkg-config --atleast-version=1.26 libinput; then DIALS=(--features dials); fi
cargo build --release --locked "${DIALS[@]}"
mkdir -p "$TREE/DEBIAN" "$WORK/debian" "$OUT"
pkg/stage.sh "$TREE/usr" "$CARGO_TARGET_DIR/release"
install -Dm644 LICENSE "$TREE/usr/share/doc/zestwm/copyright"

(cd "$TREE" && find etc -type f -printf '/%p\n') > "$TREE/DEBIAN/conffiles"

printf 'Source: zestwm\n\nPackage: zestwm\nArchitecture: any\n' > "$WORK/debian/control"
LIBRARIES=$(cd "$WORK" && dpkg-shlibdeps -O "$TREE"/usr/bin/* | sed -n 's/^shlibs:Depends=//p')
field() {
    sed -n "/^$1:/,/^[A-Z]/p" pkg/deb/debian/control | sed '1d; /^[A-Z]/d; /\${/d; s/^ //' | tr -d '\n' | sed 's/,$//; s/,/, /g'
}

cat > "$TREE/DEBIAN/control" <<CONTROL
Package: zestwm
Version: $FULL
Section: x11
Priority: optional
Architecture: $ARCH
Depends: $LIBRARIES, $(field Depends)
Recommends: $(field Recommends)
Installed-Size: $(du -sk "$TREE" | cut -f1)
Maintainer: lemonxah <lemonxah@users.noreply.github.com>
Homepage: https://github.com/lemonxah/zestwm
$(sed -n '/^Description:/,$p' pkg/deb/debian/control)
CONTROL

dpkg-deb --build --root-owner-group "$TREE" "$OUT/zestwm_${FULL}_$ARCH.deb"
