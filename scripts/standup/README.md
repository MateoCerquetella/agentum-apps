# Daily standup

A small bridge between three things you already have:

- **freebee** (or any git checkout): what actually changed.
- **Eardrop**: what was discussed, decided, promised or blocked in meetings.
- **your local model**: the words you say out loud.

It is deliberately not another app. Cerq is the daily home (morning brief,
calendar, mail, model); Eardrop is the meeting memory. This script is the seam
between them.

## Run it

With the repo on this machine and Eardrop's library available:

```bash
./standup.py --repo ~/developer/freebee --author Mateo --hours 24
```

A 24-hour window looks back from now. A morning standup usually wants the
previous workday; use `--hours 36` if you start early.

It prints:

```markdown
# Standup · 2026-11-19

**Yesterday**
- Removed the header comment from the geojson validator in libs/utils as part of FRE-2531.

**Today**
- Continue FRE-2501 in fix/fre-2501-skip-in-car-dropoffs.

**Blockers**
- None.
```

`--out ~/Eardrop/standup` writes `latest.json` and `YYYY-MM-DD.md`. The JSON is
the contract other apps read:

```json
{
  "date": "2026-11-19",
  "repo": "/home/cerquetella/developer/freebee",
  "branch": "fix/fre-2501-skip-in-car-dropoffs",
  "standup": {
    "yesterday": ["..."],
    "today": ["..."],
    "blockers": []
  },
  "activity": { "commits": [] },
  "meetings": []
}
```

## Split it across machines

The freebee checkout and Eardrop's library do not have to live together.

On freebee, extract the git activity only:

```bash
./standup.py --repo /home/cerquetella/developer/freebee --author Mateo \
  --hours 24 --activity-out ~/Eardrop/standup/freebee.json --no-llm
```

On the machine with the Eardrop database and the local model:

```bash
./standup.py --activity ~/Eardrop/standup/freebee.json \
  --eardrop-db ~/.local/share/so.eardrop.app/notes.sqlite \
  --out ~/Eardrop/standup
```

Eardrop's local model settings (`local_llm_base_url`, `local_llm_model`) are
read from its database, so the script uses the same model the app does. Pass
`--model` / `--ollama-url` to override them. With no model, the facts are
printed as a deterministic fallback.

## Wire it into Cerq

Cerq already has the right shape for this: the morning brief, the calendar and
the local model. Two clean options:

1. **Let Cerq read the JSON.** Sync `~/Eardrop/standup` to Mercury, then have
   `odysseus/cerq-mail/brief.py` attach the standup to `brief.json`:

   ```python
   STANDUP = Path.home() / "Eardrop/standup/latest.json"
   if STANDUP.exists():
       b["standup"] = json.loads(STANDUP.read_text()).get("standup", {})
   ```

   Add a "Standup" section to the Morning page and, if wanted, a Glance widget.
   Cerq can then merge the three bullets with today's calendar.

2. **Let Cerq generate it.** Run the extraction on freebee into the synced
   folder, and run the generation on Mercury against the same JSON plus Eardrop's
   exported meeting data. Cerq's model writes the final text.

The second option keeps the model where Cerq's other local AI already runs.

## Where Eardrop fits

- `scripts/share-transcripts/export.py` already exports each note to
  `~/Eardrop/transcripts` every minute. That folder is ordinary files, so
  Syncthing can carry the summaries to Mercury.
- `eardrop-mcp` already exposes the notes read-only to any MCP client. For live
  questions ("what did I promise Ana?"), point Cerq's agent at it; for the
  scheduled standup, use the JSON above.

## What it reads

- `git log --all --no-merges --author=<you> --since=<window>` with file names;
  the commit subject, ticket id and touched areas are the input.
- Eardrop notes from the same window: title, summary, action items and
  decisions. The transcript is only used when a note has no summary.
- No GitHub token, no network, no meeting audio. The model is optional.

## Limits

- GitHub's repo events API needs a token with access to the `rfreebee` org; the
  checkout's git history works without it. That is why the script reads git, not
  the API.
- The standup is a draft. Read it once before pasting it into Slack.
- The `--out` JSON is the integration surface; changing its shape means changing
  Cerq too.
