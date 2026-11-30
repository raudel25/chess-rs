#!/usr/bin/env bash
# Builds Chess.app (macOS) in target/release/bundle/. With --install it is copied to ~/Applications.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release

app="target/release/bundle/Chess.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/chess-rs "$app/Contents/MacOS/chess-rs"

# icon: iconset with every size macOS expects, converted to .icns with the system tools
iconset="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    cp "assets/icon/icon_${size}.png" "$iconset/icon_${size}x${size}.png"
    cp "assets/icon/icon_$((size * 2)).png" "$iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"

version="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# ad-hoc signature: enough to run it on this Mac (other Macs will ask for confirmation)
codesign --force --deep --sign - "$app" >/dev/null

if [[ "${1:-}" == "--install" ]]; then
    mkdir -p "$HOME/Applications"
    rm -rf "$HOME/Applications/Chess.app"
    cp -R "$app" "$HOME/Applications/"
    echo "Installed in $HOME/Applications/Chess.app"
else
    echo "$app"
fi
