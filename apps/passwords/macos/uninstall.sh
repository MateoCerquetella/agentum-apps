#!/bin/bash
# Remove Agentum Passwords. Your .kdbx and its backups stay.
uid=$(id -u)
for label in dev.agentum.passwords dev.agentum.passwords.update; do
    launchctl bootout "gui/$uid/$label" 2>/dev/null || true
    rm -f "$HOME/Library/LaunchAgents/$label.plist"
done
for d in /Applications "$HOME/Applications"; do
    "$d/Agentum Passwords.app/Contents/MacOS/agentum-passwords" --quit 2>/dev/null || true
    rm -rf "$d/Agentum Passwords.app"
done
echo "removed Agentum Passwords"
