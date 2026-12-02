#!/usr/bin/env python3
"""Daily standup from a git repo, Eardrop meetings, and the local model.

The two sources answer different halves of the question:

  * git says what actually changed on the repo (commits, files, areas);
  * Eardrop says what was decided, promised or blocked in meetings.

The local model turns both into a short script the user can read aloud. It is
optional: without a model the facts are printed as a usable fallback.

Run it where the repo lives:

    standup.py --repo ~/developer/freebee --author Mateo --hours 24

On a machine without the repo, extract once and generate elsewhere:

    standup.py --repo ... --activity-out /tmp/freebee.json --no-llm
    standup.py --activity /tmp/freebee.json --eardrop-db ... --out ~/Eardrop/standup

The `--out` JSON is the integration contract for Cerq or any other daily
dashboard: `standup.yesterday`, `standup.today`, `standup.blockers`.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sqlite3
import subprocess
import sys
import time
import urllib.request
from datetime import date, datetime
from pathlib import Path

DEFAULT_DB = [
    os.environ.get("EARDROP_DB"),
    str(Path.home() / ".local/share/so.eardrop.app/notes.sqlite"),
    str(Path.home() / "Library/Application Support/so.eardrop.app/notes.sqlite"),
]
DEFAULT_OLLAMA = "http://127.0.0.1:11434/v1"


def die(message: str) -> None:
    print(message, file=sys.stderr)
    raise SystemExit(1)


# --------------------------------------------------------------- git ----
def git(repo: str, *args: str) -> str:
    result = subprocess.run(
        ["git", "-C", repo, *args],
        capture_output=True,
        text=True,
        errors="replace",
    )
    if result.returncode != 0:
        die(f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout


def area_of(path: str) -> str:
    parts = [p for p in path.split("/") if p]
    if not parts:
        return "root"
    if parts[0] in {"apps", "packages", "services", "libs", "src"} and len(parts) > 1:
        return f"{parts[0]}/{parts[1]}"
    return parts[0]


def git_activity(repo: str, author: str, hours: int) -> dict:
    repo_path = Path(repo).expanduser()
    if not (repo_path / ".git").exists():
        die(f"{repo_path} is not a git checkout")
    since = f"{hours} hours ago"
    branch = git(repo, "rev-parse", "--abbrev-ref", "HEAD").strip()
    # A commit header is one line: sha \x1f date \x1f subject. The files
    # follow it, one per line, until the next header. %s cannot contain a
    # newline, so the header is unambiguous.
    raw = git(
        repo,
        "log",
        "--all",
        "--no-merges",
        f"--since={since}",
        f"--author={author}",
        "--pretty=format:%H%x1f%ad%x1f%s",
        "--name-only",
        "--date=iso",
    )
    commits = []
    areas: dict[str, int] = {}
    current = None
    for line in raw.splitlines():
        parts = line.split("\x1f", 2)
        if len(parts) == 3 and re.fullmatch(r"[0-9a-f]{40}", parts[0]):
            current = {
                "sha": parts[0][:10],
                "date": parts[1].strip(),
                "subject": parts[2].strip(),
                "files": [],
                "file_count": 0,
                "areas": [],
            }
            commits.append(current)
            continue
        if current is not None and line.strip():
            current["files"].append(line.strip())
    for commit in commits:
        commit["file_count"] = len(commit["files"])
        commit["areas"] = sorted({area_of(f) for f in commit["files"]})
        commit["files"] = commit["files"][:60]
        for area in commit["areas"]:
            areas[area] = areas.get(area, 0) + 1
    return {
        "generated_at": datetime.now().astimezone().isoformat(timespec="seconds"),
        "repo": str(repo_path),
        "branch": branch,
        "since": since,
        "commits": commits,
        "areas": dict(sorted(areas.items(), key=lambda kv: (-kv[1], kv[0]))),
    }


# ------------------------------------------------------------ eardrop ----
def find_db(explicit: str | None) -> Path | None:
    if explicit:
        path = Path(explicit).expanduser()
        return path if path.exists() else None
    for raw in DEFAULT_DB:
        if not raw:
            continue
        path = Path(raw).expanduser()
        if path.exists():
            return path
    return None


def clean(text: str) -> str:
    return re.sub(r"\s+", " ", re.sub(r"[*_`#]+", "", text or "")).strip()


def action_items(summary: str) -> tuple[list[str], list[str]]:
    """Bullets under Action / Next steps / Follow-up, and under Decisions."""
    actions: list[str] = []
    decisions: list[str] = []
    section: str | None = None
    for raw in (summary or "").splitlines():
        line = raw.strip()
        if not line:
            continue
        heading = line.lstrip("#").strip().strip("*_").rstrip(":").strip().lower()
        if heading in {"action items", "actions", "next steps", "follow up", "follow-up", "to do", "todo", "tasks"}:
            section = "action"
            continue
        if heading in {"decisions", "decision"}:
            section = "decision"
            continue
        if line.startswith("#"):
            section = None
            continue
        bullet = re.match(r"^(?:[-*•]|\d+[.)])\s+(.*)$", line)
        if not bullet:
            continue
        text = bullet.group(1).strip()
        text = re.sub(r"^\[[ xX]\]\s*", "", text)
        explicit = re.match(r"^(?:\*\*)?(action|next step|to-?do|follow[- ]?up|decision)\s*(?::|[-–—])\s*(?:\*\*)?\s*(.+)$", text, re.I)
        if explicit:
            kind = "decision" if explicit.group(1).lower().startswith("decision") else "action"
            text = explicit.group(2)
        else:
            kind = section
        if kind not in {"action", "decision"}:
            continue
        text = clean(text)
        if len(text) < 3:
            continue
        (actions if kind == "action" else decisions).append(text)
    return actions[:8], decisions[:8]


def eardrop_meetings(db_path: Path | None, hours: int) -> list[dict]:
    if not db_path:
        return []
    since_ms = int(time.time() * 1000) - hours * 3600 * 1000
    try:
        conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
        conn.row_factory = sqlite3.Row
        rows = conn.execute(
            "select id,title,summary,transcript,created_at from notes "
            "where deleted_at is null and created_at >= ? "
            "and (length(trim(summary)) > 0 or length(trim(transcript)) > 0) "
            "order by created_at desc limit 8",
            (since_ms,),
        ).fetchall()
        conn.close()
    except sqlite3.Error as e:
        print(f"Eardrop read failed: {e}", file=sys.stderr)
        return []
    out = []
    for row in rows:
        summary = (row["summary"] or "").strip()
        transcript = (row["transcript"] or "").strip()
        actions, decisions = action_items(summary)
        out.append(
            {
                "id": row["id"],
                "title": (row["title"] or "Untitled").strip(),
                "date": datetime.fromtimestamp(row["created_at"] / 1000).isoformat(timespec="minutes"),
                "summary": summary[:1600],
                "transcript_excerpt": ("" if summary else clean(transcript))[:900],
                "actions": actions,
                "decisions": decisions,
            }
        )
    return out


# ---------------------------------------------------------------- llm ----
def local_llm_settings(db_path: Path | None) -> tuple[str, str]:
    if not db_path:
        return DEFAULT_OLLAMA, ""
    try:
        conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
        values = dict(conn.execute("select key,value from settings where key in ('local_llm_base_url','local_llm_model')"))
        conn.close()
    except sqlite3.Error:
        return DEFAULT_OLLAMA, ""
    return values.get("local_llm_base_url", DEFAULT_OLLAMA) or DEFAULT_OLLAMA, values.get("local_llm_model", "")


def ollama_chat(base_url: str, model: str, system: str, user: str, timeout: int = 240) -> str:
    base = base_url.rstrip("/")
    if base.endswith("/v1"):
        base = base[:-3]
    body = {
        "model": model,
        "stream": False,
        "format": "json",
        "think": False,
        "keep_alive": 0,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user},
        ],
        "options": {"temperature": 0.2, "num_ctx": 8192},
    }
    req = urllib.request.Request(
        base + "/api/chat",
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=timeout) as response:
        payload = json.load(response)
    return payload.get("message", {}).get("content", "")


def json_body(raw: str) -> dict:
    start, end = raw.find("{"), raw.rfind("}")
    if start < 0 or end <= start:
        raise ValueError("no JSON object")
    return json.loads(raw[start : end + 1])


def deterministic(activity: dict, meetings: list[dict]) -> dict:
    yesterday = [c["subject"] for c in activity.get("commits", [])[:5]]
    open_actions = [a for m in meetings for a in m.get("actions", [])][:3]
    today = open_actions or ([f"Continue {activity.get('branch', 'the current branch')}"] if activity.get("commits") else [])
    blockers = []
    for meeting in meetings:
        for action in meeting.get("actions", []):
            if re.search(r"\b(blocked|blocker|waiting|missing permission|cannot|can't)\b", action, re.I):
                blockers.append(action)
    return {"yesterday": yesterday, "today": today, "blockers": blockers[:2]}


SYSTEM = """You write the user's daily standup script, the words they say out loud.

Return ONLY JSON: {"yesterday": [string], "today": [string], "blockers": [string]}

Rules:
- yesterday: 3 to 5 bullets, past tense, concrete. Mention the ticket id or area, not just "worked on".
- today: 2 to 4 bullets. Infer only from open action items, the current branch, and the latest commit's ticket. If unsure, continue that ticket; never invent a task.
- blockers: 0 or 2 bullets, only real blockers or waiting-on items from the meetings. If none, [].
- Each bullet is one short sentence, at most 22 words, no markdown.
- The repo is the user's work. Use a meeting only when it is about work, the repo, or the user's projects. Skip personal calls, gaming, music, and unrelated conversations entirely.
- Write in English. Keep ticket ids, names and product names exactly as they appear.
- The user reads this aloud in about 45 seconds; no intro, no summary of the summary."""


def generate(activity: dict, meetings: list[dict], base_url: str, model: str) -> tuple[dict, str, bool]:
    fallback = deterministic(activity, meetings)
    if not model:
        return fallback, "", False
    facts = {
        "date": date.today().isoformat(),
        "activity": {
            "repo": activity.get("repo"),
            "branch": activity.get("branch"),
            "areas": activity.get("areas", {}),
            "commits": [
                {k: c[k] for k in ("date", "subject", "file_count", "areas") if k in c}
                for c in activity.get("commits", [])[:20]
            ],
        },
        "meetings": [
            {
                "title": m["title"],
                "date": m["date"],
                "summary": m["summary"],
                "actions": m["actions"],
                "decisions": m["decisions"],
            }
            for m in meetings
        ],
    }
    try:
        raw = ollama_chat(base_url, model, SYSTEM, json.dumps(facts, ensure_ascii=False))
        data = json_body(raw)
        out = {}
        for key in ("yesterday", "today", "blockers"):
            values = data.get(key) or []
            if not isinstance(values, list):
                values = []
            out[key] = [clean(str(v)) for v in values if clean(str(v))][:6]
        if not out["yesterday"]:
            out["yesterday"] = fallback["yesterday"]
        return out, model, True
    except Exception as e:
        print(f"model failed ({e}); using the facts fallback", file=sys.stderr)
        return fallback, model, False


# ------------------------------------------------------------- output ----
def markdown(standup: dict) -> str:
    def section(title: str, items: list[str]) -> str:
        if not items:
            return f"**{title}**\n- None.\n"
        return f"**{title}**\n" + "\n".join(f"- {item}" for item in items) + "\n"

    return "\n".join(
        [
            f"# Standup · {date.today().isoformat()}",
            "",
            section("Yesterday", standup.get("yesterday", [])),
            section("Today", standup.get("today", [])),
            section("Blockers", standup.get("blockers", [])),
        ]
    )


def post_json(url: str, payload: dict) -> None:
    req = urllib.request.Request(
        url,
        data=json.dumps(payload, ensure_ascii=False).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=30) as response:
        response.read()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--repo", help="Path to the git checkout (freebee).")
    parser.add_argument("--author", default="Mateo", help="Git author filter (default: Mateo).")
    parser.add_argument("--hours", type=int, default=24, help="Window in hours (default: 24).")
    parser.add_argument("--activity", help="Read a previously extracted activity JSON instead of running git.")
    parser.add_argument("--activity-out", help="Write the git activity JSON here and continue.")
    parser.add_argument("--eardrop-db", help="Eardrop SQLite path. Auto-detected when omitted.")
    parser.add_argument("--ollama-url", help="OpenAI-compatible base URL; defaults to Eardrop's local model setting.")
    parser.add_argument("--model", help="Local model; defaults to Eardrop's local model setting.")
    parser.add_argument("--no-llm", action="store_true", help="Skip the model and print the facts.")
    parser.add_argument("--out", help="Write latest.json and YYYY-MM-DD.md here.")
    parser.add_argument("--post", help="POST the JSON payload to this URL (Cerq, Slack bridge, ...).")
    parser.add_argument("--json", action="store_true", help="Print the JSON payload instead of Markdown.")
    args = parser.parse_args()

    if args.activity:
        try:
            activity = json.loads(Path(args.activity).read_text(encoding="utf-8"))
        except (OSError, ValueError) as e:
            die(f"could not read {args.activity}: {e}")
    else:
        if not args.repo:
            die("--repo is required unless --activity is given")
        activity = git_activity(args.repo, args.author, args.hours)
        if args.activity_out:
            Path(args.activity_out).write_text(json.dumps(activity, indent=2, ensure_ascii=False), encoding="utf-8")

    db = find_db(args.eardrop_db)
    meetings = eardrop_meetings(db, args.hours)
    base_url, configured_model = local_llm_settings(db)
    base_url = args.ollama_url or base_url
    model = "" if args.no_llm else (args.model or configured_model)
    standup, used_model, by_model = generate(activity, meetings, base_url, model)

    payload = {
        "generated_at": datetime.now().astimezone().isoformat(timespec="seconds"),
        "date": date.today().isoformat(),
        "repo": activity.get("repo"),
        "branch": activity.get("branch"),
        "hours": args.hours,
        "standup": standup,
        "by_model": by_model,
        "model": used_model,
        "activity": activity,
        "meetings": meetings,
    }
    text = markdown(standup)
    if args.out:
        out = Path(args.out).expanduser()
        out.mkdir(parents=True, exist_ok=True)
        (out / "latest.json").write_text(json.dumps(payload, indent=2, ensure_ascii=False), encoding="utf-8")
        (out / f"{date.today().isoformat()}.md").write_text(text, encoding="utf-8")
    if args.post:
        try:
            post_json(args.post, payload)
        except Exception as e:
            print(f"post failed: {e}", file=sys.stderr)
    if args.json:
        print(json.dumps(payload, indent=2, ensure_ascii=False))
    else:
        print(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
