#!/usr/bin/env bash
# Runs the app's sync tests (crates/cloud-sync) against a throwaway PocketBase with this folder's
# schema and hooks. Needs curl, jq, unzip and cargo. From apps/eardrop: server/test.sh
set -euo pipefail

VERSION=0.40.6
SHA256=0e1f609158ed945f809f8a02ae012aa0427129c66ebb63c1aee76f2c0309373f # linux_amd64
HERE=$(cd "$(dirname "$0")" && pwd)
PORT=${PORT:-18091}
work=$(mktemp -d)
trap 'kill "$pb" 2>/dev/null || true; rm -rf "$work"' EXIT

zip="pocketbase_${VERSION}_linux_amd64.zip"
curl -fsSL -o "$work/$zip" "https://github.com/pocketbase/pocketbase/releases/download/v${VERSION}/$zip"
echo "$SHA256  $work/$zip" | sha256sum --check --quiet
(cd "$work" && unzip -oq "$zip" pocketbase)

"$work/pocketbase" serve --http "127.0.0.1:$PORT" --dir "$work/data" \
  --migrationsDir "$HERE/pb_migrations" --hooksDir "$HERE/pb_hooks" > "$work/pb.log" 2>&1 &
pb=$!
base="http://127.0.0.1:$PORT"
for _ in $(seq 50); do curl -fs "$base/api/health" >/dev/null && break; sleep 0.2; done

pw=$(head -c 18 /dev/urandom | base64 | tr -d '/+=')
signup() {
  curl -s -o /dev/null -w '%{http_code}' -X POST "$base/api/collections/users/records" -H 'content-type: application/json' \
    -d "{\"email\":\"$1\",\"password\":\"$pw\",\"passwordConfirm\":\"$pw\",\"name\":\"t\"}"
}
[ "$(signup first@test.lan)" = 200 ] || { echo "the first sign-up should make the account"; exit 1; }
[ "$(signup second@test.lan)" = 403 ] || { echo "sign-ups should close after the first"; exit 1; }

auth=$(curl -fsS -X POST "$base/api/collections/users/auth-with-password" -H 'content-type: application/json' \
  -d "{\"identity\":\"first@test.lan\",\"password\":\"$pw\"}")
token=$(jq -r .token <<<"$auth")
user=$(jq -r .record.id <<<"$auth")
ws=$(curl -fsS -X POST "$base/api/collections/workspaces/records" -H "Authorization: Bearer $token" \
  -H 'content-type: application/json' -d "{\"name\":\"Test\",\"owner\":\"$user\",\"members\":[\"$user\"],\"admins\":[\"$user\"]}" | jq -r .id)

EARDROP_TEST_PB_URL=$base EARDROP_TEST_EMAIL=first@test.lan EARDROP_TEST_PASSWORD=$pw EARDROP_TEST_WORKSPACE=$ws \
  cargo test --locked --manifest-path "$HERE/../src-tauri/Cargo.toml" -p cloud-sync -- --nocapture 2>&1 | tee "$work/test.log"
if grep -q "skipped (set EARDROP_TEST_" "$work/test.log"; then echo "the live tests didn't run"; exit 1; fi

# What the live tests wrote is on the server.
for c in notes folders clients summary_prompts note_sessions; do
  n=$(curl -fsS "$base/api/collections/$c/records?perPage=1" -H "Authorization: Bearer $token" | jq .totalItems)
  [ "$n" -gt 0 ] || { echo "nothing synced to $c"; exit 1; }
done

# A take's audio uploads in its own form and downloads with a file token, ranges included.
s=$(curl -fsS "$base/api/collections/note_sessions/records?perPage=1" -H "Authorization: Bearer $token" | jq -r '.items[0].id')
head -c 200000 /dev/urandom > "$work/playback.opus"
f=$(curl -fsS -X PATCH "$base/api/collections/note_sessions/records/$s" -H "Authorization: Bearer $token" \
  -F "playback=@$work/playback.opus;type=audio/ogg" | jq -r .playback)
case "$f" in playback_*.opus) ;; *) echo "unexpected stored name $f"; exit 1 ;; esac
[ "$(curl -s -o /dev/null -w '%{http_code}' "$base/api/files/note_sessions/$s/$f")" = 404 ] || { echo "audio must need a token"; exit 1; }
ft=$(curl -fsS -X POST "$base/api/files/token" -H "Authorization: Bearer $token" | jq -r .token)
[ "$(curl -s -o /dev/null -w '%{http_code}' -H 'Range: bytes=0-99' "$base/api/files/note_sessions/$s/$f?token=$ft")" = 206 ]
echo "sync server: ok"
