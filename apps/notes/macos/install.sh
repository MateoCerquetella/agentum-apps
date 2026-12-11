#!/bin/zsh
# Build, install into ~/Applications, register the login item (--hidden: the
# Dock icon and the hotkey, no Notes window) and open the Notes window.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
"$ROOT/build.sh"

uid=$(id -u)

# The app was called Mote: remove that install so two don't run side by side.
launchctl bootout "gui/$uid/dev.agentum.mote" 2>/dev/null || true
rm -f "$HOME/Library/LaunchAgents/dev.agentum.mote.plist"
pkill -f "Mote.app/Contents/MacOS/Mote" 2>/dev/null || true
rm -rf "$HOME/Applications/Mote.app" "/Applications/Mote.app" 2>/dev/null || true
# And the separate Floatnote app before it.
for old in dev.floatnote.mac dev.agentum.floatnote; do
    launchctl bootout "gui/$uid/$old" 2>/dev/null || true
    rm -f "$HOME/Library/LaunchAgents/$old.plist"
done
pkill -f "Floatnote.app/Contents/MacOS/Floatnote" 2>/dev/null || true
pkill -f "Agentum Floatnote.app/Contents/MacOS" 2>/dev/null || true

launchctl bootout "gui/$uid/dev.agentum.notes" 2>/dev/null || true
pkill -f "Agentum Notes.app/Contents/MacOS/AgentumNotes" 2>/dev/null || true

DEST="$HOME/Applications/Agentum Notes.app"
mkdir -p "$HOME/Applications"
rm -rf "$DEST"
cp -R "$ROOT/Agentum Notes.app" "$DEST"
xattr -dr com.apple.quarantine "$DEST" 2>/dev/null || true

PLIST="$HOME/Library/LaunchAgents/dev.agentum.notes.plist"
mkdir -p "$(dirname "$PLIST")"
cat > "$PLIST" <<PLISTEOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.agentum.notes</string>
    <key>ProgramArguments</key>
    <array>
        <string>$DEST/Contents/MacOS/AgentumNotes</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><false/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
PLISTEOF

sleep 1
launchctl bootstrap "gui/$uid" "$PLIST"
# The login item started it hidden; once it is up, opening the app reopens it, which shows Notes.
for _ in 1 2 3 4 5 6 7 8 9 10; do
    pgrep -f "Agentum Notes.app/Contents/MacOS/AgentumNotes" >/dev/null && break
    sleep 0.5
done
sleep 1
open "$DEST"

echo "installed $DEST (the Notes window is open; the login item starts it without a window)"
echo "quick note: Cmd+Shift+'"
