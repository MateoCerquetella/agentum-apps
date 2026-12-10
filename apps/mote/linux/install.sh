#!/bin/sh
# Install Mote for the current user. Needs python-gobject, gtk3 and webkit2gtk-4.1.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
APP_DIR="$HOME/.local/share/mote"
BIN_DIR="$HOME/.local/bin"
UNIT_DIR="$HOME/.config/systemd/user"
DESKTOP_DIR="$HOME/.local/share/applications"

if [ ! -f "$ROOT/../web/index.html" ] || [ ! -f "$ROOT/../web/notes.html" ]; then
    echo "Mote: build the web bundle first with ../build.sh" >&2
    exit 1
fi

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR" "$BIN_DIR" "$UNIT_DIR" "$DESKTOP_DIR" "$HOME/.config/autostart"
cp -R "$ROOT/mote" "$APP_DIR/mote"
cp -R "$ROOT/../web" "$APP_DIR/web"
mkdir -p "$APP_DIR/bin"
cp "$ROOT/bin/mote" "$ROOT/bin/mote-toggle" "$APP_DIR/bin/"
chmod +x "$APP_DIR/bin/mote" "$APP_DIR/bin/mote-toggle"

ln -sf "$APP_DIR/bin/mote" "$BIN_DIR/mote"
ln -sf "$APP_DIR/bin/mote-toggle" "$BIN_DIR/mote-toggle"

sed "s|^Exec=mote|Exec=$BIN_DIR/mote|" "$ROOT/packaging/mote.desktop" > "$DESKTOP_DIR/mote.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true
fi

cp "$ROOT/data/mote.service" "$UNIT_DIR/mote.service"
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload 2>/dev/null || true
    systemctl --user enable mote.service 2>/dev/null || true
    # Restart so a running Mote picks up the new code (and its `notes` action).
    systemctl --user restart mote.service 2>/dev/null || true
fi

echo "installed $APP_DIR"
echo "notes: $BIN_DIR/mote --notes (the Mote Notes launcher)"
echo "quick note hotkey: bind $BIN_DIR/mote (Ctrl+Shift+')"
echo "start at login: systemctl --user enable mote.service"
