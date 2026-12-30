#!/bin/bash
set -euo pipefail
umask 022

usage() {
    echo "usage: sudo ./install.sh [--uninstall] [PREFIX]"
    echo "PREFIX is /usr/local if it is not given"
}

fail() {
    echo "$1" >&2
    exit 1
}

install_all() {
    if ! bin/zestwm --version >/dev/null; then
        ldd bin/zestwm | grep 'not found' >&2 || true
        fail "zestwm does not start on this system, so nothing was installed"
    fi
    for file in "${FILES[@]}"; do
        mode=644
        [[ "$file" != bin/* ]] || mode=755
        install -Dm"$mode" "$file" "$PREFIX/$file"
    done
    sed -i "s|/usr/bin/zestwm|$PREFIX/bin/zestwm|g" "$PREFIX/$ENTRY"
    [ -x /usr/bin/systemd-cat ] || sed -i "s|^Exec=.*|Exec=$PREFIX/bin/zestwm-watch|" "$PREFIX/$ENTRY"
    if [ -e "/$SHARING" ] && ! cmp -s "$SHARING" "/$SHARING"; then
        echo "/$SHARING was changed on this system and stays as it is"
    else
        install -Dm644 "$SHARING" "/$SHARING"
    fi
    echo "$("$PREFIX/bin/zestwm" --version) is in $PREFIX. Choose zestwm on the login screen"
}

uninstall_all() {
    for file in "${FILES[@]}"; do
        rm -f "$PREFIX/$file"
    done
    if cmp -s "$SHARING" "/$SHARING"; then
        rm "/$SHARING"
    elif [ -e "/$SHARING" ]; then
        echo "/$SHARING was changed on this system and stays as it is"
    fi
    for folder in "$PREFIX/share/doc/zestwm" "$PREFIX/share/zestshell/settings" "$PREFIX/share/zestshell" "/${SHARING%/*}"; do
        [ ! -d "$folder" ] || rmdir --ignore-fail-on-non-empty "$folder"
    done
    echo "zestwm is removed from $PREFIX"
}

main() {
    ACTION=install_all
    PREFIX=
    for arg in "$@"; do
        case "$arg" in
            -h | --help) usage; exit 0 ;;
            --uninstall) ACTION=uninstall_all ;;
            /*) [ -z "$PREFIX" ] || { usage >&2; exit 1; }; PREFIX="${arg%/}" ;;
            *) usage >&2; exit 1 ;;
        esac
    done
    PREFIX="${PREFIX:-/usr/local}"
    [ "$(id -u)" = 0 ] || fail "run it with sudo"
    cd "$(dirname "$0")"

    ENTRY=share/wayland-sessions/zestwm.desktop
    SHARING=etc/xdg/xdg-desktop-portal-wlr/zestwm
    mapfile -t FILES < <(find bin lib share -type f)
    "$ACTION"
}

main "$@"; exit
