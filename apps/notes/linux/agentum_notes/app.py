"""Agentum Notes: Agentum's Notes app, with a floating Quick Note on a hotkey.

One GtkApplication owns two windows, each with a WebKit view running the shared
editor from Agentum's Floatnote plugin: the undecorated floating Quick Note
(`web/index.html`, title "Quick Note") and the Notes window (`web/notes.html`,
title "Notes"). Running `agentum-notes` toggles the Quick Note, so a compositor
keybind on `agentum-notes` is all the hotkey wiring needed;
`agentum-notes --notes` shows the Notes window.

Notes are plain Markdown files in $AGENTUM_NOTES_DIR (or the device's notes_dir),
defaulting to ~/Documents/Notes. The web bundle syncs them through the hub when
device.json has a `hub` object; the device key never reaches the web view.
"""
from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import signal
import ssl
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import Gdk, Gio, GLib, Gtk, WebKit2  # noqa: E402

APP_ID = "dev.agentum.notes"
ROOT = Path(__file__).resolve().parent.parent
WEB = ROOT / "web" / "index.html"
NOTES_WEB = ROOT / "web" / "notes.html"
FLOAT_TITLE = "Quick Note"
# The release this copy is (notes-<build>, written by CI). The updater replaces the files under a
# running app; when this file no longer matches, the app restarts itself once no window is open.
RELEASE_FILE = ROOT / "release"
NOTES_TITLE = "Notes"

# device.json is shared with Agentum's Floatnote, so it stays in its folder.
CONFIG_DIR = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "dev.agentum.floatnote"
DEVICE_FILE = CONFIG_DIR / "device.json"
try:
    DEVICE = json.loads(DEVICE_FILE.read_text())
except (OSError, ValueError):
    DEVICE = {}
HUB = DEVICE.get("hub") if isinstance(DEVICE.get("hub"), dict) else None

_default_notes = Path.home() / "Documents" / "Notes"
_notes = (os.environ.get("AGENTUM_NOTES_DIR") or os.environ.get("MOTE_DIR")
          or os.environ.get("FLOATNOTE_DIR") or DEVICE.get("notes_dir"))
NOTES_DIR = Path(_notes).expanduser() if _notes else _default_notes

STATE_DIR = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local" / "state"))
STATE_FILE = STATE_DIR / "agentum-notes" / "state.json"
LEGACY_STATE_FILE = STATE_DIR / "floatnote" / "state.json"
GEOMETRY_FILE = STATE_FILE.with_name("geometry.txt")
SYNC_FILE = STATE_FILE.with_name("sync.json")
AUTOSTART_FILE = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "autostart" / "agentum-notes.desktop"
DEBUG = bool(os.environ.get("AGENTUM_NOTES_DEBUG") or os.environ.get("FLOATNOTE_DEBUG"))

# Before the rename to Agentum Notes the app was Mote, and kept these files elsewhere.
OLD_FILES = (
    (STATE_DIR / "mote" / "state.json", STATE_FILE),
    (STATE_DIR / "mote" / "geometry.txt", GEOMETRY_FILE),
    (CONFIG_DIR / "sync-mote.json", SYNC_FILE),
)


def migrate_old_files() -> None:
    """Copy Mote's state, geometry and sync journal over, once: only when the new file is missing."""
    for old, new in OLD_FILES:
        if new.exists() or not old.exists():
            continue
        try:
            new.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(old, new)
        except OSError as error:
            print("agentum-notes: could not copy", old, error, file=sys.stderr)

_ID_RE = re.compile(r"^[A-Za-z0-9._ -]+$")


# --- storage -----------------------------------------------------------------

def _hash(md: str) -> str:
    return hashlib.sha256(md.encode("utf-8")).hexdigest()


def _path(note_id: str) -> Path:
    if not note_id or not _ID_RE.match(note_id) or note_id.startswith("."):
        raise ValueError(f"bad note id: {note_id!r}")
    return NOTES_DIR / f"{note_id}.md"


def title_of(text: str) -> str:
    for line in text.splitlines():
        line = re.sub(r"^\s*(#{1,6}\s+|[-*+]\s+(\[[ xX]\]\s+)?|\d+[.)]\s+|>\s*)", "", line).strip()
        line = re.sub(r"[*_~`]", "", line).strip()
        if line:
            return line[:120]
    return ""


def subtitle_of(text: str) -> str:
    seen = False
    for line in text.splitlines():
        if not line.strip():
            continue
        if seen:
            return title_of(line)
        seen = True
    return ""


_NOTE_CACHE: dict[str, tuple[int, int, dict]] = {}


def _entry(p: Path) -> dict | None:
    try:
        st = p.stat()
    except OSError:
        return None
    key = (st.st_mtime_ns, st.st_size)
    cached = _NOTE_CACHE.get(str(p))
    if cached and cached[0] == key[0] and cached[1] == key[1]:
        return cached[2]
    try:
        full = p.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None
    text = full[:4000]
    entry = {
        "id": p.stem,
        "title": title_of(text),
        "sub": subtitle_of(text),
        "body": text,
        "mtime": st.st_mtime,
        "hash": _hash(full),
    }
    _NOTE_CACHE[str(p)] = (key[0], key[1], entry)
    return entry


def list_notes() -> list[dict]:
    NOTES_DIR.mkdir(parents=True, exist_ok=True)
    notes = [e for p in NOTES_DIR.glob("*.md") if (e := _entry(p))]
    notes.sort(key=lambda n: n["mtime"], reverse=True)
    return notes


def read_note(note_id: str) -> dict:
    p = _path(note_id)
    if not p.exists():
        return {"id": note_id, "md": "", "mtime": 0, "hash": _hash("")}
    md = p.read_text(encoding="utf-8", errors="replace")
    return {"id": note_id, "md": md, "mtime": p.stat().st_mtime, "hash": _hash(md)}


def write_note(note_id: str, md: str, base: float | None = None) -> dict:
    p = _path(note_id)
    p.parent.mkdir(parents=True, exist_ok=True)
    if base is not None:
        current = p.stat().st_mtime if p.exists() else 0.0
        if abs(current - float(base)) > 0.000001:
            return {"conflict": read_note(note_id)}
    tmp = p.with_name(f".{p.name}.tmp")
    tmp.write_text(md, encoding="utf-8")
    os.replace(tmp, p)
    return {"mtime": p.stat().st_mtime}


def conflict_note(note_id: str, md: str) -> str:
    base = f"{note_id} conflict {time.strftime('%Y-%m-%d %H.%M.%S')}"[:190]
    copy, n = base, 2
    while _path(copy).exists():
        copy = f"{base} {n}"
        n += 1
    write_note(copy, md)
    return copy


def create_note() -> str:
    NOTES_DIR.mkdir(parents=True, exist_ok=True)
    base = time.strftime("%Y-%m-%d %H.%M.%S")
    note_id, n = base, 1
    while _path(note_id).exists():
        n += 1
        note_id = f"{base} {n}"
    _path(note_id).write_text("", encoding="utf-8")
    return note_id


DELETED_DIR = NOTES_DIR / ".deleted"
KEEP_DELETED_DAYS = 30


def delete_note(note_id: str, base: float | None = None) -> None:
    p = _path(note_id)
    if not p.exists():
        if base is not None and abs(float(base)) > 0.000001:
            raise RuntimeError("This note changed on another device.")
        return
    if base is not None and abs(p.stat().st_mtime - float(base)) > 0.000001:
        raise RuntimeError("This note changed on another device.")
    if not p.read_text(encoding="utf-8", errors="replace").strip():
        p.unlink()
        return
    DELETED_DIR.mkdir(parents=True, exist_ok=True)
    dest = DELETED_DIR / p.name
    n = 1
    while dest.exists():
        n += 1
        dest = DELETED_DIR / f"{p.stem} ({n}).md"
    os.replace(p, dest)
    os.utime(dest)


def list_deleted() -> list[dict]:
    if not DELETED_DIR.exists():
        return []
    out = []
    cutoff = time.time() - KEEP_DELETED_DAYS * 86400
    for p in DELETED_DIR.glob("*.md"):
        try:
            st = p.stat()
        except OSError:
            continue
        if st.st_mtime < cutoff:
            p.unlink(missing_ok=True)
            continue
        e = _entry(p)
        if e:
            out.append(e)
    out.sort(key=lambda n: n["mtime"], reverse=True)
    return out


def restore_note(deleted_id: str) -> str:
    if not _ID_RE.match(deleted_id) or deleted_id.startswith("."):
        raise ValueError("bad id")
    src = DELETED_DIR / f"{deleted_id}.md"
    note_id = deleted_id
    while _path(note_id).exists():
        note_id = f"{note_id} restored"
    os.replace(src, _path(note_id))
    os.utime(_path(note_id))
    return note_id


# --- connecting from the app (what the hub's setup.sh does, without a terminal) ---------------

CA_FILE = CONFIG_DIR / "hub-ca.pem"


def fetch_ca(host: str, port: int) -> str:
    """The last certificate the hub sends: a homelab's own CA (as setup.sh saves it)."""
    try:
        out = subprocess.run(
            ["openssl", "s_client", "-connect", f"{host}:{port}", "-servername", host, "-showcerts"],
            input="", capture_output=True, text=True, timeout=15,
        ).stdout
    except (OSError, subprocess.TimeoutExpired):
        return ""
    certs = re.findall(r"-----BEGIN CERTIFICATE-----.*?-----END CERTIFICATE-----", out, re.S)
    return certs[-1] + "\n" if certs else ""


def _probe(hub: dict) -> dict:
    return _hub_fetch({"method": "GET", "path": "/api/floatnote-device/look", "timeout": 10}, hub)


def connect_hub(args: dict) -> dict:
    """Checks the address and key against the hub, then saves them in device.json (keeping its
    other keys), with the hub's CA when it needs one. The old sync journal is set aside, so every
    note is matched up again."""
    raw = str(args.get("origin", "")).strip().rstrip("/")
    key = str(args.get("key", "")).strip()
    url = urllib.parse.urlsplit(raw)
    if url.scheme != "https" or not url.hostname or url.path or url.query or url.fragment or url.username:
        raise RuntimeError("That isn't an Agentum address (https://…).")
    if not re.fullmatch(r"[A-Za-z0-9_-]{32,}", key):
        raise RuntimeError("That code has no key in it: copy it again from Agentum.")
    origin = f"https://{url.netloc}"
    CONFIG_DIR.mkdir(parents=True, exist_ok=True)
    pem = fetch_ca(url.hostname, url.port or 443)
    trial = CA_FILE.with_suffix(".pem.new")
    hub: dict = {"origin": origin, "key": key}
    try:
        answer = None
        if pem:
            trial.write_text(pem)
            try:
                answer = _probe({**hub, "ca": str(trial)})
                hub["ca"] = str(CA_FILE)
            except urllib.error.URLError as error:
                # Not the CA after all (a public certificate with a partial chain): the system's.
                if not isinstance(error.reason, ssl.SSLError):
                    raise
        if answer is None:
            answer = _probe(hub)
    except (OSError, ssl.SSLError) as error:
        trial.unlink(missing_ok=True)
        raise RuntimeError(f"Couldn't reach {origin}: {getattr(error, 'reason', error)}.") from error
    status = answer.get("status")
    if status in (401, 403):
        trial.unlink(missing_ok=True)
        raise RuntimeError("Agentum refused that code. Copy it again from Agentum (Plugins → Agentum Notes).")
    if status != 200:
        trial.unlink(missing_ok=True)
        raise RuntimeError(f"Agentum answered {status}: is Agentum Notes on in its plugins?")
    if hub.get("ca"):
        os.replace(trial, CA_FILE)
        os.chmod(CA_FILE, 0o600)
    else:
        trial.unlink(missing_ok=True)
    try:
        config = json.loads(DEVICE_FILE.read_text())
        if not isinstance(config, dict):
            config = {}
    except FileNotFoundError:
        config = {}
    except (OSError, ValueError):
        shutil.copyfile(DEVICE_FILE, DEVICE_FILE.with_suffix(".json.bak"))
        config = {}
    config["hub"] = hub
    tmp = DEVICE_FILE.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(config, indent=2) + "\n")
    os.chmod(tmp, 0o600)
    os.replace(tmp, DEVICE_FILE)
    for journal in (SYNC_FILE, CONFIG_DIR / "sync-mote.json"):
        if journal.exists():
            os.replace(journal, journal.with_suffix(".json.bak"))
    return {"origin": origin}


# --- appearance --------------------------------------------------------------

WRAYTH_COLORS = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "kitty" / "wrayth-colors.conf"
_KITTY_KEYS = {
    "background": "ground", "color0": "deep", "foreground": "text", "color15": "bright",
    "inactive_tab_foreground": "dim", "color8": "mute", "color1": "accent", "color2": "signal",
    "color3": "alert", "inactive_border_color": "hair",
}
CIRCUIT = {
    "ground": "#0B0D10", "deep": "#05070A", "text": "#C9D1D9", "bright": "#E6EDF3", "dim": "#7D8894",
    "mute": "#56606B", "accent": "#FF3B45", "signal": "#4FC3C9", "alert": "#E8E03A", "hair": "#2A323C",
}


def wrayth_palette() -> dict:
    pal = dict(CIRCUIT)
    try:
        for line in WRAYTH_COLORS.read_text().splitlines():
            parts = line.split()
            if len(parts) >= 2 and parts[0] in _KITTY_KEYS and re.fullmatch(r"#[0-9A-Fa-f]{6}", parts[1]):
                pal[_KITTY_KEYS[parts[0]]] = parts[1].upper()
    except OSError:
        pass
    return pal


# --- geometry ----------------------------------------------------------------

def _hyprctl(*args: str) -> str:
    try:
        return subprocess.run(["hyprctl", *args], capture_output=True, text=True, timeout=2).stdout
    except (OSError, subprocess.SubprocessError):
        return ""


def own_client() -> dict | None:
    """The floating window's Hyprland client; the Notes window shares the pid."""
    try:
        clients = json.loads(_hyprctl("clients", "-j") or "[]")
    except ValueError:
        return None
    pid = os.getpid()
    for client in clients:
        if (client.get("pid") == pid and client.get("mapped", True)
                and client.get("title", FLOAT_TITLE) == FLOAT_TITLE):
            return client
    return None


def on_some_monitor(x: int, y: int, w: int, h: int) -> bool:
    try:
        monitors = json.loads(_hyprctl("monitors", "-j") or "[]")
    except ValueError:
        return False
    cx, cy = x + w // 2, y + h // 2
    for monitor in monitors:
        scale = monitor.get("scale") or 1
        mw, mh = int(monitor["width"] / scale), int(monitor["height"] / scale)
        if monitor["x"] <= cx < monitor["x"] + mw and monitor["y"] <= cy < monitor["y"] + mh:
            return True
    return False


def load_state() -> dict:
    for file in (STATE_FILE, LEGACY_STATE_FILE):
        try:
            return json.loads(file.read_text())
        except (OSError, ValueError):
            continue
    return {}


def save_state(state: dict) -> None:
    STATE_FILE.parent.mkdir(parents=True, exist_ok=True)
    tmp = STATE_FILE.with_suffix(".tmp")
    tmp.write_text(json.dumps(state, indent=2))
    os.replace(tmp, STATE_FILE)


def save_geometry_txt(x: int, y: int, w: int, h: int) -> None:
    GEOMETRY_FILE.parent.mkdir(parents=True, exist_ok=True)
    tmp = GEOMETRY_FILE.with_name(".geometry.tmp")
    tmp.write_text(f"{x} {y} {w} {h}")
    os.replace(tmp, GEOMETRY_FILE)


# --- autostart ---------------------------------------------------------------

def login_enabled() -> bool:
    if AUTOSTART_FILE.exists():
        return True
    try:
        result = subprocess.run(
            ["systemctl", "--user", "is-enabled", "agentum-notes.service"],
            capture_output=True, text=True, timeout=2,
        )
        return result.stdout.strip() == "enabled"
    except (OSError, subprocess.SubprocessError):
        return False


def set_login(enabled: bool) -> None:
    if not enabled:
        AUTOSTART_FILE.unlink(missing_ok=True)
        try:
            subprocess.run(["systemctl", "--user", "disable", "agentum-notes.service"],
                           capture_output=True, timeout=3)
        except (OSError, subprocess.SubprocessError):
            pass
        return
    AUTOSTART_FILE.parent.mkdir(parents=True, exist_ok=True)
    executable = Path.home() / ".local" / "bin" / "agentum-notes"
    if not executable.exists():
        executable = Path(sys.argv[0]).resolve()
    AUTOSTART_FILE.write_text(
        "[Desktop Entry]\n"
        "Type=Application\n"
        "Name=Agentum Notes\n"
        f"Exec={executable} --hidden\n"
        "X-GNOME-Autostart-enabled=true\n",
        encoding="utf-8",
    )


# --- hub ---------------------------------------------------------------------

def installed_release() -> str:
    try:
        return RELEASE_FILE.read_text(encoding="utf-8").strip()
    except OSError:
        return ""


RUNNING_RELEASE = installed_release()

# The Update button runs what the hourly updater runs (`sh -s notes --update`), now. The script is
# saved first, so a failed download is an error and not an empty script that "succeeds".
UPDATE_SCRIPT = (
    'f=$(mktemp) || exit 1; '
    'curl -fsSL https://raw.githubusercontent.com/MateoCerquetella/agentum-apps/main/install.sh -o "$f" '
    '|| { rm -f "$f"; echo "Agentum apps install: couldn\'t reach GitHub" >&2; exit 1; }; '
    'sh "$f" notes --update; s=$?; rm -f "$f"; exit $s'
)


def run_update() -> dict:
    """Install the newest release if there is one. Running stays what this process is; `installed`
    is what's on disk now (a newer one means: restart to use it)."""
    try:
        done = subprocess.run(["/bin/sh", "-c", UPDATE_SCRIPT], capture_output=True, text=True, timeout=600)
    except subprocess.TimeoutExpired as error:
        raise RuntimeError("The update took too long; the hourly updater tries again.") from error
    output = (done.stdout + done.stderr).strip()
    if output:
        print("agentum-notes: update:", output, file=sys.stderr, flush=True)
    if done.returncode != 0:
        last = output.splitlines()[-1] if output else f"the installer failed ({done.returncode})"
        last = last.removeprefix("Agentum apps install: ").rstrip(".")
        raise RuntimeError(last[:1].upper() + last[1:] + ".")
    return {"running": RUNNING_RELEASE, "installed": installed_release()}


def _hub_fetch(args: dict, hub: dict | None = None) -> dict:
    HUB_ = hub or HUB
    if not HUB_:
        raise RuntimeError("Agentum Notes has no hub configured.")
    method = str(args.get("method", "GET")).upper()
    path = str(args.get("path", ""))
    if method not in {"GET", "PUT", "POST", "DELETE"} or not path.startswith("/api/floatnote-device/"):
        raise RuntimeError("Unsupported hub request.")
    origin = str(HUB_.get("origin", "")).rstrip("/")
    url = origin + path
    query = args.get("query") or {}
    if query:
        url += "?" + urllib.parse.urlencode(query)
    headers = {"Authorization": f"Bearer {HUB_.get('key', '')}", "Accept": "application/json"}
    data = None
    if args.get("body") is not None and method not in {"GET", "DELETE"}:
        data = json.dumps(args["body"]).encode("utf-8")
        headers["Content-Type"] = "application/json"
    request = urllib.request.Request(url, data=data, headers=headers, method=method)
    timeout = min(max(float(args.get("timeout", 10)), 1), 45)
    ca = HUB_.get("ca")
    if ca:
        ca = str(Path(ca).expanduser())
    context = ssl.create_default_context(cafile=ca) if ca else ssl.create_default_context()
    try:
        with urllib.request.urlopen(request, timeout=timeout, context=context) as response:
            raw = response.read()
            body = json.loads(raw) if raw else {}
            return {"status": response.status, "body": body}
    except urllib.error.HTTPError as error:
        raw = error.read()
        try:
            body = json.loads(raw) if raw else {}
        except ValueError:
            body = raw.decode("utf-8", "replace")
        return {"status": error.code, "body": body}


# Agentum's "Open desktop app" opens `agentum-notes://open?origin=…&ticket=…`.
LINK_SCHEME = "agentum-notes"


def web_origin(url: str) -> str:
    """An origin as a browser writes it (`location.origin`): scheme://host, and the port unless it's the default."""
    parts = urllib.parse.urlsplit(url)
    scheme = parts.scheme.lower()
    try:
        port = parts.port
    except ValueError:
        return ""
    if not parts.hostname:
        return ""
    default = {"https": 443, "http": 80}.get(scheme)
    return f"{scheme}://{parts.hostname}" + (f":{port}" if port and port != default else "")


def launch_ticket(link: str, hub: dict | None) -> str | None:
    """The launch ticket in an `agentum-notes://open` link, when the page that sent it is this app's
    hub: the confirmation carries the device key, so it only ever goes there."""
    parts = urllib.parse.urlsplit(link)
    if parts.scheme.lower() != LINK_SCHEME or parts.netloc != "open" or not hub:
        return None
    query = urllib.parse.parse_qs(parts.query)
    origin = (query.get("origin") or [""])[0]
    ticket = (query.get("ticket") or [""])[0]
    hub_origin = web_origin(str(hub.get("origin", "")))
    if not re.fullmatch(r"[0-9a-fA-F]{32}", ticket) or not hub_origin or web_origin(origin) != hub_origin:
        return None
    return ticket


def confirm_launch(ticket: str) -> None:
    """Tell the hub the app opened, so Agentum's page says so."""
    try:
        out = _hub_fetch({"method": "POST", "path": "/api/floatnote-device/launch", "body": {"ticket": ticket}})
        print(f"agentum-notes: launch confirmed ({out.get('status')})", file=sys.stderr)
    except Exception as error:  # noqa: BLE001
        print(f"agentum-notes: launch not confirmed: {error}", file=sys.stderr)


# --- app ---------------------------------------------------------------------

FLOAT, NOTES = "float", "notes"
# Events about the floating window itself; every other event goes to both views.
FLOAT_ONLY_EVENTS = frozenset({"shown", "hiding", "open"})
# Commands that move or scale the floating window; the Notes window ignores them.
FLOAT_ONLY_COMMANDS = frozenset({"drag", "zoom"})


class Pane:
    """One window and its web view. Each has its own bridge, so replies and
    events go to the view that asked, and `ready` is tracked per view."""

    def __init__(self, kind: str) -> None:
        self.kind = kind
        self.window = None
        self.view = None
        self.ready = False
        # Events held until the page says `ready`, in order (see queue_event).
        self.queued: list[tuple[str, object]] = []

    def __repr__(self) -> str:
        return f"Pane({self.kind!r}, ready={self.ready})"


def event_targets(name: str, panes, source=None) -> list:
    """The views an event goes to: floating-only events to the floating view,
    the rest to all; never back to `source` (the view that broadcast it)."""
    return [
        pane for pane in panes
        if pane is not source and (pane.kind == FLOAT or name not in FLOAT_ONLY_EVENTS)
    ]


def queue_event(pane: Pane, name: str, data) -> None:
    """Hold an event for a view that isn't ready. Window events keep only the
    latest (one `shown`, the last `open`); others (`sync`, `changed`) all stay."""
    if name in FLOAT_ONLY_EVENTS:
        pane.queued = [item for item in pane.queued if item[0] != name]
    pane.queued.append((name, data))


def take_queued(pane: Pane) -> list:
    """Drain the events held for a view that just became ready, in order."""
    out, pane.queued = pane.queued, []
    return out


class NotesApp(Gtk.Application):
    def __init__(self) -> None:
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE)
        self.floating = Pane(FLOAT)
        self.notes = Pane(NOTES)
        self.panes = (self.floating, self.notes)
        self._press = None
        self._place_tries = 0
        # `agentum-notes --notes` from bin/agentum-notes's fast path: org.freedesktop.Application.ActivateAction.
        action = Gio.SimpleAction.new("notes", None)
        action.connect("activate", lambda *_: self.show_notes())
        self.add_action(action)
        # The updater swaps in a new release under us: take it once no window is open.
        GLib.timeout_add_seconds(300, self._restart_if_updated)

    @property
    def window(self):
        return self.floating.window

    @property
    def view(self):
        return self.floating.view

    def do_command_line(self, cmdline) -> int:
        args = cmdline.get_arguments()[1:]
        first = self.window is None
        if first:
            self._build()
        # Agentum's "Open desktop app" (the desktop entry passes --notes too): the quick note.
        link = next((arg for arg in args if arg.lower().startswith(LINK_SCHEME + ":")), None)
        if link:
            self.show()
            ticket = launch_ticket(link, HUB)
            if ticket:
                threading.Thread(target=confirm_launch, args=(ticket,), daemon=True).start()
            return 0
        # The service and login item pass --hidden (--background from Mote's).
        if "--hidden" in args or "--background" in args:
            if first:
                self.hold()
            return 0
        if "--notes" in args:
            self.show_notes()
        elif "--hide" in args:
            self.hide()
        elif "--show" in args or first:
            self.show()
        else:
            self.toggle()
        return 0

    def do_activate(self) -> None:
        if self.window is None:
            self._build()
            self.show()
        else:
            self.toggle()

    def _build(self) -> None:
        if self.window is not None:
            return
        self.hold()
        win = Gtk.Window(title=FLOAT_TITLE)
        self.add_window(win)
        win.set_wmclass("agentum-notes", "agentum-notes")
        win.set_role("quick-note")
        win.set_decorated(False)
        win.set_default_size(440, 600)
        win.set_keep_above(True)
        screen = win.get_screen()
        visual = screen.get_rgba_visual()
        if visual is not None:
            win.set_visual(visual)
        win.set_app_paintable(True)
        win.connect("delete-event", lambda *_: (self.hide(), True)[1])
        view = self._make_view(self.floating, WEB)
        view.set_background_color(Gdk.RGBA(0, 0, 0, 0))
        view.connect("button-press-event", self._on_press)
        win.add(view)
        view.show()
        self.floating.window, self.floating.view = win, view

        # The Notes window runs the sync, so it exists (hidden) while the app runs.
        # Same class as the quick note (GTK3 on Wayland takes the app id from the
        # program name); the title tells them apart in compositor rules.
        notes = Gtk.Window(title=NOTES_TITLE)
        self.add_window(notes)
        notes.set_wmclass("agentum-notes", "agentum-notes")
        notes.set_role("notes")
        notes.set_default_size(1000, 680)
        notes.connect("delete-event", lambda *_: (self.hide_notes(), True)[1])
        nview = self._make_view(self.notes, NOTES_WEB)
        notes.add(nview)
        nview.show()
        self.notes.window, self.notes.view = notes, nview

        if not GEOMETRY_FILE.exists():
            geo = load_state().get("geometry")
            if geo:
                save_geometry_txt(int(geo["x"]), int(geo["y"]), int(geo["w"]), int(geo["h"]))

    def _make_view(self, pane: Pane, page: Path):
        ucm = WebKit2.UserContentManager()
        ucm.register_script_message_handler("bridge")
        ucm.connect("script-message-received::bridge", self._on_message, pane)
        view = WebKit2.WebView.new_with_user_content_manager(ucm)
        settings = view.get_settings()
        settings.set_allow_file_access_from_file_urls(True)
        settings.set_javascript_can_access_clipboard(True)
        settings.set_enable_developer_extras(DEBUG)
        settings.set_enable_write_console_messages_to_stdout(DEBUG)
        settings.set_enable_back_forward_navigation_gestures(False)
        view.connect("decide-policy", self._on_policy)
        view.connect("context-menu", self._on_context_menu)
        tag = f"agentum-notes[{pane.kind}]:"
        print(tag, "loading", page, page.exists(), flush=True)
        view.connect("load-changed", lambda v, event: print(tag, "load", event, v.get_uri(), flush=True))
        view.connect("load-failed", lambda v, event, uri, error: print(tag, "load failed", event, uri, error, file=sys.stderr, flush=True))
        view.connect("web-process-terminated", lambda v, reason: print(tag, "web process terminated", reason, file=sys.stderr, flush=True))
        view.load_uri(Gio.File.new_for_path(str(page)).get_uri())
        return view

    def show(self) -> None:
        if not self.window:
            return
        was_visible = self.window.get_visible()
        self.window.show()
        self.window.present_with_time(GLib.get_monotonic_time() // 1000)
        if not was_visible:
            self._place_tries = 0
            GLib.timeout_add(30, self._place)
        self._emit_when_ready(self.floating, "shown", {})

    def show_notes(self) -> None:
        if self.notes.window is None:
            self._build()
        self.notes.window.show()
        self.notes.window.present_with_time(GLib.get_monotonic_time() // 1000)

    def float_note(self, note_id) -> None:
        """Show the quick note on `note_id` (the Notes window's "float")."""
        self.show()
        if note_id:
            self._emit_when_ready(self.floating, "open", {"id": note_id})

    def hide_notes(self) -> None:
        if self.notes.window and self.notes.window.get_visible():
            self.notes.window.hide()
            self._check_update_soon()

    def _place(self) -> bool:
        client = own_client()
        if client is None:
            self._place_tries += 1
            return self._place_tries < 40
        address = client["address"]
        geo = load_state().get("geometry")
        if geo and on_some_monitor(geo["x"], geo["y"], geo["w"], geo["h"]):
            x, y, w, h = int(geo["x"]), int(geo["y"]), int(geo["w"]), int(geo["h"])
            if client.get("size") != [w, h]:
                _hyprctl("dispatch", f'hl.dsp.window.resize({{ x = {w}, y = {h}, window = "address:{address}" }})')
            if client.get("at") != [x, y]:
                _hyprctl("dispatch", f'hl.dsp.window.move({{ x = {x}, y = {y}, window = "address:{address}" }})')
        else:
            _hyprctl("dispatch", f'hl.dsp.window.center({{ window = "address:{address}" }})')
        return False

    def save_geometry(self) -> None:
        client = own_client()
        if client and client.get("floating"):
            (x, y), (w, h) = client["at"], client["size"]
            state = load_state()
            state["geometry"] = {"x": x, "y": y, "w": w, "h": h}
            save_state(state)
            save_geometry_txt(x, y, w, h)

    def hide(self) -> None:
        if self.window and self.window.get_visible():
            self.save_geometry()
            self._emit("hiding", {})
            self.window.hide()
            self._check_update_soon()

    def quit_soon(self) -> bool:
        if self.window and self.window.get_visible():
            self.save_geometry()
        self._emit("hiding", {})
        # Hiding the Notes window fires its page's visibilitychange, which saves.
        self.hide_notes()
        GLib.timeout_add(400, lambda: (self.quit(), False)[1])
        return False

    def _restart_if_updated(self) -> bool:
        """Restart into a newer release the updater installed, if no window is open (so nothing is
        mid-edit). Returns True to keep the 5-minute check running."""
        release = installed_release()
        if not release or release == RUNNING_RELEASE:
            return True
        if any(p.window is not None and p.window.get_visible() for p in self.panes):
            return True
        launcher = ROOT / "bin" / "agentum-notes"
        if not launcher.exists():
            return True
        print(f"agentum-notes: restarting into {release} (was {RUNNING_RELEASE or 'unknown'})", file=sys.stderr, flush=True)
        os.execv(str(launcher), [str(launcher), "--hidden"])
        return False

    def restart_now(self) -> bool:
        """The Update button's Restart: into the installed release now, back in the Notes window
        if it was open. Hiding the windows first makes their pages save."""
        launcher = ROOT / "bin" / "agentum-notes"
        if not launcher.exists():
            return False
        notes_open = any(p.kind == NOTES and p.window is not None and p.window.get_visible() for p in self.panes)
        if self.window and self.window.get_visible():
            self.save_geometry()
        self._emit("hiding", {})
        self.hide_notes()
        if self.window:
            self.window.hide()
        argv = [str(launcher), "--notes" if notes_open else "--hidden"]
        print(f"agentum-notes: restarting into {installed_release()} (was {RUNNING_RELEASE or 'unknown'})", file=sys.stderr, flush=True)
        GLib.timeout_add(600, lambda: os.execv(argv[0], argv))
        return False

    def _check_update_soon(self) -> None:
        # After a hide: give the page a moment to save, then see whether an update is waiting.
        GLib.timeout_add_seconds(5, lambda: (self._restart_if_updated(), False)[1])

    def toggle(self) -> None:
        if self.window and self.window.get_visible() and self.window.is_active():
            self.hide()
        else:
            self.show()

    def _on_policy(self, view, decision, kind):
        if kind == WebKit2.PolicyDecisionType.NAVIGATION_ACTION:
            uri = decision.get_navigation_action().get_request().get_uri()
            page = uri.split("#")[0]
            if uri.startswith("file://") and (page.endswith("/web/index.html") or page.endswith("/web/notes.html")):
                return False
            decision.ignore()
            if re.match(r"^(https?|mailto):", uri):
                Gio.AppInfo.launch_default_for_uri(uri, None)
            return True
        if kind == WebKit2.PolicyDecisionType.NEW_WINDOW_ACTION:
            decision.ignore()
            return True
        return False

    def _on_context_menu(self, view, menu, event, hit):
        actions = WebKit2.ContextMenuAction
        keep = {
            getattr(actions, name)
            for name in (
                "COPY", "CUT", "PASTE", "PASTE_AS_PLAIN_TEXT", "SELECT_ALL", "DELETE",
                "SPELLING_GUESS", "NO_GUESSES_FOUND", "IGNORE_SPELLING", "LEARN_SPELLING",
                "UNICODE", "INPUT_METHODS", "INSPECT_ELEMENT",
            )
            if hasattr(actions, name)
        }
        for item in list(menu.get_items()):
            action = item.get_stock_action()
            if action not in keep or (action == getattr(actions, "INSPECT_ELEMENT", None) and not DEBUG):
                menu.remove(item)
        return menu.get_n_items() == 0

    def _on_press(self, view, event):
        self._press = (event.button, int(event.x_root), int(event.y_root), event.time)
        return False

    def _emit(self, name: str, data, source: Pane | None = None) -> None:
        """Send an event to the views it concerns (see event_targets), holding
        it for any view that hasn't said `ready` yet."""
        for pane in event_targets(name, self.panes, source):
            self._emit_when_ready(pane, name, data)

    def _emit_to(self, pane: Pane, name: str, data) -> None:
        self._js(pane, f"window.__bridge && window.__bridge.event({json.dumps(name)}, {json.dumps(data)})")

    def _emit_when_ready(self, pane: Pane, name: str, data) -> None:
        if pane.ready:
            self._emit_to(pane, name, data)
        else:
            queue_event(pane, name, data)

    def _flush_queued(self, pane: Pane) -> bool:
        for name, data in take_queued(pane):
            self._emit_to(pane, name, data)
        return False

    def _js(self, pane: Pane, code: str) -> None:
        view = pane.view
        if view is None:
            return
        if hasattr(view, "evaluate_javascript"):
            view.evaluate_javascript(code, -1, None, None, None, None, None)
        else:
            view.run_javascript(code, None, None, None)

    def _resolve(self, pane: Pane, mid: int, ok: bool, out) -> bool:
        self._js(pane, f"window.__bridge.resolve({int(mid)}, {json.dumps(ok)}, {json.dumps(out)})")
        return False

    def _on_message(self, ucm, result, pane: Pane) -> None:
        try:
            value = result.get_js_value() if hasattr(result, "get_js_value") else result
            msg = json.loads(value.to_string())
        except Exception as error:  # noqa: BLE001
            print("agentum-notes: bad message", error, file=sys.stderr)
            return
        mid, cmd, args = msg.get("id"), msg.get("cmd"), msg.get("args") or {}
        if DEBUG:
            print(f"agentum-notes[{pane.kind}]: js", cmd, flush=True)
        if cmd == "hubFetch":
            if mid is not None:
                threading.Thread(target=self._fetch, args=(pane, mid, args), daemon=True).start()
            return
        if cmd == "update":
            if mid is not None:
                threading.Thread(target=self._update, args=(pane, mid), daemon=True).start()
            return
        if cmd == "connect":
            if mid is not None:
                threading.Thread(target=self._connect, args=(pane, mid, args), daemon=True).start()
            return
        try:
            ok, out = True, self._dispatch(cmd, args, pane)
        except Exception as error:  # noqa: BLE001
            ok, out = False, str(error)
        if mid is not None:
            self._resolve(pane, mid, ok, out)

    def _fetch(self, pane: Pane, mid: int, args: dict) -> None:
        try:
            ok, out = True, _hub_fetch(args)
        except Exception as error:  # noqa: BLE001
            ok, out = False, str(error)
        GLib.idle_add(self._resolve, pane, mid, ok, out)

    def _connect(self, pane: Pane, mid: int, args: dict) -> None:
        try:
            ok, out = True, connect_hub(args)
        except Exception as error:  # noqa: BLE001
            ok, out = False, str(error)
        GLib.idle_add(self._resolve, pane, mid, ok, out)
        if ok:
            # device.json is read at start: come back connected, in the Notes window.
            GLib.timeout_add(1200, self.restart_now)

    def _update(self, pane: Pane, mid: int) -> None:
        try:
            ok, out = True, run_update()
        except Exception as error:  # noqa: BLE001
            ok, out = False, str(error)
        GLib.idle_add(self._resolve, pane, mid, ok, out)

    def _dispatch(self, cmd: str, args: dict, pane: Pane):
        if cmd in FLOAT_ONLY_COMMANDS and pane.kind != FLOAT:
            return True
        if cmd == "ready":
            # Per view: it can take events now. Only the floating view's queue
            # can hold window events (`shown`, `open`).
            pane.ready = True
            if pane.queued:
                # After this reply reaches the page.
                GLib.idle_add(self._flush_queued, pane)
            state = load_state()
            return {
                "state": state,
                "notesDir": str(NOTES_DIR),
                "loginEnabled": login_enabled(),
                "appearance": state.get("appearance")
                or os.environ.get("AGENTUM_NOTES_APPEARANCE")
                or os.environ.get("FLOATNOTE_APPEARANCE")
                or "system",
                "darkColors": wrayth_palette(),
                "sync": "js",
            }
        if cmd == "broadcast":
            name = args.get("name")
            if not isinstance(name, str) or not name:
                raise ValueError("broadcast needs a name")
            self._emit(name, args.get("data"), source=pane)
            return True
        if cmd == "showNotes":
            GLib.idle_add(lambda: (self.show_notes(), False)[1])
            return True
        if cmd == "float":
            GLib.idle_add(lambda: (self.float_note(args.get("id")), False)[1])
            return True
        if cmd == "list":
            return list_notes()
        if cmd == "read":
            return read_note(args["id"])
        if cmd == "write":
            return write_note(args["id"], args["md"], args.get("mtime"))
        if cmd == "create":
            return create_note()
        if cmd == "delete":
            delete_note(args["id"], args.get("mtime"))
            return True
        if cmd == "state":
            state = load_state()
            state.update(args.get("state") or {})
            save_state(state)
            return True
        if cmd == "deleted":
            return list_deleted()
        if cmd == "restore":
            return restore_note(args["id"])
        if cmd == "conflict":
            return conflict_note(args["id"], args["md"])
        if cmd == "hash":
            return _hash(args.get("md", ""))
        if cmd == "zoom":
            if self.view:
                self.view.set_zoom_level(max(0.5, min(2.5, float(args["level"]))))
            return True
        if cmd == "copy":
            clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
            clipboard.set_text(args["text"], -1)
            clipboard.store()
            return True
        if cmd == "openFolder":
            NOTES_DIR.mkdir(parents=True, exist_ok=True)
            Gio.AppInfo.launch_default_for_uri(Gio.File.new_for_path(str(NOTES_DIR)).get_uri(), None)
            return True
        if cmd == "openUrl":
            if re.match(r"^(https?|mailto):", args["url"]):
                Gio.AppInfo.launch_default_for_uri(args["url"], None)
            return True
        if cmd == "hide":
            hide = self.hide_notes if pane.kind == NOTES else self.hide
            GLib.idle_add(lambda: (hide(), False)[1])
            return True
        if cmd == "drag":
            if self._press and self.window:
                button, x, y, stamp = self._press
                self.window.begin_move_drag(button, x, y, stamp)
            return True
        if cmd == "quit":
            GLib.idle_add(lambda: (self.quit_soon(), False)[1])
            return True
        if cmd == "version":
            return {"running": RUNNING_RELEASE, "installed": installed_release()}
        if cmd == "restart":
            if not (ROOT / "bin" / "agentum-notes").exists():
                raise RuntimeError("This copy can't restart itself; quit and open Agentum Notes.")
            GLib.idle_add(self.restart_now)
            return True
        if cmd == "hub":
            return {"enabled": HUB is not None, "origin": (HUB or {}).get("origin", "")}
        if cmd == "syncLoad":
            try:
                return json.loads(SYNC_FILE.read_text())
            except (OSError, ValueError):
                return None
        if cmd == "syncSave":
            SYNC_FILE.parent.mkdir(parents=True, exist_ok=True)
            tmp = SYNC_FILE.with_suffix(".tmp")
            tmp.write_text(json.dumps(args["journal"], indent=2))
            os.replace(tmp, SYNC_FILE)
            return True
        if cmd == "enableAutostart":
            set_login(True)
            return True
        if cmd == "disableAutostart":
            set_login(False)
            return True
        if cmd == "look":
            # The page paints Agentum's look itself; the window behind it is transparent here.
            return True
        if cmd == "log":
            print(f"agentum-notes[{pane.kind}][js]:", args.get("msg"), file=sys.stderr)
            return True
        raise ValueError(f"unknown command {cmd!r}")


def main() -> int:
    GLib.set_prgname("agentum-notes")
    Gtk.Window.set_default_icon_name("agentum-notes")
    migrate_old_files()
    app = NotesApp()
    for sig in (signal.SIGTERM, signal.SIGINT):
        GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, sig, app.quit_soon)
    return app.run(sys.argv)


if __name__ == "__main__":
    sys.exit(main())
