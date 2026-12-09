# Mote

![Mote: a floating note on the desktop](docs/screenshot.png)

A floating Markdown note from Agentum, on a global shortcut. It is the native
counterpart of Agentum's quick panel: the same editor, the same plain `.md`
files in `~/Documents/Notes`, and the same hub sync.

- **macOS:** a menu-bar app built with Swift and WKWebView. **Cmd+Shift+'**
  shows or hides it. It has no Dock icon and starts hidden.
- **Linux:** a GTK/WebKit window. Running `mote` toggles it; bind that command
  in your compositor (Ctrl+Shift+' on X11, a `mote-toggle` command on Hyprland).

Notes sync through Agentum's device API when `device.json` has a `hub` object.
The Markdown files stay the working copy; an edit reaches the other computer in
about a second, offline edits queue, and a note changed on both sides keeps the
older draft as its own `… conflict …` note. Without a hub, point Syncthing at
the same folder.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s mote
```

From this checkout:

```sh
./build.sh                 # the shared web bundle from the Agentum submodule
macos/install.sh           # a Mac: ~/Applications/Mote.app + login item
linux/install.sh           # Linux: ~/.local/share/mote + systemd user unit
```

On Linux, install `python-gobject`, `gtk3` and `webkit2gtk-4.1` first. On Arch
they are `python-gobject gtk3 webkit2gtk-4.1`.

## Configure sync

The app reads the same file as Agentum's Floatnote:

- macOS: `~/Library/Application Support/dev.agentum.floatnote/device.json`
- Linux: `~/.config/dev.agentum.floatnote/device.json`

```json
{
  "notes_dir": "/absolute/path/to/Notes",
  "hub": {
    "origin": "https://dash.example.org",
    "key": "<the hub's Floatnote device key>",
    "ca": "/optional/path/to/hub-ca.pem"
  }
}
```

The key stays in the host; the web view only asks the host to make the request.
`notes_dir` is optional and defaults to `~/Documents/Notes`.

## Layout

- `web/` — the editor bundle, built from `agentum/plugins/floatnote/web`.
- `macos/` — the Swift/WKWebView host and its installer.
- `linux/` — the Python/GTK/WebKit host, systemd unit and installer.
- `build.sh` — builds `web/` for both.
