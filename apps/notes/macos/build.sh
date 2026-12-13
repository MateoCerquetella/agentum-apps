#!/bin/zsh
# Build "Agentum Notes.app": one Swift binary plus the web bundle from ../web.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
APP="$ROOT/Agentum Notes.app"
BIN="$APP/Contents/MacOS/AgentumNotes"
WEB="$ROOT/../web"

if [[ ! -f "$WEB/index.html" ]]; then
    echo "Agentum Notes: build the web bundle first with ../build.sh" >&2
    exit 1
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/Resources/Info.plist" "$APP/Contents/Info.plist"
rsync -a "$WEB/" "$APP/Contents/Resources/web/"

# The app icon: every size macOS asks for, from the 1024px render of ../icon/agentum-notes.svg.
ICONSET="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
    sips -z $size $size "$ROOT/../icon/agentum-notes-1024.png" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$ROOT/../icon/agentum-notes-1024.png" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$ICONSET")"

sources=("$ROOT/Sources/Main.swift")
flags=(-O -swift-version 5 -framework Cocoa -framework WebKit -framework Carbon -framework Security -framework LocalAuthentication)

if [[ "${AGENTUM_NOTES_UNIVERSAL:-0}" == "1" ]]; then
    swiftc "${flags[@]}" -target x86_64-apple-macos13.0 "${sources[@]}" -o "$BIN-x86_64"
    swiftc "${flags[@]}" -target arm64-apple-macos13.0 "${sources[@]}" -o "$BIN-arm64"
    lipo -create "$BIN-x86_64" "$BIN-arm64" -output "$BIN"
    rm "$BIN-x86_64" "$BIN-arm64"
else
    arch="$(uname -m)"
    swiftc "${flags[@]}" -target "${arch}-apple-macos13.0" "${sources[@]}" -o "$BIN"
fi

# CI writes ../release (notes-<build>): the updater compares it, and the app restarts into a new one.
if [[ -f "$ROOT/../release" ]]; then
    cp "$ROOT/../release" "$APP/Contents/Resources/release"
    build="$(sed 's/^notes-//' "$ROOT/../release")"
    /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $build" "$APP/Contents/Info.plist"
fi

codesign --force --deep --sign - "$APP" >/dev/null 2>&1
echo "built $APP"
