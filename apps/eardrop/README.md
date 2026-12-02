# Eardrop

Meeting notes that hear the call, know who said what, and never leave your
computer. Eardrop runs on Linux and macOS.

Created by **Mateo Cerquetella**, based on [Humla](https://github.com/michaelwilhelmsen/humla) by Michael Mehlum Wilhelmsen (MIT).

It records your microphone and the call's audio as two tracks and transcribes
them on your own machine while you talk. After you stop, it works out who said
what and writes the summary with your own local model.

![A note with its summary](docs/screenshots/note-wrayth.png)

## What it does

- **Notices your calls.** When Meet, Zoom or any other app takes the microphone,
  a small prompt at the top of the screen offers to record. It can also start and
  stop recording by itself.
- **Shows the call as it happens.** A see-through box you can drag and resize
  shows the live transcript. It names the people it already knows and pins the
  action items and decisions as they come up. Hide it and it becomes a small tab
  at the bottom of the screen.
- **Knows who spoke.** Speakers are separated on the mic and the call audio
  independently. Echo from your speakers is removed so it doesn't count as a
  voice. Name someone once and Eardrop recognises them in later calls.
- **Runs locally.** Transcription uses Whisper on the CPU or a Vulkan GPU.
  Summaries, titles and chat use your own model through Ollama, or any provider
  you choose. Chat searches your notes by meaning.
- **Keeps recordings small.** The mic and call audio are stored lossless as
  FLAC, so finding speakers again gives the same answer. The mix you listen to
  is stored as Opus. An hour of a call takes about 113 MB instead of 346 MB.

![The live transcript box](docs/screenshots/live-box.png)

## Themes

Four themes in Settings → General. Wrayth is the default.

| Light | Dark |
| --- | --- |
| ![Warm, light](docs/screenshots/note-warm.png) | ![Wrayth, dark](docs/screenshots/note-wrayth.png) |
| **Warm**: cream paper, Hanken Grotesk, gold accent | **Wrayth**: near-black circuit, red signal, Chakra Petch |

Every theme has a light and a dark mode; Settings → General picks one, or
follows the system.

**macOS** looks like a native Mac app: Apple's own colours, the blue accent and
Apple's system font. That is SF Pro on a Mac; elsewhere Eardrop draws Inter, the
closest open face, since SF Pro may only ship on Apple's platforms. Light and
dark are each AppKit's own.

| macOS, light | macOS, dark |
| --- | --- |
| ![macOS, light](docs/screenshots/note-macos-light.png) | ![macOS, dark](docs/screenshots/note-macos-dark.png) |

Graphite, a fourth theme in SF Pro on white with ink-coloured controls, is also
in Settings.

![The note library in the macOS theme](docs/screenshots/notes-macos-light.png)

## Share transcripts

`scripts/share-transcripts/` exports every note to `~/Eardrop/transcripts`. It
serves them as a password-protected, read-only web page through a Cloudflare
tunnel. The same folder can be synced into iCloud Drive on a Mac. See
[scripts/share-transcripts/README.md](scripts/share-transcripts/README.md).

## Build

### Linux

Packages (Arch names): `webkit2gtk-4.1`, `gtk3`, `libappindicator`, `librsvg`,
`pkgconf`, `gcc`, `make`, plus CMake for whisper.cpp and libopus.

```bash
uv tool install cmake          # if cmake is not installed
(cd frontend && pnpm install && pnpm build)
scripts/build-linux-sidecars.sh
cargo build --release --manifest-path src-tauri/Cargo.toml \
  --features custom-protocol --bin eardrop
cp src-tauri/binaries/*-x86_64-unknown-linux-gnu src-tauri/target/release/
```

Add `vulkan` to `--features` for GPU Whisper (needs `VULKAN_SDK`). Run
`src-tauri/target/release/eardrop` with the sidecars beside it. See
[docs/linux.md](docs/linux.md) for the capture and diarization details.

### macOS

```bash
(cd frontend && pnpm install)
scripts/build-sidecar.sh
scripts/build-diarize.sh
scripts/build-mcp.sh
frontend/node_modules/.bin/tauri build
```

The macOS build uses the Swift sidecars for capture and speaker detection.
Sign it with your own Developer ID, or build it ad-hoc.

## Privacy

Notes, audio, transcripts and voice prints stay in a local SQLite database and
the app's data folder. Nothing is sent anywhere unless you pick a cloud provider
for transcription, summaries or chat. Eardrop has no account, no sync server and
no usage counters.

## License

MIT. See [LICENSE](LICENSE). Eardrop is created by Mateo Cerquetella. The
Wrayth theme is derived from Earshot's Wrayth "Circuit" profile.
