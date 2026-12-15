#!/bin/sh
# Install or update one of Agentum's companion apps on this Mac or Linux machine, from its newest build:
#
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s notes
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s passwords
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s floatnote
#
# `sh -s notes` installs Agentum Notes (it was Mote; `sh -s mote` still works and installs it too).
# Works from any shell (fish included: the pipe runs it in sh). Run it again to update.
# Agentum Passwords (your KeePass vault in a popup) updates itself the same way, and keeps running
# the old copy (with the vault unlocked) until it's next started.
# Agentum Notes also updates itself: an hourly job (a LaunchAgent on a Mac, a systemd timer on Linux)
# runs `sh -s notes --update`, which only does something when there's a newer release, installs it
# without opening or closing anything, and the app restarts into it once none of its windows is open.
# Each change on main publishes a release per app (<app>-<build>); this takes the newest, checks every
# file against its SHA256SUMS, installs it and starts it. Nothing needs sudo.
# It doesn't use GitHub's API (60 calls an hour without a login): tags come from git's HTTP endpoint and
# files from the plain release download links.
set -eu

REPO=${AGENTUM_APPS_REPO:-${AGENTUM_PLUGINS_REPO:-MateoCerquetella/agentum-apps}}
say() { printf '%s\n' "$*"; }
die() { printf 'Agentum apps install: %s\n' "$*" >&2; exit 1; }
command -v curl >/dev/null 2>&1 || die "needs curl"

app=${1:-}
update=
[ "${2:-}" = --update ] && update=1
if [ "$app" = mote ]; then
    say "Mote is now Agentum Notes: installing that (sh -s notes)."
    app=notes
fi
case "$app" in
notes)
    name="Agentum Notes" mac_file=Agentum-Notes-macos-universal.dmg
    linux_file=Agentum-Notes-linux-x86_64.tar.gz bin=agentum-notes scheme=''
    start_args=--hidden toggle=agentum-notes-toggle category=Utility
    ;;
passwords)
    name="Agentum Passwords" mac_file=Agentum-Passwords-macos-universal.dmg
    linux_file=Agentum-Passwords-linux-x86_64.tar.gz bin=agentum-passwords scheme=''
    start_args=--hidden toggle='' category=Utility
    ;;
floatnote)
    name="Agentum Floatnote" mac_file=Agentum-Floatnote-macos-universal.dmg
    linux_file=Agentum-Floatnote-linux-x86_64.AppImage bin=agentum-floatnote scheme=agentum-floatnote
    start_args=--hidden toggle=agentum-floatnote-toggle category=Office
    ;;
eardrop)
    # The Eardrop app is gone: meetings live in Agentum, recorded by a small recorder.
    say "Eardrop isn't an app anymore. Meetings live in Agentum, recorded by a small recorder that comes"
    say "with it: Agentum → Settings → Integrations → Meetings recorder has the commands to install it."
    exit 0
    ;;
*) die "which app? sh -s notes, sh -s passwords, or sh -s floatnote" ;;
esac

tmp=$(mktemp -d "${TMPDIR:-/tmp}/agentum-apps.XXXXXX")
trap 'rm -rf "$tmp"' EXIT INT TERM

get() { curl -fsSL "$@"; }

# Every <app>-<build> tag, newest first; the first one with a published SHA256SUMS is the newest release.
get "https://github.com/$REPO.git/info/refs?service=git-upload-pack" >"$tmp/refs" ||
    die "couldn't reach GitHub"
tag=
for build in $(tr -d '\000' <"$tmp/refs" | grep -o "refs/tags/$app-[0-9][0-9]*" | sed "s|.*/$app-||" | sort -run); do
    if get "https://github.com/$REPO/releases/download/$app-$build/SHA256SUMS" -o "$tmp/SHA256SUMS" 2>/dev/null; then
        tag=$app-$build
        break
    fi
done
[ -n "$tag" ] || die "no $app release yet"
if [ -n "$update" ]; then
    case "$app" in notes | passwords) ;; *) die "--update is for Agentum Notes and Agentum Passwords" ;; esac
    installed=
    case "$(uname -s)" in
    Darwin)
        for d in /Applications "$HOME/Applications"; do
            [ -d "$d/$name.app" ] && { installed="$d/$name.app/Contents/Resources/release"; break; }
        done
        ;;
    *) [ -d "$HOME/.local/share/$bin" ] && installed="$HOME/.local/share/$bin/release" ;;
    esac
    # Removed by hand: leave it removed. Already the newest: nothing to say (this runs every hour).
    [ -n "$installed" ] || exit 0
    [ "$(cat "$installed" 2>/dev/null)" = "$tag" ] && exit 0
    say "$(date '+%Y-%m-%d %H:%M') updating $name to $tag"
else
    say "$name: $tag"
fi

fetch() {
    get -o "$tmp/$1" "https://github.com/$REPO/releases/download/$tag/$1" || die "couldn't download $1 from $tag"
}
verify() {
    line=$(grep "  $1\$" "$tmp/SHA256SUMS") || die "$1 isn't in SHA256SUMS"
    if command -v sha256sum >/dev/null 2>&1; then
        (cd "$tmp" && printf '%s\n' "$line" | sha256sum -c - >/dev/null) || die "$1 doesn't match its checksum"
    else
        (cd "$tmp" && printf '%s\n' "$line" | shasum -a 256 -c - >/dev/null) || die "$1 doesn't match its checksum"
    fi
}

# The login item that starts an app hidden (macOS).
mac_agent() {
    label=$1 exe=$2
    mkdir -p "$HOME/Library/LaunchAgents"
    cat >"$HOME/Library/LaunchAgents/$label.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>$label</string>
    <key>ProgramArguments</key>
    <array>
        <string>$exe</string>
        <string>$start_args</string>
    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><false/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
EOF
}
# The hourly `sh -s <app> --update` (it does nothing when this is the newest), for Agentum Passwords.
mac_updater() {
    cat >"$HOME/Library/LaunchAgents/dev.agentum.$app.update.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.agentum.$app.update</string>
    <key>ProgramArguments</key>
    <array>
        <string>/bin/sh</string>
        <string>-c</string>
        <string>curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | sh -s $app --update</string>
    </array>
    <key>StartInterval</key><integer>3600</integer>
    <key>RunAtLoad</key><false/>
    <key>ProcessType</key><string>Background</string>
    <key>StandardOutPath</key><string>$HOME/Library/Logs/$name update.log</string>
    <key>StandardErrorPath</key><string>$HOME/Library/Logs/$name update.log</string>
</dict>
</plist>
EOF
}
linux_updater() {
    systemctl --user show-environment >/dev/null 2>&1 || return 0
    units=$HOME/.config/systemd/user
    mkdir -p "$units"
    cat >"$units/$bin-update.service" <<EOF
[Unit]
Description=Update $name to its newest release

[Service]
Type=oneshot
ExecStart=/bin/sh -c 'curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | sh -s $app --update'
EOF
    cat >"$units/$bin-update.timer" <<EOF
[Unit]
Description=Check for a new $name every hour

[Timer]
OnActiveSec=15min
OnUnitActiveSec=1h
RandomizedDelaySec=5min

[Install]
WantedBy=timers.target
EOF
    systemctl --user daemon-reload >/dev/null 2>&1 || true
    if [ -n "$update" ]; then
        systemctl --user enable "$bin-update.timer" >/dev/null 2>&1 || true
    else
        systemctl --user enable --now "$bin-update.timer" >/dev/null 2>&1 || true
    fi
}

case "$(uname -s)" in
Darwin)
    # One universal app runs natively on Apple Silicon and Intel.
    case "$(uname -m)" in arm64 | x86_64) ;; *) die "no build for this Mac ($(uname -m))" ;; esac
    say "Downloading $name for macOS..."
    fetch "$mac_file"
    verify "$mac_file"
    uid=$(id -u)
    if [ "$app" = notes ]; then
        # The app was called Mote: remove that install (its login item and app) first.
        if pgrep -f "Mote.app/Contents/MacOS/Mote" >/dev/null 2>&1; then
            osascript -e 'tell application "Mote" to quit' >/dev/null 2>&1 || true
        fi
        launchctl bootout "gui/$uid/dev.agentum.mote" 2>/dev/null || true
        rm -f "$HOME/Library/LaunchAgents/dev.agentum.mote.plist"
        pkill -f "Mote.app/Contents/MacOS/Mote" 2>/dev/null || true
        rm -rf /Applications/Mote.app "$HOME/Applications/Mote.app" 2>/dev/null || true
        # And the separate Floatnote app before it.
        for old in dev.floatnote.mac dev.agentum.floatnote; do
            launchctl bootout "gui/$uid/$old" 2>/dev/null || true
            rm -f "$HOME/Library/LaunchAgents/$old.plist"
        done
        pkill -f "Floatnote.app/Contents/MacOS/Floatnote" 2>/dev/null || true
        pkill -f "Agentum Floatnote.app/Contents/MacOS" 2>/dev/null || true
        # Then the running Agentum Notes, if this is a reinstall. The background update leaves it
        # running: it restarts itself into the new copy once no window is open.
        if [ -z "$update" ]; then
            if pgrep -f "$name.app/Contents/MacOS/AgentumNotes" >/dev/null 2>&1; then
                osascript -e "tell application \"$name\" to quit" >/dev/null 2>&1 || true
            fi
            launchctl bootout "gui/$uid/dev.agentum.notes" 2>/dev/null || true
            pkill -f "$name.app/Contents/MacOS/AgentumNotes" 2>/dev/null || true
        fi
    elif [ "$app" = passwords ]; then
        # An update leaves the running copy (and the unlocked vault) alone; it moves to the new one
        # on its own once it's locked and closed.
        if [ -z "$update" ]; then
            launchctl bootout "gui/$uid/dev.agentum.passwords" 2>/dev/null || true
            for d in /Applications "$HOME/Applications"; do
                "$d/$name.app/Contents/MacOS/$bin" --quit >/dev/null 2>&1 || true
            done
        fi
    else
        osascript -e "tell application \"$name\" to quit" >/dev/null 2>&1 || true
    fi
    mnt="$tmp/mnt"
    mkdir "$mnt"
    hdiutil attach -nobrowse -quiet -mountpoint "$mnt" "$tmp/$mac_file" || die "couldn't open the disk image"
    dest=/Applications
    [ -w "$dest" ] || { dest=$HOME/Applications; mkdir -p "$dest"; }
    # Copy next to it, then swap, so a running copy never sees a half-copied app.
    rm -rf "$dest/.$name.app.new"
    cp -R "$mnt/$name.app" "$dest/.$name.app.new" || { hdiutil detach -quiet "$mnt"; die "couldn't copy the app to $dest"; }
    rm -rf "$dest/$name.app"
    mv "$dest/.$name.app.new" "$dest/$name.app"
    hdiutil detach -quiet "$mnt" || true
    # Builds that aren't notarized: without this, macOS blocks the first launch.
    xattr -dr com.apple.quarantine "$dest/$name.app" 2>/dev/null || true
    if [ "$app" = notes ]; then
        # The login item starts it hidden at login (the Dock icon and the hotkey, no window).
        plist="$HOME/Library/LaunchAgents/dev.agentum.notes.plist"
        mkdir -p "$(dirname "$plist")"
        cat >"$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.agentum.notes</string>
    <key>ProgramArguments</key>
    <array>
        <string>$dest/$name.app/Contents/MacOS/AgentumNotes</string>
        <string>$start_args</string>
    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><false/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
EOF
        # The updater: every hour, `sh -s notes --update` (it does nothing when this is the newest).
        updater="$HOME/Library/LaunchAgents/dev.agentum.notes.update.plist"
        cat >"$updater" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.agentum.notes.update</string>
    <key>ProgramArguments</key>
    <array>
        <string>/bin/sh</string>
        <string>-c</string>
        <string>curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | sh -s notes --update</string>
    </array>
    <key>StartInterval</key><integer>3600</integer>
    <key>RunAtLoad</key><false/>
    <key>ProcessType</key><string>Background</string>
    <key>StandardOutPath</key><string>$HOME/Library/Logs/Agentum Notes update.log</string>
    <key>StandardErrorPath</key><string>$HOME/Library/Logs/Agentum Notes update.log</string>
</dict>
</plist>
EOF
        if [ -n "$update" ]; then
            # This is the updater's own run: it's loaded already, and the app restarts by itself.
            say "$name $tag is installed; it switches to it once no window is open."
            exit 0
        fi
        launchctl bootout "gui/$uid/dev.agentum.notes.update" 2>/dev/null || true
        launchctl bootstrap "gui/$uid" "$updater" || true
        launchctl bootstrap "gui/$uid" "$plist"
        # Bootstrapping starts it hidden. Once it's up, opening the app reopens it, which shows the
        # Notes window (opening any earlier could start a second copy).
        i=0
        while [ $i -lt 10 ] && ! pgrep -f "$name.app/Contents/MacOS/AgentumNotes" >/dev/null 2>&1; do
            sleep 0.5
            i=$((i + 1))
        done
        sleep 1
        open "$dest/$name.app"
        say "$name is installed in $dest. The Notes window is open; Cmd+Shift+' is the quick note."
        exit 0
    fi
    if [ "$app" = passwords ]; then
        mac_agent dev.agentum.passwords "$dest/$name.app/Contents/MacOS/$bin"
        mac_updater
        if [ -n "$update" ]; then
            say "$name $tag is installed; it moves to it once it's locked and closed."
            exit 0
        fi
        launchctl bootout "gui/$uid/dev.agentum.passwords.update" 2>/dev/null || true
        launchctl bootstrap "gui/$uid" "$HOME/Library/LaunchAgents/dev.agentum.passwords.update.plist" || true
        launchctl bootstrap "gui/$uid" "$HOME/Library/LaunchAgents/dev.agentum.passwords.plist"
        say "$name is installed in $dest and running. Cmd+Shift+\\ opens it."
        exit 0
    fi
    open "$dest/$name.app"
    say "$name is installed in $dest and running."
    [ "$app" = floatnote ] && say "Press Cmd+Shift+' in any app."
    ;;
Linux)
    if [ "$app" = notes ]; then
        [ "$(uname -m)" = x86_64 ] || die "built for x86_64 Linux only so far (this is $(uname -m))"
        say "Downloading $name for Linux..."
        fetch "$linux_file"
        verify "$linux_file"
        tar -xzf "$tmp/$linux_file" -C "$tmp" || die "couldn't unpack $linux_file"
        bindir=$HOME/.local/bin
        apps=${XDG_DATA_HOME:-$HOME/.local/share}/applications
        has_systemd=
        systemctl --user show-environment >/dev/null 2>&1 && has_systemd=1
        # The app was called Mote: remove that install first.
        [ -n "$has_systemd" ] && { systemctl --user disable --now mote.service >/dev/null 2>&1 || true; }
        pkill -f "from mote.app import" >/dev/null 2>&1 || true
        rm -rf "$HOME/.local/share/mote"
        rm -f "$bindir/mote" "$bindir/mote-toggle" "$apps/mote.desktop" \
            "$HOME/.config/systemd/user/mote.service" "$HOME/.config/autostart/mote.desktop"
        # And the separate Floatnote app before it.
        pkill -f "$bindir/agentum-floatnote.AppImage" >/dev/null 2>&1 || true
        rm -f "$bindir/agentum-floatnote" "$bindir/agentum-floatnote.AppImage" "$bindir/agentum-floatnote-toggle" \
            "$apps/agentum-floatnote.desktop" "$HOME/.config/autostart/Agentum Floatnote.desktop"
        AGENTUM_NOTES_UPDATE=$update sh "$tmp/AgentumNotes/linux/install.sh" || die "couldn't install $name"
        if [ -n "$has_systemd" ]; then
            # The updater: every hour, `sh -s notes --update` (it does nothing when this is the newest).
            units=$HOME/.config/systemd/user
            mkdir -p "$units"
            cat >"$units/agentum-notes-update.service" <<EOF
[Unit]
Description=Update Agentum Notes to its newest release

[Service]
Type=oneshot
ExecStart=/bin/sh -c 'curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | sh -s notes --update'
EOF
            cat >"$units/agentum-notes-update.timer" <<EOF
[Unit]
Description=Check for a new Agentum Notes every hour

[Timer]
OnActiveSec=15min
OnUnitActiveSec=1h
RandomizedDelaySec=5min

[Install]
WantedBy=timers.target
EOF
            systemctl --user daemon-reload >/dev/null 2>&1 || true
            if [ -n "$update" ]; then
                systemctl --user enable agentum-notes-update.timer >/dev/null 2>&1 || true
            else
                systemctl --user enable --now agentum-notes-update.timer >/dev/null 2>&1 || true
            fi
        fi
        if [ -n "$update" ]; then
            say "$name $tag is installed; it switches to it once no window is open."
            exit 0
        fi
        if [ -n "$has_systemd" ]; then
            systemctl --user start agentum-notes.service >/dev/null 2>&1 || true
            # Wait for it to be up, so the Notes window opens in it rather than in a second copy.
            i=0
            while [ $i -lt 20 ] && command -v gdbus >/dev/null 2>&1 &&
                ! gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
                    --method org.freedesktop.DBus.NameHasOwner dev.agentum.notes 2>/dev/null | grep -q true; do
                sleep 0.5
                i=$((i + 1))
            done
        fi
        (nohup "$bindir/agentum-notes" --notes >/dev/null 2>&1 &) || true
        say "$name is installed and the Notes window is open (Agentum Notes in your launcher)."
        if [ -n "${WAYLAND_DISPLAY:-}" ]; then
            say "For the quick note, your compositor owns the shortcut. For Hyprland, add:"
            say "  hl.bind(\"CTRL + SHIFT + apostrophe\", hl.dsp.exec_cmd(\"$bindir/$toggle\"))"
            say "and float it with a window rule matching class ^agentum-notes\$ and title ^Quick Note\$."
        else
            say "For the quick note, bind $bindir/$toggle to Ctrl+Shift+' in your desktop's shortcuts."
        fi
        case ":$PATH:" in *":$bindir:"*) ;; *) say "Add $bindir to your PATH to run $bin from a terminal." ;; esac
        exit 0
    fi
    if [ "$app" = passwords ]; then
        [ "$(uname -m)" = x86_64 ] || die "built for x86_64 Linux only so far (this is $(uname -m))"
        say "Downloading $name for Linux..."
        fetch "$linux_file"
        verify "$linux_file"
        tar -xzf "$tmp/$linux_file" -C "$tmp" || die "couldn't unpack $linux_file"
        AGENTUM_PASSWORDS_UPDATE=$update sh "$tmp/AgentumPasswords/linux/install.sh" >/dev/null || die "couldn't install $name"
        linux_updater
        if [ -n "$update" ]; then
            say "$name $tag is installed; the running copy moves to it when it's next started."
            exit 0
        fi
        bindir=$HOME/.local/bin
        say "$name is installed. $bindir/$bin opens and closes it: bind that to a key."
        if [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]; then
            say "For Hyprland, add:"
            say "  hl.bind(\"CTRL + SHIFT + backslash\", hl.dsp.exec_cmd(\"$bindir/$bin\"))"
            say "  hl.bind(\"CTRL + SHIFT + bar\", hl.dsp.exec_cmd(\"$bindir/$bin\"))"
            say "  hl.window_rule({ match = { class = \"^agentum-passwords\$\" }, float = true, center = true, pin = true })"
        fi
        exit 0
    fi
    [ "$(uname -m)" = x86_64 ] || die "built for x86_64 Linux only so far (this is $(uname -m))"
    bindir=$HOME/.local/bin
    apps=${XDG_DATA_HOME:-$HOME/.local/share}/applications
    mkdir -p "$bindir" "$apps"
    say "Downloading $name for Linux..."
    fetch "$linux_file"
    verify "$linux_file"
    pkill -f "$bindir/$bin.AppImage" >/dev/null 2>&1 || true
    install -m755 "$tmp/$linux_file" "$bindir/$bin.AppImage"
    # Without FUSE 2 an AppImage can't mount itself; it then runs extracted.
    fuse=
    if ! { /sbin/ldconfig -p 2>/dev/null || ldconfig -p 2>/dev/null; } | grep -q 'libfuse\.so\.2'; then
        fuse='export APPIMAGE_EXTRACT_AND_RUN=1'
    fi
    cat >"$bindir/$bin" <<EOF
#!/bin/sh
$fuse
exec "$bindir/$bin.AppImage" "\$@"
EOF
    chmod 755 "$bindir/$bin"
    if [ -n "$toggle" ]; then
        fetch "$toggle"
        verify "$toggle"
        sed "s|\"\${1:-$bin}\"|\"\${1:-$bindir/$bin}\"|" "$tmp/$toggle" >"$bindir/$toggle"
        chmod 755 "$bindir/$toggle"
    fi
    cat >"$apps/$bin.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$name
Exec=$bindir/$bin %u
Categories=$category;
Terminal=false
MimeType=x-scheme-handler/$scheme;
EOF
    xdg-mime default "$bin.desktop" "x-scheme-handler/$scheme" >/dev/null 2>&1 || true
    update-desktop-database "$apps" >/dev/null 2>&1 || true
    # shellcheck disable=SC2086 # start_args is empty or one flag
    (nohup "$bindir/$bin" $start_args >/dev/null 2>&1 &)
    say "$name is installed in $bindir and running."
    if [ "$app" = floatnote ]; then
        if [ -n "${WAYLAND_DISPLAY:-}" ]; then
            say "On Wayland your compositor owns the shortcut. For Hyprland, add:"
            say "  hl.bind(\"CTRL + SHIFT + apostrophe\", hl.dsp.exec_cmd(\"$bindir/$toggle\"))"
        else
            say "Press Ctrl+Shift+' in any app."
        fi
    fi
    case ":$PATH:" in *":$bindir:"*) ;; *) say "Add $bindir to your PATH to run $bin from a terminal." ;; esac
    ;;
*)
    die "these apps run on macOS and Linux"
    ;;
esac
