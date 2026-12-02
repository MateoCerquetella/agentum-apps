#!/usr/bin/env python3
"""Export Eardrop notes to a shared folder as Markdown + a small web index.

Reads the local SQLite library and writes one Markdown and one HTML file per
note, plus index.html, into ~/Eardrop/transcripts. The folder is what the
shared tunnel serves and what iCloud/Syncthing can carry.
"""

from __future__ import annotations

import html
import json
import os
import re
import sqlite3
import sys
from datetime import datetime
from pathlib import Path

HOME = Path.home()
DB = Path(os.environ.get("EARDROP_DB", HOME / ".local/share/so.eardrop.app/notes.sqlite"))
OUT = Path(os.environ.get("EARDROP_EXPORT", HOME / "Eardrop/transcripts"))

STYLE = """
:root { color-scheme: dark; }
* { box-sizing: border-box; }
body {
  margin: 0; padding: 40px 24px 80px;
  background: #0b0d10;
  background-image:
    repeating-linear-gradient(to bottom, rgba(230,237,243,.014) 0, rgba(230,237,243,.014) 1px, transparent 1px, transparent 3px),
    radial-gradient(900px 520px at 82% -10%, rgba(79,195,201,.055), transparent 62%),
    radial-gradient(700px 420px at -10% 108%, rgba(255,59,69,.05), transparent 60%);
  color: #c9d1d9;
  font: 14px/1.6 "Chakra Petch", "Segoe UI", sans-serif;
}
main { max-width: 820px; margin: 0 auto; }
.brand { display: flex; align-items: center; gap: 12px; margin-bottom: 6px; }
.mark { width: 28px; height: 28px; border: 1px solid #ff3b45; display: grid; place-items: center; color: #ff3b45; font-weight: 700; }
h1 { margin: 0; color: #e6edf3; font-size: 26px; letter-spacing: .01em; }
.kicker { color: #56606b; font: 10px/1.2 "JetBrains Mono", monospace; letter-spacing: .18em; text-transform: uppercase; }
.meta { color: #7d8894; font: 11px/1.4 "JetBrains Mono", monospace; letter-spacing: .06em; text-transform: uppercase; }
.rule { height: 1px; background: #2a323c; margin: 22px 0; }
a { color: #ff8a90; text-decoration: none; }
a:hover { color: #e6edf3; }
.item { display: block; padding: 14px 0; border-bottom: 1px solid #1e252d; }
.item h2 { margin: 0 0 4px; color: #e6edf3; font-size: 17px; font-weight: 600; }
.item p { margin: 6px 0 0; color: #7d8894; }
.note { max-width: 820px; margin: 0 auto; }
.note h1 { font-size: 28px; margin-bottom: 6px; }
.note h2 { color: #e6edf3; font-size: 15px; letter-spacing: .12em; text-transform: uppercase; margin: 28px 0 8px; }
.note pre { white-space: pre-wrap; overflow-wrap: anywhere; font-family: "JetBrains Mono", ui-monospace, monospace; font-size: 13px; line-height: 1.7; color: #c9d1d9; background: #0f1318; border: 1px solid #2a323c; padding: 16px; margin: 0; }
.footer { margin-top: 40px; color: #56606b; font: 10px/1.4 "JetBrains Mono", monospace; letter-spacing: .12em; text-transform: uppercase; }
"""


def slugify(text: str, fallback: str) -> str:
    slug = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
    return (slug or fallback)[:80]


def note_date(ms: int) -> datetime:
    return datetime.fromtimestamp(ms / 1000.0)


def write_note(note: dict, index_rows: list[dict]) -> None:
    when = note_date(note["created_at"])
    stem = f"{when:%Y-%m-%d}-{slugify(note['title'], note['id'][:8])}"
    title = note["title"].strip() or "Untitled meeting"
    transcript = note["transcript"].strip()
    summary = note["summary"].strip()

    md = [f"# {title}", "", f"*{when:%Y-%m-%d %H:%M}*", ""]
    if summary:
        md += ["## Summary", "", summary, ""]
    md += ["## Transcript", "", transcript, ""]
    (OUT / f"{stem}.md").write_text("\n".join(md), encoding="utf-8")

    page = f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{html.escape(title)} — Eardrop</title><style>{STYLE}</style></head><body><main class="note">
<div class="brand"><span class="mark">E</span><span class="kicker">Eardrop / transcript</span></div>
<h1>{html.escape(title)}</h1>
<p class="meta">{when:%Y-%m-%d %H:%M} · <a href="index.html">all transcripts</a> · <a href="{stem}.md">markdown</a></p>
<div class="rule"></div>
{"<h2>Summary</h2><pre>" + html.escape(summary) + "</pre>" if summary else ""}
<h2>Transcript</h2><pre>{html.escape(transcript)}</pre>
<p class="footer">Exported from Eardrop on MARS</p>
</main></body></html>"""
    (OUT / f"{stem}.html").write_text(page, encoding="utf-8")

    index_rows.append(
        {
            "title": title,
            "date": f"{when:%Y-%m-%d %H:%M}",
            "stem": stem,
            "excerpt": " ".join(transcript.split())[:220],
        }
    )


def main() -> int:
    if not DB.exists():
        print(f"no Eardrop library at {DB}", file=sys.stderr)
        return 1
    OUT.mkdir(parents=True, exist_ok=True)

    conn = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    conn.row_factory = sqlite3.Row
    rows = conn.execute(
        "select id,title,transcript,summary,created_at from notes "
        "where deleted_at is null and length(trim(transcript)) > 0 "
        "order by created_at desc"
    ).fetchall()
    conn.close()

    index_rows: list[dict] = []
    for row in rows:
        write_note(dict(row), index_rows)

    items = "\n".join(
        f'<a class="item" href="{n["stem"]}.html"><h2>{html.escape(n["title"])}</h2>'
        f'<div class="meta">{n["date"]}</div><p>{html.escape(n["excerpt"])}</p></a>'
        for n in index_rows
    )
    page = f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Eardrop transcripts</title><style>{STYLE}</style></head><body><main>
<div class="brand"><span class="mark">E</span><div><div class="kicker">Eardrop / shared</div><h1>Transcripts</h1></div></div>
<p class="meta">{len(index_rows)} note{"s" if len(index_rows) != 1 else ""} · updated {datetime.now():%Y-%m-%d %H:%M}</p>
<div class="rule"></div>
{items or '<p class="meta">No transcripts yet.</p>'}
<p class="footer">Read-only export from MARS · Eardrop</p>
</main></body></html>"""
    (OUT / "index.html").write_text(page, encoding="utf-8")
    (OUT / "manifest.json").write_text(
        json.dumps(index_rows, indent=2), encoding="utf-8"
    )
    print(f"exported {len(index_rows)} note(s) to {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
