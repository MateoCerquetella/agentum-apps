# Agentum Notes

![Agentum Notes: the Quick Note floating on the desktop](docs/screenshot.png)

Agentum's Notes app for the Mac and Linux: a Notes window laid out like Apple
Notes (the list, and the note as rich text), and a floating quick note on a
global shortcut (the Quick Note) as the extra. It is the native counterpart of **Notes** in
Agentum: the same editor, the same plain `.md` files in `~/Documents/Notes`,
and the same hub sync.

- **macOS:** the Notes app for the Mac, built with Swift and WKWebView. It has
  a Dock icon and a Notes window: a list of notes and a rich-text editor over
  the same files. **Cmd+Shift+'** shows or hides the floating Quick Note, and a
  note can be floated from the Notes window. The installer opens the Notes
  window; the login item starts the app without it, so click the Dock icon or
  press Cmd+0 to open Notes.
- **Linux:** a GTK/WebKit Notes app (**Agentum Notes** in your launcher) with
  the Quick Note as the extra. `agentum-notes --notes` opens the Notes window,
  and `agentum-notes` toggles the Quick Note; bind that in your compositor
  (Ctrl+Shift+' on X11, an `agentum-notes-toggle` command on Hyprland). The
  launcher's **Quick Note** action runs `agentum-notes` too. Closing either
  window only hides it.

Notes sync through Agentum's device API when `device.json` has a `hub` object.
To connect, copy the connection code from Agentum (**Plugins → Agentum Notes**),
press **Sync** in Agentum Notes and paste it in **Connect to Agentum**: the app
checks it against the hub, saves `device.json` (with the hub's CA) and restarts.
The Markdown files stay the working copy; an edit reaches the other computer in
about a second, offline edits queue, and a note changed on both sides keeps the
older draft as its own `… conflict …` note. The **Sync** button at the top of
the Notes list syncs now (every note both ways, and Agentum's theme) and says
why when it can't. Without a hub, point Syncthing at the same folder.

**Open desktop app** on Agentum's Quick note page opens the Quick Note here (the
app handles `agentum-notes://open` links) and tells the page it opened, when the
app is connected to that Agentum.

Notes can be locked with the notes password, as in Apple Notes (the padlock in
the editor's toolbar). The note is encrypted in its `.md` file, and only the
title stays readable. On a Mac with Touch ID, the app keeps the password in the
Keychain and opens locked notes with a fingerprint (the bridge's `biometry`,
`secretGet`, `secretSet` and `secretClear` commands). On Linux and in Agentum,
it asks for the password. Agentum's docs/FLOATNOTE.md has the details.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s notes
```

It replaces an earlier install under the old name, Mote (`sh -s mote` still
works), and opens the Notes window.

After that it updates itself. Every hour a background job (a LaunchAgent on a
Mac, the `agentum-notes-update.timer` systemd unit on Linux) runs
`sh -s notes --update`, which does nothing unless there is a newer release. A new
release is installed without closing anything, and the app restarts into it once
none of its windows is open. To update now, press **Check for Updates** under the
notes list, then **Restart to Update**. The Mac log is `~/Library/Logs/Agentum Notes update.log`;
on Linux, `journalctl --user -u agentum-notes-update`.

From this checkout:

```sh
./build.sh                 # the shared web bundle from the Agentum submodule
macos/install.sh           # a Mac: ~/Applications/Agentum Notes.app + login item
linux/install.sh           # Linux: ~/.local/share/agentum-notes + systemd user unit
```

On Linux, install `python-gobject`, `gtk3` and `webkit2gtk-4.1` first. On Arch
they are `python-gobject gtk3 webkit2gtk-4.1`.

On Hyprland, float the Quick Note with a window rule. Both windows have the
class `agentum-notes`; the Quick Note's title is `Quick Note` and the Notes
window's is `Notes`, so match the title too or the rule floats the Notes window
as well:

```lua
hl.window_rule({
    match = { class = "^agentum-notes$", title = "^Quick Note$" },
    float = true,
    center = true,
    no_anim = true,
})
hl.bind("CTRL + SHIFT + apostrophe", hl.dsp.exec_cmd("agentum-notes-toggle"))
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

The app keeps its own state (the Quick Note's place and size, the sync journal)
in `~/Library/Application Support/dev.agentum.notes` on a Mac and
`~/.local/state/agentum-notes` on Linux. On first run it copies these over from
Mote's old locations.

## Layout

- `web/` — the editor bundle, built from `agentum/plugins/floatnote/web`.
- `macos/` — the Swift/WKWebView host and its installer.
- `linux/` — the Python/GTK/WebKit host, systemd unit and installer.
- `build.sh` — builds `web/` for both.
