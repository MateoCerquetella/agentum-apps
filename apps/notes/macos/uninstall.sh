#!/bin/sh
# Remove Agentum Notes and its login item from this Mac. Leaves the Markdown notes alone.
set -eu
launchctl bootout "gui/$(id -u)/dev.agentum.notes.update" 2>/dev/null || true
launchctl bootout "gui/$(id -u)/dev.agentum.notes" 2>/dev/null || true
rm -f "$HOME/Library/LaunchAgents/dev.agentum.notes.plist" "$HOME/Library/LaunchAgents/dev.agentum.notes.update.plist"
pkill -f "Agentum Notes.app/Contents/MacOS/AgentumNotes" 2>/dev/null || true
rm -rf "$HOME/Applications/Agentum Notes.app"
rm -rf "/Applications/Agentum Notes.app" 2>/dev/null || true
echo "removed Agentum Notes"
