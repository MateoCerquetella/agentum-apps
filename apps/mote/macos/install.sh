#!/bin/zsh
# Build, install into ~/Applications, and register the login item (--hidden:
# the Dock icon and the hotkey, no Notes window).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
"$ROOT/build.sh"

DEST="$HOME/Applications/Mote.app"
mkdir -p "$HOME/Applications"
rm -rf "$DEST"
cp -R "$ROOT/Mote.app" "$DEST"
xattr -dr com.apple.quarantine "$DEST" 2>/dev/null || true

PLIST="$HOME/Library/LaunchAgents/dev.agentum.mote.plist"
mkdir -p "$(dirname "$PLIST")"
cat > "$PLIST" <<PLISTEOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.agentum.mote</string>
    <key>ProgramArguments</key>
    <array>
        <string>$DEST/Contents/MacOS/Mote</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><false/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
PLISTEOF

        for old in dev.floatnote.mac dev.agentum.floatnote; do
            launchctl bootout "gui/$(id -u)/$old" 2>/dev/null || true
            rm -f "$HOME/Library/LaunchAgents/$old.plist"
        done
        pkill -f "Floatnote.app/Contents/MacOS/Floatnote" 2>/dev/null || true
        pkill -f "Agentum Floatnote.app/Contents/MacOS" 2>/dev/null || true
launchctl bootout "gui/$(id -u)/dev.agentum.mote" 2>/dev/null || true
pkill -f "Mote.app/Contents/MacOS/Mote" 2>/dev/null || true
sleep 1
launchctl bootstrap "gui/$(id -u)" "$PLIST"

echo "installed $DEST (starts at login without a window; open Mote for Notes)"
echo "floating note: Cmd+Shift+'"
