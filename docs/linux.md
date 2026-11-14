# Eardrop on Linux

This branch is a Linux port of the capture pipeline. The React frontend and
the recording flow are unchanged; what differs is the platform layer behind
them.

## Build

System packages (Arch names): `webkit2gtk-4.1`, `gtk3`,
`libappindicator`, `librsvg`, `pkgconf`, `gcc`, `make`. `whisper-rs` builds
whisper.cpp with CMake, and CMake is not part of the base image used here:

```bash
uv tool install cmake        # or install cmake with the system package manager
```

```bash
pnpm install
pnpm build
scripts/build-linux-sidecars.sh
cargo build --release --manifest-path src-tauri/Cargo.toml \
  --features custom-protocol --bin eardrop
```

`scripts/build-linux-sidecars.sh` builds the two Rust sidecars and
`eardrop-mcp`, then copies them into `src-tauri/binaries/` with the host triple
suffix Tauri expects. Copy them next to the app binary (without the suffix) or
run under `tauri dev`, which resolves them from `src-tauri/binaries/`.

## Capture

`crates/audio-capture` replaces the Swift `audio-capture` sidecar and writes the
same JSON lines the Rust reader already consumes: `chunk`, `full_recording`,
`heartbeat`, `paused`, `resumed`, `error`, `stopped`, plus the `status` /
`request-*` one-shots. Two `parec` processes capture:

- **mic** from `@DEFAULT_SOURCE@`
- **sys** from the default sink's `.monitor`

Both write 16 kHz mono 16-bit WAVs: `mic-chunk-NNNN.wav` / `mic-full.wav` and
the same for `sys`. Chunks rotate on 500 ms of silence after 1 s, or at 15 s.
Silent chunks are deleted. `HUM_AUDIO_MIC` and `HUM_AUDIO_SYS` override the
device names for tests.

## Diarization

`crates/speaker-diarize` keeps the Swift sidecar's CLI and JSON contract, so
`src-tauri/src/diarize.rs` is unchanged. The binary shells out to
sherpa-onnx in a private Python 3.12 environment under
`~/.local/share/so.eardrop.app/diarization`, because an in-process ONNX build is
out of scope for this phase.

```bash
speaker-diarize status   [--engine community1|nemotron3]
speaker-diarize download [--engine community1|nemotron3]
speaker-diarize delete   [--engine community1|nemotron3]
speaker-diarize <wav> [--num-speakers N] [--threshold T]
```

Both engine names use the same sherpa-onnx models; the engine split is
macOS-specific.

## Known limits

- `--import` (audio file replay) is not implemented; it reports an error.
- Pause/resume kills and restarts `parec`; it has not been exercised beyond a
  build.
- Notifications use the freedesktop daemon through
  `tauri-plugin-notification`. API keys use Secret Service through `keyring`;
  no Secret Service provider is required unless a cloud provider is used.
- No Linux bundle target is configured beyond `deb` in
  `src-tauri/tauri.linux.conf.json`. The binary above is what was tested.
