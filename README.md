# Agentum apps

Companion apps for [Agentum](https://github.com/MateoCerquetella/agentum), installed on your Mac or
Linux computer and synced into your Agentum hub. They are optional: the core Agentum repo does not
include them. Agentum shows them on its **Plugins** page, with the install command for each.

| App | What it does | How it syncs into Agentum |
| --- | --- | --- |
| [Floatnote](apps/floatnote) | A floating Markdown note on a global shortcut, offline first | Your notes folder through Syncthing; preferences through the hub's device API |
| [Eardrop](apps/eardrop) | Meeting notes that hear the call, know who said what, and stay on your computer | Each note goes to the hub's `/hooks/eardrop` once its summary is written |

## Screenshots

| Floatnote | Eardrop |
| --- | --- |
| ![Floatnote: a floating note on the desktop](apps/floatnote/docs/screenshot.png) | ![Eardrop: a meeting note with its summary and action items](apps/eardrop/docs/screenshots/note-wrayth.png) |

## Install

On a Mac (Apple Silicon or Intel) or an x86_64 Linux machine, paste in a terminal (fish works too):

```sh
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/Agentum-apps/main/install.sh | sh -s floatnote
curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/Agentum-apps/main/install.sh | sh -s eardrop
```

It takes the app's newest build, checks it against the release's `SHA256SUMS`, installs it
(`/Applications` on a Mac; `~/.local/bin` plus a desktop entry on Linux, no sudo) and starts it.
Run it again to update. Every change to an app on `main` publishes a release named
`<app>-<build>` ([Floatnote](https://github.com/MateoCerquetella/Agentum-apps/releases?q=floatnote&expanded=true),
[Eardrop](https://github.com/MateoCerquetella/Agentum-apps/releases?q=eardrop&expanded=true)).

Builds aren't notarized yet, so the script clears macOS's quarantine flag. Eardrop asks for
microphone and screen and system audio access the first time.

## Connect to Agentum

- **Floatnote:** sync `~/Documents/Notes` with the hub's notes folder through Syncthing. For synced
  preferences, add the hub's address and device key to `device.json`; see
  [Floatnote](apps/floatnote/README.md).
- **Eardrop:** in Agentum, open **Plugins → Meetings** (or Settings → Integrations) and choose
  **Connect Eardrop**. In Eardrop, open Settings → General → Integrations, turn on **Send notes to a
  webhook** and **Send each note by itself**, paste the URL and the header, and Save.

## Layout

- `apps/<app>`: each app, with its own build and packaging.
- `agentum/`: Agentum as a pinned submodule. Floatnote builds against its notes core
  (`crates/floatnote-core`) and editor (`plugins/floatnote/web`), so the app and the hub stay in step.
  Run `git submodule update --init` after cloning.
- `install.sh`: the installer for every app.
- `.github/workflows/<app>.yml`: each app's build. Mac apps are universal binaries built on the Intel
  runner.

Eardrop is based on [Humla](https://github.com/michaelwilhelmsen/humla) by Michael Mehlum Wilhelmsen.
Everything here is MIT licensed.
