#!/usr/bin/env bash
# Installs chess-rs for the current user: binary, icons and menu entry (.desktop).
# PREFIX defaults to ~/.local. With --uninstall the same files are removed.
# From the source tree it builds the binary; from a release package it uses the included one.
set -euo pipefail
cd "$(dirname "$0")/.."

prefix="${PREFIX:-$HOME/.local}"
sizes=(16 32 64 128 256 512)

if [[ "${1:-}" == "--uninstall" ]]; then
    rm -f "$prefix/bin/chess-rs" "$prefix/share/applications/chess-rs.desktop"
    for size in "${sizes[@]}"; do
        rm -f "$prefix/share/icons/hicolor/${size}x${size}/apps/chess-rs.png"
    done
    echo "Removed chess-rs from $prefix"
    exit 0
fi

if [[ -f chess-rs && -x chess-rs ]]; then
    binary=chess-rs  # release package
else
    cargo build --release
    binary=target/release/chess-rs
fi

install -Dm755 "$binary" "$prefix/bin/chess-rs"
for size in "${sizes[@]}"; do
    install -Dm644 "assets/icon/icon_${size}.png" "$prefix/share/icons/hicolor/${size}x${size}/apps/chess-rs.png"
done
install -Dm644 packaging/linux/chess-rs.desktop "$prefix/share/applications/chess-rs.desktop"

# refresh the caches when the tools exist (not every desktop needs them)
command -v update-desktop-database >/dev/null && update-desktop-database "$prefix/share/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$prefix/share/icons/hicolor" || true

echo "Installed in $prefix (make sure $prefix/bin is in your PATH)"
