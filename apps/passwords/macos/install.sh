#!/bin/bash
# From a checkout: build, copy to ~/Applications and start at login (hidden, on Cmd+Shift+\).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
"$ROOT/build.sh"
dest="$HOME/Applications"
mkdir -p "$dest"
"$dest/Agentum Passwords.app/Contents/MacOS/agentum-passwords" --quit 2>/dev/null || true
rm -rf "$dest/Agentum Passwords.app"
cp -R "$ROOT/Agentum Passwords.app" "$dest/"
plist="$HOME/Library/LaunchAgents/dev.agentum.passwords.plist"
mkdir -p "$(dirname "$plist")"
cat >"$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.agentum.passwords</string>
    <key>ProgramArguments</key>
    <array>
        <string>$dest/Agentum Passwords.app/Contents/MacOS/agentum-passwords</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><false/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
PLIST
uid=$(id -u)
launchctl bootout "gui/$uid/dev.agentum.passwords" 2>/dev/null || true
launchctl bootstrap "gui/$uid" "$plist"
echo "installed $dest/Agentum Passwords.app; Cmd+Shift+\\ opens it"
