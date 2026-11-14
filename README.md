# Eardrop

Personal meeting notes that remember what was said. A private fork of
[Humla](https://github.com/michaelwilhelmsen/humla), restyled with Eardrop's
Wrayth design and ported to Linux.

Eardrop records your microphone and the meeting's system audio as two tracks,
transcribes them on-device, labels the speakers, and writes the note and summary
after you stop.

![Eardrop home](docs/screenshots/home.png)

![Speaker-labelled transcript](docs/screenshots/transcript.png)

## What is different from Humla

- **Wrayth design** — near-black circuit ground, red signal accent, Chakra Petch
  and JetBrains Mono, hairline frames, sharp controls. It is the default theme;
  Humla's warm and graphite themes are still in Settings.
- **Linux recording** — a Rust `audio-capture` sidecar uses `parec` for the
  default input and the default sink's monitor, and a Rust `speaker-diarize`
  sidecar runs sherpa-onnx. Both keep the original sidecar JSON contracts.
- **CPU Whisper** — `whisper-rs` builds without Metal and uses the machine's
  cores for live transcription.
- **Eardrop identity** — product name, bundle id `so.eardrop.app`, deep links,
  icons and window titles.

## Share transcripts

`scripts/share-transcripts/` exports every note to `~/Eardrop/transcripts` and
serves it as a password-protected read-only web page through a Cloudflare
tunnel. The same folder can be synced into iCloud Drive on a Mac. See
[scripts/share-transcripts/README.md](scripts/share-transcripts/README.md).

## Build

### Linux

Packages (Arch names): `webkit2gtk-4.1`, `gtk3`, `libappindicator`, `librsvg`,
`pkgconf`, `gcc`, `make`, plus CMake for whisper.cpp.

```bash
uv tool install cmake          # if cmake is not installed
pnpm install
pnpm build
scripts/build-linux-sidecars.sh
cargo build --release --manifest-path src-tauri/Cargo.toml \
  --features custom-protocol --bin eardrop
cp src-tauri/binaries/*-x86_64-unknown-linux-gnu src-tauri/target/release/
```

Run `src-tauri/target/release/eardrop` with the sidecars beside it. See
[docs/linux.md](docs/linux.md) for the capture and diarization details.

### macOS

```bash
pnpm install
scripts/build-sidecar.sh
scripts/build-diarize.sh
scripts/build-mcp.sh
pnpm tauri build
```

The macOS build still uses the Swift sidecars and the original recording path.
The upstream Developer ID is not included; sign with your own identity or build
ad-hoc.

## Credits

Humla is MIT-licensed and remains the source of the recording pipeline and the
React UI. Eardrop's theme is derived from Earshot's Wrayth "Circuit" profile.
