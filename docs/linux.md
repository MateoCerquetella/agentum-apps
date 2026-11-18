# Eardrop on Linux

This branch is a Linux port of the capture pipeline. The frontend (Rust,
`ui/`) and the recording flow are shared with macOS; what differs is the platform layer behind
them.

## Build

System packages (Arch names): `webkit2gtk-4.1`, `gtk3`,
`libappindicator`, `librsvg`, `pkgconf`, `gcc`, `make`, and
`gst-plugins-base` plus `gst-plugins-good`: WebKitGTK plays recordings through
GStreamer, and without them the player stays silent. `whisper-rs` builds
whisper.cpp with CMake, and CMake is not part of the base image used here:

```bash
uv tool install cmake        # or install cmake with the system package manager
```

```bash
scripts/ui-tools.sh
(cd ui && PATH="$PWD/.tools:$PATH" trunk build --release)
scripts/build-linux-sidecars.sh
cargo build --release --manifest-path src-tauri/Cargo.toml \
  --features custom-protocol --bin eardrop
```

### GPU transcription

On the CPU every chunk costs a full 30 s Whisper window (about 14 s for
`large-v3-turbo` on a Ryzen 7 3700X), so the live transcript falls behind the
meeting. Build with Vulkan to run Whisper on the GPU; it needs the Vulkan
headers, the loader and `glslc` (Arch: `vulkan-headers`, `vulkan-icd-loader`,
`shaderc`), found through `VULKAN_SDK`:

```bash
VULKAN_SDK=/usr cargo build --release --manifest-path src-tauri/Cargo.toml \
  --features custom-protocol,vulkan --bin eardrop
```

Whisper and the local LLM take turns on the GPU. A recording asks Ollama to
unload the local LLM's model first, Whisper checks for free VRAM before it
loads (a failed Vulkan allocation would abort the app) and uses the CPU when
there is still no room, and Whisper is unloaded once the live transcript is
done, so the LLM has the memory back for the title and summary.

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
Silence is measured against the stream's own background (the quietest buffer of
the last 3 s), because a desktop mic's hiss sits above the macOS sidecar's
fixed threshold. Chunks without voice are deleted. `HUM_AUDIO_MIC` and
`HUM_AUDIO_SYS` override the device names for tests.

## Meeting detection

`audio-capture mic-apps` prints `{"apps": [{"id", "name"}]}`: the apps recording
from a microphone, from `pactl -f json list source-outputs`, leaving out
captures of a monitor and this sidecar's own `parec`. The macOS sidecar answers
the same command from Core Audio. `src-tauri/src/meeting.rs` polls it every 3 s
and posts "Meeting detected" (Start recording) or, during a recording, "Meeting
ended" (Stop recording). Buttons on Linux go through `notify-send` from
libnotify 0.8 or later.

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
