#!/bin/sh
# Install Agentum Passwords for the current user, from a release tarball or this checkout
# (after `cargo build --release`). Nothing needs sudo; the binary only needs glibc.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
APP_DIR="$HOME/.local/share/agentum-passwords"
BIN_DIR="$HOME/.local/bin"
DESKTOP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICON_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"

bin="$ROOT/agentum-passwords"
[ -f "$bin" ] || bin="$ROOT/target/release/agentum-passwords"
[ -f "$bin" ] || { echo "Agentum Passwords: build it first (cargo build --release)" >&2; exit 1; }

mkdir -p "$APP_DIR/bin" "$BIN_DIR" "$DESKTOP_DIR"
# Next to it, then swap: a running copy keeps its file until it exits.
cp "$bin" "$APP_DIR/bin/.agentum-passwords.new"
chmod 755 "$APP_DIR/bin/.agentum-passwords.new"
mv -f "$APP_DIR/bin/.agentum-passwords.new" "$APP_DIR/bin/agentum-passwords"
ln -sf "$APP_DIR/bin/agentum-passwords" "$BIN_DIR/agentum-passwords"

if [ -f "$ROOT/icon/agentum-passwords.svg" ]; then
    mkdir -p "$ICON_DIR/scalable/apps" "$ICON_DIR/256x256/apps"
    cp "$ROOT/icon/agentum-passwords.svg" "$ICON_DIR/scalable/apps/agentum-passwords.svg"
    cp "$ROOT/icon/agentum-passwords-256.png" "$ICON_DIR/256x256/apps/agentum-passwords.png"
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$ICON_DIR" 2>/dev/null || true
fi
sed "s|^Exec=agentum-passwords|Exec=$BIN_DIR/agentum-passwords|" "$ROOT/linux/agentum-passwords.desktop" \
    >"$DESKTOP_DIR/agentum-passwords.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true

# An update leaves a running copy (and its unlocked vault) be: it moves to the new binary on its
# own once it's locked and closed. A fresh install restarts it.
if [ -z "${AGENTUM_PASSWORDS_UPDATE:-}" ]; then
    "$BIN_DIR/agentum-passwords" --quit 2>/dev/null || true
fi
[ -f "$ROOT/release" ] && cp "$ROOT/release" "$APP_DIR/release"

echo "installed $APP_DIR"
echo "open it: bind $BIN_DIR/agentum-passwords to a key (it opens and closes the popup)"
