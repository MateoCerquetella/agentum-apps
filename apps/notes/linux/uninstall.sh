#!/bin/sh
# Remove Agentum Notes for the current user. Leaves the Markdown notes alone.
set -eu

PREFIX=${PREFIX:-"$HOME/.local"}
APPDIR="$PREFIX/share/agentum-notes"

if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
    systemctl --user disable --now agentum-notes.service 2>/dev/null || true
fi
if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
    systemctl --user disable --now agentum-notes-update.timer 2>/dev/null || true
fi
rm -f "$HOME/.config/systemd/user/agentum-notes.service" \
    "$HOME/.config/systemd/user/agentum-notes-update.service" \
    "$HOME/.config/systemd/user/agentum-notes-update.timer"
rm -f "$HOME/.config/autostart/agentum-notes.desktop"
rm -f "$HOME/.local/share/applications/agentum-notes.desktop"
rm -f "$PREFIX/bin/agentum-notes" "$PREFIX/bin/agentum-notes-toggle"
rm -f "$HOME/.local/share/icons/hicolor/scalable/apps/agentum-notes.svg" \
    "$HOME/.local/share/icons/hicolor/256x256/apps/agentum-notes.png"
rm -rf "$APPDIR"
echo "removed Agentum Notes"
