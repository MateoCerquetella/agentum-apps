# Agentum Passwords

Your KeePass vault (`.kdbx`) in a popup on a shortcut, the way Agentum Notes' Quick Note opens:
press the key, type a few letters, Enter, and the password is on the clipboard. Native Rust
(egui), one small binary for Linux and the Mac, in Agentum's look (Glance or Studio, light or
dark, its font). It reads and writes the same file as KeePassXC and KeePassium, so it syncs the
way your vault already does (Syncthing, say).

- **Shortcut:** `agentum-passwords` opens the popup, or closes it. On Linux your compositor owns
  the key (see Hyprland below); on a Mac the app registers **Cmd+Shift+;** (next to Notes'
  Cmd+Shift+').
- **Keys:** type to search (title first, then user name, site, group). **Enter** copies the
  password and closes. **Ctrl/Cmd+B** copies the user name, **Ctrl/Cmd+U** opens the site,
  **Tab** shows the entry, **Ctrl/Cmd+E** edits it, **Ctrl/Cmd+N** adds one (with a generated
  password; **Ctrl/Cmd+G** makes another), **Ctrl/Cmd+L** locks, **Esc** closes.
- **Fast:** the first open starts the app; it then stays in the background with the vault
  unlocked, so the next opens take about a tenth of a second. It locks itself after 30 idle
  minutes. A search from the last minute comes back, so: copy the user name, paste, press the
  shortcut, Enter for the password.
- **Safe with the clipboard:** a copied password is marked so clipboard managers (cliphist,
  clipd, KDE's) skip it, and it's cleared after 30 seconds unless you copied something else.
- **Safe with the file:** a save reads the file again first if another computer changed it,
  writes a temporary file, opens that again and checks it, copies the old vault to
  `backups/` (the newest 20), and only then replaces it. An edit keeps the old version in the
  entry's history, as KeePassXC does. 2FA codes aren't shown.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s passwords
```

On Linux it goes to `~/.local/share/agentum-passwords` (and `~/.local/bin/agentum-passwords`,
**Agentum Passwords** in your launcher). On a Mac, to `/Applications` with a login item that
starts it hidden; it has no Dock icon. Either way it updates itself every hour, and the running
copy moves to the new one when it's next started.

On Hyprland, bind it and float it:

```lua
hl.bind("CTRL + SHIFT + semicolon", hl.dsp.exec_cmd(os.getenv("HOME") .. "/.local/bin/agentum-passwords"))
hl.window_rule({
    match  = { class = "^agentum-passwords$" },
    float  = true,
    center = true,
    pin    = true,
})
```

From this checkout: `cargo build --release && linux/install.sh`, or `macos/install.sh`.

## Settings

It finds the vault in `~/sync/keepass`, `~/KeePass` or `~/Documents` (or asks where it is). To
change anything, write `~/.config/agentum-passwords/config.json` (Mac:
`~/Library/Application Support/dev.agentum.passwords/config.json`):

```json
{
  "vault": "~/sync/keepass/passwords.kdbx",
  "keyfile": "~/keys/vault.keyx",
  "theme": "glance",
  "mode": "system",
  "lock_after_minutes": 30,
  "clear_clipboard_seconds": 30,
  "hotkey": "Cmd+Shift+;"
}
```

Every key is optional. `theme` is Agentum's look (`glance` or `studio`), `mode` is `system`,
`light` or `dark`, `hotkey` is the Mac's shortcut. Backups and the recently used list are in
`~/.local/state/agentum-passwords` (Mac: the settings folder).

`agentum-passwords --lock` locks it, `--quit` stops it, `--hidden` starts it without a window.

## Layout

- `src/vault.rs`: opening, searching and saving the `.kdbx` ([keepass-rs](https://github.com/sseemayer/keepass-rs)).
- `src/app.rs`: the popup. `src/look.rs`: Agentum's colours (from `agentum/crates/agentum-web/style/looks.json`) and fonts.
- `src/shared.rs`: what outlives a window (the unlocked vault, clipboard, idle lock). `src/platform.rs`: showing and hiding.
- `examples/demo_vault.rs`: a vault of made-up entries, for trying it out and for screenshots.
- `fonts/`: JetBrains Mono and Geist (SIL Open Font License).
