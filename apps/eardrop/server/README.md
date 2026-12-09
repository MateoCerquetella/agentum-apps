# Eardrop sync server

Your own server for Eardrop's sync: notes, summaries, transcripts and each take's audio go to it,
and every computer signed in to it gets them. It's [PocketBase](https://pocketbase.io) with this
folder's schema (`pb_migrations/`) and hooks (`pb_hooks/`), rebuilt from what the app's sync
(`src-tauri/crates/cloud-sync`, `src-tauri/src/commands/cloud.rs`) reads and writes.

- **One account.** The first sign-up makes it; after that sign-ups are closed and your other
  computers sign in to the same account.
- **Audio as it's kept**: the Opus mix and FLAC sources, not WAV, about 11 MB per hour of
  meeting for the 24 kbit/s mix, plus the sources when Eardrop keeps them. Downloads need a file token.
- **Workspaces.** Sync covers the notes in a workspace. Make one in Eardrop (Settings → General →
  Sync), then **Move my Personal notes here**: their takes and audio follow. New notes go to the
  workspace you're in.

## Install

On a Linux machine with systemd, as root, from this folder:

```bash
sudo ./install.sh                                   # 127.0.0.1:8091
sudo EARDROP_SYNC_BIND=172.18.0.1:8091 ./install.sh # e.g. where a Docker reverse proxy reaches it
```

Then put it behind HTTPS on a path or host of its own, with uploads and live updates unbuffered.
For nginx:

```nginx
location ^~ /eardrop/ {
  proxy_pass http://127.0.0.1:8091/;
  proxy_http_version 1.1;
  proxy_set_header Host $host;
  proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
  proxy_set_header X-Forwarded-Proto $scheme;
  proxy_buffering off;          # live updates (server-sent events)
  proxy_request_buffering off;  # audio uploads
  client_max_body_size 2g;
  proxy_read_timeout 1d;
}
```

In Eardrop: Settings → General → Sync → server `https://your-host/eardrop`, then sign up (the first time)
or sign in. The certificate must be one the computer trusts (for a private CA, add it to the
system's trust store: `sudo trust anchor ca.pem` on Arch, Keychain Access on a Mac).

## Agentum

With `AGENTUM_URL` (the hub's address) you sign in to sync with your Agentum username and password:
the hub checks them, and the account is made on the first sign-in. Sign-ups are off.

```bash
sudo AGENTUM_URL=http://192.168.88.250:7000 EARDROP_SYNC_BIND=172.18.0.1:8091 ./install.sh
```

Agentum's hub reads your meetings from this server with a superuser:

```bash
runuser -u eardrop-sync -- /opt/eardrop-sync/pocketbase superuser upsert <email> <password> --dir /var/lib/eardrop-sync
```

and in the hub's environment `AGENTUM_EARDROP_SYNC_URL`, `AGENTUM_EARDROP_SYNC_EMAIL`,
`AGENTUM_EARDROP_SYNC_PASSWORD`.

## Test

`server/test.sh` (from `apps/eardrop`) starts a throwaway server and runs the app's sync tests
against it; CI runs it on every change.
