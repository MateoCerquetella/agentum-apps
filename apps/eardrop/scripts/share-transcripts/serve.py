#!/usr/bin/env python3
"""Read-only HTTP server for the exported Eardrop transcripts.

Basic auth in front of a static directory. It binds to loopback; the shared
tunnel is what publishes it.
"""

from __future__ import annotations

import base64
import hmac
import json
import os
import secrets
import sys
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HOME = Path.home()
ROOT = Path(os.environ.get("EARDROP_EXPORT", HOME / "Eardrop/transcripts"))
CONF = Path(os.environ.get("EARDROP_SHARE_CONF", HOME / ".config/eardrop/share.json"))
PORT = int(os.environ.get("EARDROP_SHARE_PORT", "8787"))
USER = os.environ.get("EARDROP_SHARE_USER", "eardrop")


def credentials() -> tuple[str, str]:
    if CONF.exists():
        data = json.loads(CONF.read_text())
        return data.get("user", USER), data["password"]
    password = os.environ.get("EARDROP_SHARE_PASSWORD") or secrets.token_urlsafe(18)
    CONF.parent.mkdir(parents=True, exist_ok=True)
    CONF.write_text(json.dumps({"user": USER, "password": password}, indent=2))
    CONF.chmod(0o600)
    print(f"created {CONF} for user {USER}", file=sys.stderr)
    return USER, password


class Handler(SimpleHTTPRequestHandler):
    user = ""
    password = ""

    def _authorized(self) -> bool:
        header = self.headers.get("Authorization", "")
        if not header.startswith("Basic "):
            return False
        try:
            decoded = base64.b64decode(header[6:]).decode("utf-8")
        except Exception:
            return False
        user, _, password = decoded.partition(":")
        return hmac.compare_digest(user, self.user) and hmac.compare_digest(
            password, self.password
        )

    def do_GET(self) -> None:  # noqa: N802
        if not self._authorized():
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="Eardrop transcripts"')
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        super().do_GET()

    def do_HEAD(self) -> None:  # noqa: N802
        if not self._authorized():
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="Eardrop transcripts"')
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        super().do_HEAD()

    def log_message(self, fmt: str, *args) -> None:
        print(f"{self.address_string()} {fmt % args}", file=sys.stderr)


def main() -> int:
    if not (ROOT / "index.html").exists():
        print(f"nothing exported at {ROOT}", file=sys.stderr)
        return 1
    user, password = credentials()
    Handler.user = user
    Handler.password = password
    server = ThreadingHTTPServer(("127.0.0.1", PORT), partial(Handler, directory=ROOT))
    print(f"serving {ROOT} on http://127.0.0.1:{PORT} as {user}", file=sys.stderr)
    server.serve_forever()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
