# Agentum Passwords

Your KeePass vault (`.kdbx`) in a popup on a shortcut, the way Agentum Notes' Quick Note opens:
press the key, type a few letters, Enter, and the password is on the clipboard. Native Rust
(egui), one small binary for Linux and the Mac, in Agentum's look (its colours, light or
dark, its font). It reads and writes the same file as KeePassXC and KeePassium, so it syncs the
way your vault already does (Syncthing, say).

What it shares with Agentum Notes: the same kind of shortcut popup, **Touch ID** on a Mac,
**Agentum's look** (the one this computer has, asked from the hub Notes is connected to), and
**updates** that wait until nothing would be lost.

- **Shortcut:** `agentum-passwords` opens the popup, or closes it. On Linux your compositor owns
  the key (see Hyprland below); on a Mac the app registers **Cmd+Shift+\\** (Notes has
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
- **Sync:** when Syncthing brings a newer vault, the list reloads. When two computers changed it
  at once, Syncthing keeps a `passwords.sync-conflict-….kdbx` next to it; the app merges that
  copy in as KeePassXC's "Merge from database" does (both edits kept, the older one in the
  entry's history), through the same checked save, and moves the copy to `backups/`.
- **Touch ID (Mac):** once you've typed the master password, it's kept in your login Keychain
  and the popup asks for your fingerprint instead. After an update the Mac may want the password
  typed once more. `"touch_id": false` turns it off.
- **Locked:** the master password goes in the same field as the search, so opening it and typing
  always works; Enter unlocks, and the field is the search.
- **Agentum's look:** with Agentum Notes connected to Agentum, the popup wears this computer's
  look and font, picked in Notes or in Agentum's Settings → Appearance (it remembers the last ones
  offline). Other computers keep theirs. `theme`, `mode` and `font` in the settings win.

## Bring in from Notes

Passwords, PINs and documents written down in Agentum Notes, moved to the vault in one go:
**Ctrl/Cmd+I**, or `agentum-passwords --notes` (**Bring in from Notes** in the launcher's menu).

- It reads the notes folder on this computer, and asks for your notes password once if some are
  locked. Nothing is sent anywhere and no AI reads them.
- What it finds is a table: title, user, password, site and the rest, one row per account. It
  reads `user: …` / `clave: …` lines, tables, and `Netflix - me@x.com - …`, in English and
  Spanish. Every cell can be corrected, and **See the note** shows the original next to it.
- Ticked rows go to the vault, unticked ones stay in the note. Everything in a locked note starts
  ticked; in the others, only what looks private does. What you leave in a locked note stays there
  as plain text, and the table says so.
- **Move to the vault** saves one entry per account, and one per note for the text without one, in
  the group **From Notes**, tagged with the note's name so a search finds them by it. What the vault
  already has isn't added twice. Only after the saved vault was opened again and checked do the
  notes change: shortened, or deleted when nothing but the title is left (not into Recently
  Deleted). A note that changed meanwhile is left alone.
- `agentum-passwords --move-notes` does the same with no window, over ssh say, moving what the
  table ticks on its own: the vault's password and the notes password on stdin, a line each. It
  prints only counts (`--dry-run` changes nothing). Recently Deleted on that computer goes into
  the vault as one entry, and is then emptied.
- The notes as they were go into the vault too, as **Notes before the move**. Delete that entry
  once you've checked the rest, and empty Recently Deleted in Notes of older copies.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s passwords
```

On Linux it goes to `~/.local/share/agentum-passwords` (and `~/.local/bin/agentum-passwords`,
**Agentum Passwords** in your launcher). On a Mac, to `/Applications` with a login item that
starts it hidden; it has no Dock icon. Either way it updates itself every hour; the running copy
moves to the new one on its own once the vault is locked and the popup closed.

On Hyprland, bind it and float it:

```lua
-- Shift+\ is "bar" to Hyprland, so bind both.
for _, keys in ipairs({ "CTRL + SHIFT + backslash", "CTRL + SHIFT + bar" }) do
    hl.bind(keys, hl.dsp.exec_cmd(os.getenv("HOME") .. "/.local/bin/agentum-passwords"))
end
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
  "font": "inter",
  "lock_after_minutes": 30,
  "clear_clipboard_seconds": 30,
  "hotkey": "Cmd+Shift+\\",
  "touch_id": true
}
```

Every key is optional. `theme` is one of Agentum's looks (`glance`, `studio`, `lavender`, `ember`,
`forest`, `notes` or `paper`), `mode` is `system`, `light` or `dark`, and `font` is `geist`, `inter`, `system`,
`jetbrains` or `geist-mono` instead of the look's own; all three follow this computer's look when unset.
`hotkey` is the Mac's shortcut. Backups and the recently used list are in
`~/.local/state/agentum-passwords` (Mac: the settings folder).

`agentum-passwords --notes` opens Bring in from Notes, `--lock` locks it, `--quit` stops it, `--hidden` starts it without a window.

## Layout

- `src/vault.rs`: opening, searching and saving the `.kdbx` ([keepass-rs](https://github.com/sseemayer/keepass-rs)).
- `src/notes.rs`: Agentum Notes' files, locked ones too, read into rows. `src/bring.rs`: the table.
- `src/app.rs`: the popup. `src/look.rs`: Agentum's colours (from `agentum/crates/agentum-web/style/looks.json`) and fonts.
- `src/shared.rs`: what outlives a window (the unlocked vault, clipboard, idle lock, updates). `src/platform.rs`: showing and hiding, and Touch ID.
- `examples/demo_vault.rs`: a vault of made-up entries, for trying it out and for screenshots.
- `fonts/`: JetBrains Mono and Geist (SIL Open Font License).
