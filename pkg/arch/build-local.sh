#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/../.."
VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/')
WORK="$PWD/target/package"
mkdir -p "$WORK"
cp pkg/arch/zestwm/PKGBUILD "$WORK/PKGBUILD"
git ls-files --cached --others --exclude-standard --deduplicate -z |
    while IFS= read -r -d '' file; do
        [ ! -e "$file" ] || printf '%s\0' "$file"
    done |
    tar --null --files-from=- --transform "s|^|zestwm-$VERSION/|" -czf "$WORK/zestwm-${VERSION/-/}.tar.gz"
export ZESTWM_TARGET_DIR="$PWD/target"
cd "$WORK"
makepkg --force --nodeps --noconfirm --cleanbuild
