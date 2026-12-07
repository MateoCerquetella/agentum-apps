#!/bin/zsh
# Build, install into ~/Applications, and register the login item.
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
        <string>--background</string>
    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><false/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
PLISTEOF

launchctl bootout "gui/$(id -u)/dev.agentum.mote" 2>/dev/null || true
pkill -f "Mote.app/Contents/MacOS/Mote" 2>/dev/null || true
sleep 1
launchctl bootstrap "gui/$(id -u)" "$PLIST"

echo "installed $DEST"
echo "hotkey: Cmd+Shift+'"
