#!/bin/sh
# Install or update one of Agentum's companion apps on this Mac or Linux machine, from its newest build:
#
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/Agentum-apps/main/install.sh | sh -s mote
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/Agentum-apps/main/install.sh | sh -s floatnote
#   curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/Agentum-apps/main/install.sh | sh -s eardrop
#
# Works from any shell (fish included: the pipe runs it in sh). Run it again to update.
# Each change on main publishes a release per app (<app>-<build>); this takes the newest, checks every
# file against its SHA256SUMS, installs it and starts it. Nothing needs sudo.
# It doesn't use GitHub's API (60 calls an hour without a login): tags come from git's HTTP endpoint and
# files from the plain release download links.
set -eu

REPO=${AGENTUM_APPS_REPO:-${AGENTUM_PLUGINS_REPO:-MateoCerquetella/Agentum-apps}}
say() { printf '%s\n' "$*"; }
die() { printf 'Agentum apps install: %s\n' "$*" >&2; exit 1; }
command -v curl >/dev/null 2>&1 || die "needs curl"

app=${1:-}
case "$app" in
mote)
    name="Mote" mac_file=Mote-macos-universal.dmg
    linux_file=Mote-linux-x86_64.tar.gz bin=mote scheme=agentum-mote
    start_args=--background toggle='' category=Utility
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
*) die "which app? sh -s mote, sh -s floatnote, or sh -s eardrop" ;;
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
    osascript -e "tell application \"$name\" to quit" >/dev/null 2>&1 || true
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
    if [ "$app" = mote ]; then
        plist="$HOME/Library/LaunchAgents/dev.agentum.mote.plist"
        mkdir -p "$(dirname "$plist")"
        cat >"$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>dev.agentum.mote</string>
    <key>ProgramArguments</key>
    <array>
        <string>$dest/$name.app/Contents/MacOS/Mote</string>
        <string>--background</string>
    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><false/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
EOF
        for old in dev.floatnote.mac dev.agentum.floatnote; do
            launchctl bootout "gui/$(id -u)/$old" 2>/dev/null || true
            rm -f "$HOME/Library/LaunchAgents/$old.plist"
        done
        pkill -f "Floatnote.app/Contents/MacOS/Floatnote" 2>/dev/null || true
        pkill -f "Agentum Floatnote.app/Contents/MacOS" 2>/dev/null || true
        launchctl bootout "gui/$(id -u)/dev.agentum.mote" 2>/dev/null || true
        pkill -f "$name.app/Contents/MacOS/Mote" 2>/dev/null || true
        sleep 1
        launchctl bootstrap "gui/$(id -u)" "$plist"
        say "$name is installed in $dest and running hidden."
        say "Press Cmd+Shift+' in any app."
        exit 0
    fi
    open "$dest/$name.app"
    say "$name is installed in $dest and running."
    [ "$app" = floatnote ] && say "Press Cmd+Shift+' in any app."
    [ "$app" = eardrop ] && say "The first time, allow the microphone and screen and system audio recording when macOS asks."
    ;;
Linux)
    if [ "$app" = mote ]; then
        [ "$(uname -m)" = x86_64 ] || die "built for x86_64 Linux only so far (this is $(uname -m))"
        say "Downloading $name for Linux..."
        fetch "$linux_file"
        verify "$linux_file"
        tar -xzf "$tmp/$linux_file" -C "$tmp" || die "couldn't unpack $linux_file"
        sh "$tmp/Mote/linux/install.sh" || die "couldn't install Mote"
        (nohup "$HOME/.local/bin/mote" --background >/dev/null 2>&1 &) || true
        say "$name is installed and running hidden."
        say "Press Ctrl+Shift+' (bind mote-toggle in your compositor)."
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
