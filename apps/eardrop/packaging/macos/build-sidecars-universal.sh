#!/usr/bin/env bash
# Build Eardrop's three sidecars for a universal (Apple Silicon + Intel) app. Tauri bundles
# src-tauri/binaries/<name>-universal-apple-darwin, and tauri-build checks <name>-<triple> while
# cargo compiles each architecture, so both the universal binary and its two slices are written.
# CI uses this; scripts/build-*.sh still build host-only, Developer ID signed sidecars for local use.
# Signs ad hoc unless SIDECAR_IDENTITY names a codesigning identity in the keychain.
set -euo pipefail
cd "$(dirname "$0")/../.."

DEST=src-tauri/binaries
TRIPLES=(aarch64-apple-darwin x86_64-apple-darwin)
mkdir -p "$DEST"
IDENTITY=${SIDECAR_IDENTITY:--}

# Write a universal binary and its slices, signed (with entitlements when given).
place() { # name universal-binary [entitlements]
    local name=$1 bin=$2 ent=${3:-} out
    lipo "$bin" -verify_arch arm64 x86_64
    install -m755 "$bin" "$DEST/$name-universal-apple-darwin"
    lipo "$bin" -thin arm64 -output "$DEST/$name-aarch64-apple-darwin"
    lipo "$bin" -thin x86_64 -output "$DEST/$name-x86_64-apple-darwin"
    for out in "$DEST/$name"-{universal,aarch64,x86_64}-apple-darwin; do
        chmod 755 "$out"
        if [[ -n "$ent" ]]; then
            codesign --force --options runtime --sign "$IDENTITY" --entitlements "$ent" "$out"
        else
            codesign --force --options runtime --sign "$IDENTITY" "$out"
        fi
    done
}

for pkg in audio-capture speaker-diarize; do
    (cd "$pkg" && swift build -c release --arch arm64 --arch x86_64)
done
place audio-capture audio-capture/.build/apple/Products/Release/audio-capture src-tauri/sidecar.entitlements
place speaker-diarize speaker-diarize/.build/apple/Products/Release/speaker-diarize

# eardrop-mcp is a [[bin]] of the app's own crate, and tauri-build refuses to compile while a declared
# sidecar is missing, this one included: empty placeholders get its own build through.
placeholders=()
for triple in "${TRIPLES[@]}"; do
    f="$DEST/eardrop-mcp-$triple"
    [[ -f "$f" ]] || { : >"$f"; placeholders+=("$f"); }
done
trap 'rm -f "${placeholders[@]}"' EXIT
for triple in "${TRIPLES[@]}"; do
    cargo build --release --locked --manifest-path src-tauri/Cargo.toml --no-default-features --target "$triple" --bin eardrop-mcp
done
lipo -create -output "$DEST/eardrop-mcp.universal" \
    src-tauri/target/aarch64-apple-darwin/release/eardrop-mcp \
    src-tauri/target/x86_64-apple-darwin/release/eardrop-mcp
trap - EXIT
place eardrop-mcp "$DEST/eardrop-mcp.universal"
rm -f "$DEST/eardrop-mcp.universal"
# eardrop-mcp is also a [[bin]] of the app, and a universal `tauri build` lipos only the main
# binary, then copies every bin from target/universal-apple-darwin/release: put it there too.
mkdir -p src-tauri/target/universal-apple-darwin/release
cp "$DEST/eardrop-mcp-universal-apple-darwin" src-tauri/target/universal-apple-darwin/release/eardrop-mcp
ls -l "$DEST"
