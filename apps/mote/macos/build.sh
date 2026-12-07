#!/bin/zsh
# Build Mote.app: one Swift binary plus the web bundle from ../web.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
APP="$ROOT/Mote.app"
WEB="$ROOT/../web"

if [[ ! -f "$WEB/index.html" ]]; then
    echo "Mote: build the web bundle first with ../build.sh" >&2
    exit 1
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/Resources/Info.plist" "$APP/Contents/Info.plist"
rsync -a "$WEB/" "$APP/Contents/Resources/web/"

sources=("$ROOT/Sources/Main.swift")
flags=(-O -swift-version 5 -framework Cocoa -framework WebKit -framework Carbon -framework Security)

if [[ "${MOTE_UNIVERSAL:-0}" == "1" ]]; then
    swiftc "${flags[@]}" -target x86_64-apple-macos13.0 "${sources[@]}" -o "$APP/Contents/MacOS/Mote-x86_64"
    swiftc "${flags[@]}" -target arm64-apple-macos13.0 "${sources[@]}" -o "$APP/Contents/MacOS/Mote-arm64"
    lipo -create "$APP/Contents/MacOS/Mote-x86_64" "$APP/Contents/MacOS/Mote-arm64" -output "$APP/Contents/MacOS/Mote"
    rm "$APP/Contents/MacOS/Mote-x86_64" "$APP/Contents/MacOS/Mote-arm64"
else
    arch="$(uname -m)"
    swiftc "${flags[@]}" -target "${arch}-apple-macos13.0" "${sources[@]}" -o "$APP/Contents/MacOS/Mote"
fi

codesign --force --deep --sign - "$APP" >/dev/null 2>&1
echo "built $APP"
