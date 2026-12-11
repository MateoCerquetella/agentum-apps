# Agentum apps

Companion apps for [Agentum](https://github.com/MateoCerquetella/agentum), installed on your Mac or
Linux computer and synced into your Agentum hub. They are optional: the core Agentum repo does not
include them. Agentum shows them on its **Plugins** page, with the install command for each.

| App | What it does | How it syncs into Agentum |
| --- | --- | --- |
| [Agentum Notes](apps/notes) | Agentum's Notes app, native on macOS and Linux, with a floating Quick Note on a global shortcut | Notes through the hub's device API; offline first |
| [Floatnote](apps/floatnote) | The previous Tauri Floatnote app (still available) | Notes through the hub's device API (Syncthing optional); preferences too |
| [Eardrop](apps/eardrop) | Meeting notes that hear the call, know who said what, and stay on your computers | Through your own sync server: every computer and the hub get the notes, summaries, transcripts and audio (or by webhook) |

## Screenshots

| Agentum Notes | Eardrop |
| --- | --- |
| ![Agentum Notes: the Quick Note floating on the desktop](apps/notes/docs/screenshot.png) | ![Eardrop: a meeting note with its summary and action items](apps/eardrop/docs/screenshots/note-wrayth.png) |

## Install

On a Mac (Apple Silicon or Intel) or an x86_64 Linux machine, paste in a terminal (fish works too):

```sh
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s notes
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh | sh -s eardrop
```

It takes the app's newest build, checks it against the release's `SHA256SUMS`, installs it
(`/Applications` on a Mac; `~/.local/bin` plus a desktop entry on Linux, no sudo) and starts it.
Run it again to update. Every change to an app on `main` publishes a release named
`<app>-<build>` ([Agentum Notes](https://github.com/MateoCerquetella/agentum-apps/releases?q=notes&expanded=true),
[Floatnote](https://github.com/MateoCerquetella/agentum-apps/releases?q=floatnote&expanded=true),
[Eardrop](https://github.com/MateoCerquetella/agentum-apps/releases?q=eardrop&expanded=true)).

Builds aren't notarized yet, so the script clears macOS's quarantine flag. Eardrop asks for
microphone and screen and system audio access the first time.

## Connect to Agentum

- **Agentum Notes:** put the hub's address and Floatnote device key in
  `~/.config/dev.agentum.floatnote/device.json` (macOS:
  `~/Library/Application Support/dev.agentum.floatnote/device.json`); see
  [Agentum Notes](apps/notes/README.md). The editor then syncs notes in about a second.
- **Floatnote:** sync `~/Documents/Notes` with the hub's notes folder through Syncthing. For synced
  preferences, add the hub's address and device key to `device.json`; see
  [Floatnote](apps/floatnote/README.md).
- **Eardrop:** run its sync server next to your hub ([apps/eardrop/server](apps/eardrop/server)).
  In Eardrop on each computer, Settings → General → Sync: the server (Agentum shows it in **Plugins →
  Meetings**), then sign up on the first computer and sign in on the others. Make a workspace and
  move your notes into it. Every computer gets the notes, summaries, transcripts and audio, and the
  hub's Meetings page shows them. Without a sync server, Eardrop can send each note to the hub by
  webhook instead (Plugins → Meetings → Connect Eardrop).

## Layout

- `apps/<app>`: each app, with its own build and packaging.
- `agentum/`: Agentum as a pinned submodule. Agentum Notes and Floatnote build against its notes core
  (`crates/floatnote-core`) and editor (`plugins/floatnote/web`), so the apps and the hub stay in step.
  Run `git submodule update --init` after cloning.
- `install.sh`: the installer for every app.
- `.github/workflows/<app>.yml`: each app's build. Mac apps are universal binaries built on the Intel
  runner.

Eardrop is based on [Humla](https://github.com/michaelwilhelmsen/humla) by Michael Mehlum Wilhelmsen.
Everything here is MIT licensed.
