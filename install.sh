#!/bin/sh
# Install or update one of Agentum's companion apps on this Mac or Linux machine, from its newest build:
#
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s notes
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s floatnote
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s eardrop
#
# `sh -s notes` installs Agentum Notes (it was Mote; `sh -s mote` still works and installs it too).
# Works from any shell (fish included: the pipe runs it in sh). Run it again to update.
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
floatnote)
    name="Agentum Floatnote" mac_file=Agentum-Floatnote-macos-universal.dmg
    linux_file=Agentum-Floatnote-linux-x86_64.AppImage bin=agentum-floatnote scheme=agentum-floatnote
    start_args=--hidden toggle=agentum-floatnote-toggle category=Office
    ;;
eardrop)
    name="Eardrop" mac_file=Eardrop-macos-universal.dmg
    linux_file=Eardrop-linux-x86_64.AppImage bin=eardrop scheme=eardrop
    start_args='' toggle='' category=AudioVideo
    ;;
*) die "which app? sh -s notes, sh -s floatnote, or sh -s eardrop" ;;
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
say "$name: $tag"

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
        # Then the running Agentum Notes, if this is an update.
        if pgrep -f "$name.app/Contents/MacOS/AgentumNotes" >/dev/null 2>&1; then
            osascript -e "tell application \"$name\" to quit" >/dev/null 2>&1 || true
        fi
        launchctl bootout "gui/$uid/dev.agentum.notes" 2>/dev/null || true
        pkill -f "$name.app/Contents/MacOS/AgentumNotes" 2>/dev/null || true
    else
        osascript -e "tell application \"$name\" to quit" >/dev/null 2>&1 || true
    fi
    mnt="$tmp/mnt"
    mkdir "$mnt"
    hdiutil attach -nobrowse -quiet -mountpoint "$mnt" "$tmp/$mac_file" || die "couldn't open the disk image"
    dest=/Applications
    [ -w "$dest" ] || { dest=$HOME/Applications; mkdir -p "$dest"; }
    rm -rf "$dest/$name.app"
    cp -R "$mnt/$name.app" "$dest/" || { hdiutil detach -quiet "$mnt"; die "couldn't copy the app to $dest"; }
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
    open "$dest/$name.app"
    say "$name is installed in $dest and running."
    [ "$app" = floatnote ] && say "Press Cmd+Shift+' in any app."
    [ "$app" = eardrop ] && say "The first time, allow the microphone and screen and system audio recording when macOS asks."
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
        sh "$tmp/AgentumNotes/linux/install.sh" || die "couldn't install $name"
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
