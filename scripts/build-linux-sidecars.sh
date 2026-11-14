#!/usr/bin/env bash
# Build the Linux sidecars and place them where Tauri expects: the Rust
# audio-capture and speaker-diarize helpers plus the eardrop-mcp server, each
# triple-suffixed in src-tauri/binaries/.
set -euo pipefail

cd "$(dirname "$0")/.."
TRIPLE=$(rustc -Vv | sed -n 's/^host: //p')
mkdir -p src-tauri/binaries

cargo build --release --manifest-path src-tauri/Cargo.toml \
  -p eardrop-audio-capture -p eardrop-speaker-diarize

cp src-tauri/target/release/audio-capture "src-tauri/binaries/audio-capture-$TRIPLE"
cp src-tauri/target/release/speaker-diarize "src-tauri/binaries/speaker-diarize-$TRIPLE"

# tauri-build refuses to compile the app while a declared sidecar is missing,
# and eardrop-mcp is built from that same crate. A placeholder breaks the cycle;
# the trap removes it if the build fails so a zero-byte server is never bundled.
MCP="src-tauri/binaries/eardrop-mcp-$TRIPLE"
if [[ ! -f "$MCP" ]]; then
  : > "$MCP"
  trap 'rm -f "$MCP"' EXIT
fi
cargo build --release --manifest-path src-tauri/Cargo.toml --bin eardrop-mcp
cp src-tauri/target/release/eardrop-mcp "$MCP"
trap - EXIT

chmod +x src-tauri/binaries/*-"$TRIPLE"
ls -l src-tauri/binaries/*-"$TRIPLE"
