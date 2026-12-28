#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")"
BIN="$HOME/.local/bin"
SETTINGS="${XDG_DATA_HOME:-$HOME/.local/share}/zestshell/settings"

install -Dm755 -t "$BIN" bin/zestwm bin/zwmctl
install -Dm644 -t "$SETTINGS" share/zestshell/settings/zestwm.toml

echo "zestwm and zwmctl are in $BIN"
