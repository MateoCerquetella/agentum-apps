# Floatnote

A floating Markdown note on a global shortcut (**Cmd+Shift+'** on macOS, **Ctrl+Shift+'** on X11
Linux), offline first. Your notes are Markdown files in `~/Documents/Notes`. Syncthing carries them to
Agentum, which shows the same notes in its Floatnote quick panel. With a hub connection (`device.json`),
its preferences sync with Agentum too. See Agentum's
[docs/FLOATNOTE.md](https://github.com/MateoCerquetella/agentum/blob/main/docs/FLOATNOTE.md).

![Floatnote: a floating note on the desktop](docs/screenshot.png)

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/Agentum-apps/main/install.sh | sh -s floatnote
```

By hand, from the newest `floatnote-<build>` release:

- **macOS.** Open `Agentum-Floatnote-macos-universal.dmg` (Apple Silicon and Intel) and drag
  **Agentum Floatnote** into Applications. Builds aren't notarized yet: run
  `xattr -dr com.apple.quarantine "/Applications/Agentum Floatnote.app"` once. The
  [sample cask](packaging/homebrew/agentum-floatnote.rb) installs it with Homebrew after you set its
  URL and checksum.
- **Linux.** Put `Agentum-Floatnote-linux-x86_64.AppImage` somewhere stable and `chmod +x` it. Without
  FUSE 2, run it with `APPIMAGE_EXTRACT_AND_RUN=1`. For `agentum-floatnote://` links, register the
  [desktop entry](packaging/aur/agentum-floatnote.desktop) with its `Exec` set to the AppImage, then
  `xdg-mime default agentum-floatnote.desktop x-scheme-handler/agentum-floatnote`.
- **Arch.** `sudo pacman -U agentum-floatnote-x86_64.pkg.tar.zst` (the [AUR recipe](packaging/aur/PKGBUILD)
  packages the CI AppImage).

On Hyprland the compositor owns global shortcuts: bind `agentum-floatnote-toggle`, which sends the
shortcut to the running app over the session bus and starts it if it isn't running.

## Build

The notes core and the editor come from the pinned Agentum submodule:

```sh
git submodule update --init
cd apps/floatnote
bunx --package @tauri-apps/cli@2.13.0 tauri build --bundles dmg       # or appimage on Linux
```

`packaging/macos/measure.sh` times the shortcut and idle CPU on a Mac; `packaging/macos/smoke.sh`
checks a packaged DMG opens an offline note (CI runs it).
