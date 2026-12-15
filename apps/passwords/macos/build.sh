#!/bin/bash
# Build "Agentum Passwords.app" (no Dock icon: it lives on its shortcut, Cmd+Shift+\).
# AGENTUM_PASSWORDS_UNIVERSAL=1 builds one binary for Apple Silicon and Intel.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/macos/Agentum Passwords.app"
export MACOSX_DEPLOYMENT_TARGET=11.0

cd "$ROOT"
if [[ "${AGENTUM_PASSWORDS_UNIVERSAL:-0}" == "1" ]]; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
    cargo build --release --locked --target aarch64-apple-darwin
    cargo build --release --locked --target x86_64-apple-darwin
    bins=(target/aarch64-apple-darwin/release/agentum-passwords target/x86_64-apple-darwin/release/agentum-passwords)
else
    cargo build --release --locked
    bins=(target/release/agentum-passwords)
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/macos/Info.plist" "$APP/Contents/Info.plist"
lipo -create "${bins[@]}" -output "$APP/Contents/MacOS/agentum-passwords"

# The app icon: every size macOS asks for, from the 1024px render of ../icon/agentum-passwords.svg.
ICONSET="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET"
for size in 16 32 128 256 512; do
    sips -z $size $size "$ROOT/icon/agentum-passwords-1024.png" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$ROOT/icon/agentum-passwords-1024.png" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$ICONSET")"

# CI writes ../release (passwords-<build>); the installer and updater compare it.
if [[ -f "$ROOT/release" ]]; then
    cp "$ROOT/release" "$APP/Contents/Resources/release"
    /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $(sed 's/^passwords-//' "$ROOT/release")" "$APP/Contents/Info.plist"
fi

codesign --force --deep --sign - "$APP" >/dev/null 2>&1
echo "built $APP"
