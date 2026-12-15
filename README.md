# Agentum apps

Companion apps for [Agentum](https://github.com/MateoCerquetella/agentum), installed on your Mac or
Linux computer and synced into your Agentum hub. They are optional: the core Agentum repo does not
include them. Agentum shows them on its **Plugins** page, with the install command for each.

| App | What it does | How it syncs into Agentum |
| --- | --- | --- |
| [Agentum Notes](apps/notes) | Agentum's Notes app, native on macOS and Linux, with a floating Quick Note on a global shortcut | Notes through the hub's device API; offline first |
| [Agentum Passwords](apps/passwords) | Your KeePass vault (`.kdbx`) in a popup on a shortcut, native Rust | Nothing to sync with Agentum: it reads the vault file your devices already sync |
| [Floatnote](apps/floatnote) | The previous Tauri Floatnote app (still available) | Notes through the hub's device API (Syncthing optional); preferences too |

## Screenshots

![Agentum Notes: the Quick Note floating on the desktop](apps/notes/docs/screenshot.png)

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
[Floatnote](https://github.com/MateoCerquetella/agentum-apps/releases?q=floatnote&expanded=true)).

Builds aren't notarized yet, so the script clears macOS's quarantine flag.

Meetings aren't an app here anymore: the Eardrop app was replaced by a small recorder that comes with
Agentum (`crates/eardrop` there), and the meetings themselves live in Agentum. Agentum's Settings →
Integrations → Meetings recorder has the commands to install it.

## Connect to Agentum

- **Agentum Notes:** put the hub's address and Floatnote device key in
  `~/.config/dev.agentum.floatnote/device.json` (macOS:
  `~/Library/Application Support/dev.agentum.floatnote/device.json`); see
  [Agentum Notes](apps/notes/README.md). The editor then syncs notes in about a second.
- **Floatnote:** sync `~/Documents/Notes` with the hub's notes folder through Syncthing. For synced
  preferences, add the hub's address and device key to `device.json`; see
  [Floatnote](apps/floatnote/README.md).

## Layout

- `apps/<app>`: each app, with its own build and packaging.
- `agentum/`: Agentum as a pinned submodule. Agentum Notes and Floatnote build against its notes core
  (`crates/floatnote-core`) and editor (`plugins/floatnote/web`), so the apps and the hub stay in step.
  Run `git submodule update --init` after cloning.
- `install.sh`: the installer for every app.
- `.github/workflows/<app>.yml`: each app's build. Mac apps are universal binaries built on the Intel
  runner.

Everything here is MIT licensed.
