#!/usr/bin/env bash
# Installs (or updates) Eardrop's sync server on a Linux machine with systemd: PocketBase plus this
# folder's schema and hooks, as the service eardrop-sync. Run as root from this folder:
#
#   sudo ./install.sh                      # listens on 127.0.0.1:8091
#   sudo EARDROP_SYNC_BIND=172.18.0.1:8091 ./install.sh
#   sudo AGENTUM_URL=http://192.168.88.250:7000 ./install.sh   # sign in with your Agentum account
#
# Data stays in /var/lib/eardrop-sync (back it up). Put it behind HTTPS (see README.md).
# A superuser (for the admin UI, or for Agentum reading your meetings):
#   runuser -u eardrop-sync -- /opt/eardrop-sync/pocketbase superuser upsert <email> <password> --dir /var/lib/eardrop-sync
set -euo pipefail

VERSION=0.40.6
declare -A SHA256=(
  [amd64]=0e1f609158ed945f809f8a02ae012aa0427129c66ebb63c1aee76f2c0309373f
  [arm64]=d22c66ceb67ca92b7d767f36d826e848a276bcfa3c197ead20bf87c42208984f
)
BIND=${EARDROP_SYNC_BIND:-127.0.0.1:8091}
AGENTUM_URL=${AGENTUM_URL:-}
HERE=$(cd "$(dirname "$0")" && pwd)
OPT=/opt/eardrop-sync

[ "$(id -u)" = 0 ] || { echo "run as root" >&2; exit 1; }
case "$(uname -m)" in
  x86_64) arch=amd64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) echo "unsupported machine $(uname -m)" >&2; exit 1 ;;
esac

id eardrop-sync >/dev/null 2>&1 || useradd --system --home-dir /var/lib/eardrop-sync --shell /usr/sbin/nologin eardrop-sync
mkdir -p "$OPT"
if [ "$("$OPT/pocketbase" --version 2>/dev/null | awk '{print $3}')" != "$VERSION" ]; then
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  zip="pocketbase_${VERSION}_linux_${arch}.zip"
  curl -fsSL -o "$tmp/$zip" "https://github.com/pocketbase/pocketbase/releases/download/v${VERSION}/$zip"
  echo "${SHA256[$arch]}  $tmp/$zip" | sha256sum --check --quiet
  (cd "$tmp" && unzip -oq "$zip" pocketbase)
  install -m 755 "$tmp/pocketbase" "$OPT/pocketbase.new"
  mv "$OPT/pocketbase.new" "$OPT/pocketbase"
fi
rm -rf "$OPT/pb_migrations" "$OPT/pb_hooks"
cp -r "$HERE/pb_migrations" "$HERE/pb_hooks" "$OPT/"

cat > /etc/systemd/system/eardrop-sync.service <<EOF
[Unit]
Description=Eardrop sync server (PocketBase)
# A bind address on a Docker bridge (172.18.0.1 for NPM) exists only once Docker is up: start
# after it, and keep retrying instead of giving up after a few tries at boot.
After=network-online.target docker.service
Wants=network-online.target
StartLimitIntervalSec=0

[Service]
User=eardrop-sync
Group=eardrop-sync
${AGENTUM_URL:+Environment=AGENTUM_URL=$AGENTUM_URL}
StateDirectory=eardrop-sync
StateDirectoryMode=0700
ExecStart=$OPT/pocketbase serve --http $BIND --dir /var/lib/eardrop-sync --migrationsDir $OPT/pb_migrations --hooksDir $OPT/pb_hooks
Restart=always
RestartSec=5
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes

[Install]
WantedBy=multi-user.target
EOF
systemctl daemon-reload
systemctl enable --now eardrop-sync
systemctl restart eardrop-sync
sleep 2
curl -fsS "http://$BIND/api/health" && echo
echo "eardrop-sync $VERSION on $BIND"
