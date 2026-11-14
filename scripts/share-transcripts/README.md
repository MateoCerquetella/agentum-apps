# Share transcripts

A read-only export of Eardrop's library, served from the machine that records.
It is two small scripts and a Cloudflare quick tunnel; nothing is uploaded to
a third-party store.

## How it works

- `export.py` reads `~/.local/share/so.eardrop.app/notes.sqlite` and writes one
  Markdown and one HTML file per note to `~/Eardrop/transcripts`, plus an
  `index.html` in the Wrayth style.
- `serve.py` serves that folder on `127.0.0.1:8787` behind HTTP basic auth. The
  credentials are generated once into `~/.config/eardrop/share.json` (0600).
- `cloudflared` publishes the loopback server as an HTTPS URL. Tailscale or any
  other tunnel works the same way if you prefer a private network.

## Run it

```bash
install -m 755 scripts/share-transcripts/export.py ~/.local/bin/eardrop-export
install -m 755 scripts/share-transcripts/serve.py ~/.local/bin/eardrop-serve
install -m 755 scripts/share-transcripts/share-url ~/.local/bin/eardrop-share-url

~/.local/bin/eardrop-export
~/.local/bin/eardrop-serve &
cloudflared tunnel --url http://127.0.0.1:8787 --no-autoupdate
```

`eardrop-share-url` prints the current URL and credentials.

The timer and services in `systemd/` keep the export fresh, the server up and
the tunnel reconnecting:

```bash
mkdir -p ~/.config/systemd/user
cp scripts/share-transcripts/systemd/* ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now eardrop-export.timer eardrop-share.service eardrop-tunnel.service
```

## iCloud

The export folder is ordinary files. On a Mac, sync `~/Eardrop/transcripts`
into `~/Library/Mobile Documents/com~apple~CloudDocs/Eardrop` with Syncthing,
rsync or a small launchd job; iCloud Drive then carries it to the other Apple
devices. Linux cannot write iCloud Drive directly, which is why the folder is
the seam.

## Security

A Cloudflare quick tunnel is public: the URL is unguessable but anyone who has
it and the password can read the transcripts. Use a named tunnel, Tailscale
Serve or a LAN-only bind when the transcripts are more sensitive. The folder
is read-only and contains no audio.
