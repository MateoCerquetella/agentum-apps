# Mote

![Mote: a floating note on the desktop](docs/screenshot.png)

Agentum's Notes app for the Mac and Linux: a Notes window laid out like Apple
Notes (the list, and the note as rich text), and a floating quick note on a
global shortcut as the extra. It is the native counterpart of **Notes** in
Agentum: the same editor, the same plain `.md` files in `~/Documents/Notes`,
and the same hub sync.

- **macOS:** the Notes app for the Mac, built with Swift and WKWebView. It has
  a Dock icon and a Notes window: a list of notes and a rich-text editor over
  the same files. **Cmd+Shift+'** shows or hides the floating quick note, and a
  note can be floated from the Notes window. The login item starts it without
  the window; click the Dock icon or press Cmd+0 to open Notes.
- **Linux:** a GTK/WebKit Notes app (**Mote Notes** in your launcher) with the
  floating note as a quick extra. `mote --notes` opens the Notes window, and
  `mote` toggles the floating quick note; bind that in your compositor
  (Ctrl+Shift+' on X11, a `mote-toggle` command on Hyprland). The launcher's
  **Quick Note** action runs `mote` too. Closing either window only hides it.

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
macos/install.sh           # a Mac: ~/Applications/Mote.app (Notes) + login item
linux/install.sh           # Linux: ~/.local/share/mote + systemd user unit
```

On Linux, install `python-gobject`, `gtk3` and `webkit2gtk-4.1` first. On Arch
they are `python-gobject gtk3 webkit2gtk-4.1`.

On Hyprland, float the quick note with a window rule. Both windows have the
class `mote`; the quick note's title is `Mote` and the Notes window's is
`Notes`, so match the title too or the rule floats the Notes window as well:

```lua
hl.window_rule({
    match = { class = "^mote$", title = "^Mote$" },
    float = true,
    center = true,
    no_anim = true,
})
hl.bind("CTRL + SHIFT + apostrophe", hl.dsp.exec_cmd("mote-toggle"))
```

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
