#!/bin/sh
# Remove Mote for the current user. Leaves the Markdown notes alone.
set -eu

PREFIX=${PREFIX:-"$HOME/.local"}
APPDIR="$PREFIX/share/mote"

if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
    systemctl --user disable --now mote.service 2>/dev/null || true
fi
rm -f "$HOME/.config/systemd/user/mote.service"
rm -f "$HOME/.local/share/applications/mote.desktop"
rm -f "$PREFIX/bin/mote" "$PREFIX/bin/mote-toggle"
rm -rf "$APPDIR"
echo "removed Mote"
