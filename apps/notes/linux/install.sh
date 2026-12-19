#!/bin/sh
# Install Agentum Notes for the current user. Needs python-gobject, gtk3 and webkit2gtk-4.1.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
APP_DIR="$HOME/.local/share/agentum-notes"
BIN_DIR="$HOME/.local/bin"
UNIT_DIR="$HOME/.config/systemd/user"
DESKTOP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor"

if [ ! -f "$ROOT/../web/index.html" ] || [ ! -f "$ROOT/../web/notes.html" ]; then
    echo "Agentum Notes: build the web bundle first with ../build.sh" >&2
    exit 1
fi

# The app was called Mote: stop and remove that install so two don't run side by side.
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now mote.service 2>/dev/null || true
fi
pkill -f "from mote.app import" 2>/dev/null || true
rm -rf "$HOME/.local/share/mote"
rm -f "$BIN_DIR/mote" "$BIN_DIR/mote-toggle" "$DESKTOP_DIR/mote.desktop" \
    "$UNIT_DIR/mote.service" "$HOME/.config/autostart/mote.desktop"

rm -rf "$APP_DIR"
mkdir -p "$APP_DIR" "$BIN_DIR" "$UNIT_DIR" "$DESKTOP_DIR" "$HOME/.config/autostart"
cp -R "$ROOT/agentum_notes" "$APP_DIR/agentum_notes"
cp -R "$ROOT/../web" "$APP_DIR/web"
mkdir -p "$APP_DIR/bin"
cp "$ROOT/bin/agentum-notes" "$ROOT/bin/agentum-notes-toggle" "$APP_DIR/bin/"
chmod +x "$APP_DIR/bin/agentum-notes" "$APP_DIR/bin/agentum-notes-toggle"

ln -sf "$APP_DIR/bin/agentum-notes" "$BIN_DIR/agentum-notes"
ln -sf "$APP_DIR/bin/agentum-notes-toggle" "$BIN_DIR/agentum-notes-toggle"

if [ -f "$ROOT/../icon/agentum-notes.svg" ]; then
    mkdir -p "$ICON_DIR/scalable/apps" "$ICON_DIR/256x256/apps"
    cp "$ROOT/../icon/agentum-notes.svg" "$ICON_DIR/scalable/apps/agentum-notes.svg"
    cp "$ROOT/../icon/agentum-notes-256.png" "$ICON_DIR/256x256/apps/agentum-notes.png"
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -q -t "$ICON_DIR" 2>/dev/null || true
    fi
fi

sed "s|^Exec=agentum-notes|Exec=$BIN_DIR/agentum-notes|" "$ROOT/packaging/agentum-notes.desktop" \
    > "$DESKTOP_DIR/agentum-notes.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true
fi
# Agentum's "Open desktop app" link (agentum-notes://open) opens the Quick Note.
if command -v xdg-mime >/dev/null 2>&1; then
    xdg-mime default agentum-notes.desktop x-scheme-handler/agentum-notes >/dev/null 2>&1 || true
fi

cp "$ROOT/data/agentum-notes.service" "$UNIT_DIR/agentum-notes.service"
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload 2>/dev/null || true
    systemctl --user enable agentum-notes.service 2>/dev/null || true
    # Restart so a running Agentum Notes picks up the new code (and its `notes` action). The
    # background updater (AGENTUM_NOTES_UPDATE=1) doesn't: the app restarts itself once no window
    # is open, so an update never closes a note you're writing.
    if [ -z "${AGENTUM_NOTES_UPDATE:-}" ]; then
        systemctl --user restart agentum-notes.service 2>/dev/null || true
    fi
fi

# Last, so a running app only sees the new release once every file is in place.
if [ -f "$ROOT/../release" ]; then
    cp "$ROOT/../release" "$APP_DIR/release"
fi

echo "installed $APP_DIR"
echo "notes: $BIN_DIR/agentum-notes --notes (Agentum Notes in your launcher)"
echo "quick note hotkey: bind $BIN_DIR/agentum-notes-toggle (Ctrl+Shift+')"
echo "start at login: systemctl --user enable agentum-notes.service"
