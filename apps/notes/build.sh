#!/usr/bin/env bash
# Build the shared web bundle for Agentum Notes from the pinned Agentum submodule.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
AGENTUM="$ROOT/../../agentum"
WEB_SRC="$AGENTUM/plugins/floatnote/web"
OUT="${1:-$ROOT/web}"

[ -f "$WEB_SRC/build.sh" ] || { echo "Agentum Notes: missing Agentum submodule at $AGENTUM" >&2; exit 1; }
if [ ! -d "$WEB_SRC/node_modules" ]; then
    (cd "$WEB_SRC" && bun install --frozen-lockfile)
fi
rm -rf "$OUT"
mkdir -p "$OUT"
(cd "$WEB_SRC" && ./build.sh webkit "$OUT")
echo "built $OUT"
