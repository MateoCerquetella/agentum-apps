#!/bin/sh
# Remove Agentum Passwords. Your .kdbx and its backups (~/.local/state/agentum-passwords) stay.
set -eu
"$HOME/.local/bin/agentum-passwords" --quit 2>/dev/null || true
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now agentum-passwords-update.timer 2>/dev/null || true
fi
rm -rf "$HOME/.local/share/agentum-passwords"
rm -f "$HOME/.local/bin/agentum-passwords" \
    "${XDG_DATA_HOME:-$HOME/.local/share}/applications/agentum-passwords.desktop" \
    "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/agentum-passwords.svg" \
    "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps/agentum-passwords.png" \
    "$HOME/.config/systemd/user/agentum-passwords-update.service" \
    "$HOME/.config/systemd/user/agentum-passwords-update.timer"
echo "removed Agentum Passwords (your vault and ~/.local/state/agentum-passwords are untouched)"
