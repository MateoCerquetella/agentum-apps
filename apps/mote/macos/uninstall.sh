#!/bin/sh
# Remove Mote and its login item from this Mac.
set -eu
launchctl bootout "gui/$(id -u)/dev.agentum.mote" 2>/dev/null || true
rm -f "$HOME/Library/LaunchAgents/dev.agentum.mote.plist"
rm -rf "$HOME/Applications/Mote.app"
echo "removed Mote"
