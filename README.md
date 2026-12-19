# Agentum apps

Companion apps for [Agentum](https://github.com/MateoCerquetella/agentum), installed on your Mac or
Linux computer and synced into your Agentum hub. They are optional: the core Agentum repo does not
include them. Agentum shows them on its **Plugins** page, with the install command for each.

| App | What it does | How it syncs into Agentum |
| --- | --- | --- |
| [Agentum Notes](apps/notes) | Agentum's Notes app, native on macOS and Linux, with a floating Quick Note on a global shortcut | Notes through the hub's device API; offline first |
| [Agentum Passwords](apps/passwords) | Your KeePass vault (`.kdbx`) in a popup on a shortcut, native Rust | Nothing to sync with Agentum: it reads the vault file your devices already sync |

## Screenshots

![Agentum Notes: the Notes window, with the list of notes and one open](apps/notes/docs/notes.png)

<img src="apps/notes/docs/quick-note.png" alt="Agentum Notes: the Quick Note, floating on Cmd+Shift+'" width="33%"> <img src="apps/passwords/docs/screenshot.png" alt="Agentum Passwords: the vault's entries, searched as you type" width="64%">

Agentum Notes (the Notes window, and the Quick Note on Cmd+Shift+') and Agentum Passwords
(Cmd+Shift+\\), on a Mac with made-up notes and a made-up vault.

## Install

On a Mac (Apple Silicon or Intel) or an x86_64 Linux machine, paste in a terminal (fish works too):

```sh
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s notes
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s passwords
```

It takes the app's newest build, checks it against the release's `SHA256SUMS`, installs it
(`/Applications` on a Mac; `~/.local/bin` plus a desktop entry on Linux, no sudo) and starts it.
Run it again to update. Every change to an app on `main` publishes a release named
`<app>-<build>` ([Agentum Notes](https://github.com/MateoCerquetella/agentum-apps/releases?q=notes&expanded=true),
[Agentum Passwords](https://github.com/MateoCerquetella/agentum-apps/releases?q=passwords&expanded=true)).

Builds aren't notarized yet, so the script clears macOS's quarantine flag.

Floatnote isn't a separate app anymore: it's Agentum Notes' Quick Note, and `sh -s floatnote`
installs Agentum Notes (which removes the old Floatnote). Meetings aren't an app here either: the Eardrop app was replaced by a small recorder that comes with
Agentum (`crates/eardrop` there), and the meetings themselves live in Agentum. Agentum's Settings →
Integrations → Meetings recorder has the commands to install it.

## Connect to Agentum

- **Agentum Notes:** copy the connection code from Agentum (**Plugins → Agentum Notes**), press
  **Sync** in Agentum Notes and paste it in **Connect to Agentum**; see
  [Agentum Notes](apps/notes/README.md). The editor then syncs notes in about a second.
- **Agentum Passwords:** nothing to connect. It takes Agentum's look from the hub Agentum Notes is
  connected to; see [Agentum Passwords](apps/passwords/README.md).

## Layout

- `apps/<app>`: each app, with its own build and packaging.
- `agentum/`: Agentum as a pinned submodule. Agentum Notes builds its editor from it
  (`plugins/floatnote/web`) and Agentum Passwords takes Agentum's colours from it
  (`crates/agentum-web/style/looks.json`), so the apps and the hub stay in step.
  Run `git submodule update --init` after cloning.
- `install.sh`: the installer for every app.
- `.github/workflows/<app>.yml`: each app's build. Mac apps are universal binaries built on the Intel
  runner.

Everything here is MIT licensed.
