#!/bin/sh
# Remove Agentum Notes for the current user. Leaves the Markdown notes alone.
set -eu

PREFIX=${PREFIX:-"$HOME/.local"}
APPDIR="$PREFIX/share/agentum-notes"

if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
    systemctl --user disable --now agentum-notes.service 2>/dev/null || true
fi
rm -f "$HOME/.config/systemd/user/agentum-notes.service"
rm -f "$HOME/.config/autostart/agentum-notes.desktop"
rm -f "$HOME/.local/share/applications/agentum-notes.desktop"
rm -f "$PREFIX/bin/agentum-notes" "$PREFIX/bin/agentum-notes-toggle"
rm -rf "$APPDIR"
echo "removed Agentum Notes"
