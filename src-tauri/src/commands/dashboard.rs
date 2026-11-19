//! The Home dashboard's weekly brief.
//!
//! Counts are cheap and deterministic; the part that makes the dashboard worth
//! opening is the local model's read of the week: the headline, the brief, the
//! themes, what is still open, and what was decided. This module gathers the
//! last seven days of notes, asks the user's local model for one JSON object,
//! and caches it against a content fingerprint so Home opens instantly.
//!
//! The cloud summary provider is deliberately not used here, even when it is
//! configured: the dashboard is a local-first surface, and a week of summaries
//! should not spend a cloud key.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{Datelike, Duration, Local, TimeZone};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};

use crate::{db, sessions, AppState};

use super::summary::resolve_local_provider;

const WINDOW_DAYS: i64 = 7;
const MAX_NOTES: usize = 12;
const MAX_CONTEXT_CHARS: usize = 14_000;
const CACHE_KEY: &str = "dashboard_digest_v1";
const CACHE_TTL_MS: i64 = 6 * 60 * 60 * 1000;
/// Bump when the prompt or the schema changes, so old cached briefs are not
/// served against a new contract.
const PROMPT_VERSION: &str = "v1";

static GENERATING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub generated_at: i64,
    pub model: String,
    pub cached: bool,
    pub stale: bool,
    pub available: bool,
    pub error: Option<String>,
    pub headline: String,
    pub brief: String,
    pub focus: String,
    pub themes: Vec<Theme>,
    pub open_loops: Vec<DashboardLink>,
    pub decisions: Vec<DashboardLink>,
    pub people: Vec<PersonStat>,
    pub stats: DashboardStats,
    pub days: Vec<DayStat>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    pub name: String,
    pub summary: String,
    pub note_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DashboardLink {
    pub text: String,
    pub note_id: Option<String>,
    pub note_title: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PersonStat {
    pub name: String,
    pub turns: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DashboardStats {
    pub notes: usize,
    pub meetings: usize,
    pub hours: f64,
    pub people: usize,
    pub open_loops: usize,
    pub decisions: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DayStat {
    /// `YYYY-MM-DD`, local time. The UI formats the weekday in the user's locale.
    pub date: String,
    pub meetings: usize,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    fingerprint: String,
    workspace: String,
    dashboard: Dashboard,
}

struct Snapshot {
    workspace: String,
    fingerprint: String,
    dashboard: Dashboard,
    context: String,
    note_ids: BTreeSet<String>,
    note_titles: HashMap<String, String>,
}

/// The digest currently on disk, without touching the model. Home calls this
/// first so a cached dashboard paints before the slow one is ready.
#[tauri::command]
pub async fn dashboard_cached(app: AppHandle) -> Result<Option<Dashboard>, String> {
    let state: State<AppState> = app.state();
    let conn = state.db.lock();
    let workspace = super::cloud::active_workspace(&conn);
    Ok(read_cache(&conn)
        .filter(|c| c.workspace == workspace)
        .map(|mut c| {
            c.dashboard.cached = true;
            c.dashboard
        }))
}

/// Ask the local model for this week's brief. A fresh cache is returned as-is;
/// `force` skips it. Failures return the last good brief when there is one, so
/// an unreachable model never blanks the dashboard.
#[tauri::command]
pub async fn dashboard_digest(app: AppHandle, force: bool) -> Result<Dashboard, String> {
    let (workspace, notes) = {
        let state: State<AppState> = app.state();
        let conn = state.db.lock();
        let workspace = super::cloud::active_workspace(&conn);
        let notes = db::list_notes(&conn, &workspace).map_err(|e| e.to_string())?;
        (workspace, notes)
    };
    let snapshot = snapshot_from(&app, workspace, notes);

    if let Some(dashboard) = usable_cache(&app, &snapshot, force) {
        return Ok(dashboard);
    }

    // One dashboard generation at a time. A second Home mount waits here, then
    // finds the cache the first one wrote.
    let _guard = GENERATING.lock().await;
    if let Some(dashboard) = usable_cache(&app, &snapshot, force) {
        return Ok(dashboard);
    }

    if snapshot.note_ids.is_empty() || snapshot.context.trim().is_empty() {
        let mut empty = snapshot.dashboard.clone();
        empty.available = true;
        empty.generated_at = now_ms();
        empty.headline = if empty.stats.notes == 0 {
            "A quiet week".to_string()
        } else {
            "No recaps to read yet".to_string()
        };
        empty.brief = if empty.stats.notes == 0 {
            "No meetings were recorded in the last seven days.".to_string()
        } else {
            "There are notes from this week, but no transcripts or summaries for the local model to read yet.".to_string()
        };
        empty.focus = "Start a recording from Home when the next call begins.".to_string();
        cache(&app, &snapshot, &empty);
        return Ok(empty);
    }

    let provider = {
        let state: State<AppState> = app.state();
        let conn = state.db.lock();
        resolve_local_provider(&conn)
    };
    let provider = match provider {
        Ok(provider) => provider,
        Err(e) => {
            return Ok(fallback(
                &app,
                &snapshot,
                format!("The dashboard needs a local model. Pick one in Settings → Summary ({e})."),
            ))
        }
    };

    let user = format!(
        "The window is the last seven days. Stats: {} notes, {} meetings, {:.1} hours, {} people.\n\
         People (name: turns): {}\n\nNotes:\n{}",
        snapshot.dashboard.stats.notes,
        snapshot.dashboard.stats.meetings,
        snapshot.dashboard.stats.hours,
        snapshot.dashboard.stats.people,
        people_line(&snapshot.dashboard.people),
        snapshot.context,
    );
    let raw = provider.complete(SYSTEM_PROMPT, &user, |_| {}).await;
    let raw = match raw {
        Ok(raw) => raw,
        Err(e) => {
            return Ok(fallback(
                &app,
                &snapshot,
                format!("The local model couldn't write the brief: {e}"),
            ))
        }
    };
    let digest = match parse_digest(&raw, &snapshot) {
        Ok(digest) => digest,
        Err(e) => {
            return Ok(fallback(
                &app,
                &snapshot,
                format!("The local model returned something unreadable: {e}"),
            ))
        }
    };

    let mut dashboard = snapshot.dashboard.clone();
    dashboard.generated_at = now_ms();
    dashboard.model = provider.model;
    dashboard.available = true;
    dashboard.error = None;
    dashboard.cached = false;
    dashboard.stale = false;
    dashboard.headline = digest.headline;
    dashboard.brief = digest.brief;
    dashboard.focus = digest.focus;
    dashboard.themes = digest.themes;
    dashboard.open_loops = digest.open_loops;
    dashboard.decisions = digest.decisions;
    dashboard.stats.open_loops = dashboard.open_loops.len();
    dashboard.stats.decisions = dashboard.decisions.len();
    cache(&app, &snapshot, &dashboard);
    Ok(dashboard)
}

fn usable_cache(app: &AppHandle, snapshot: &Snapshot, force: bool) -> Option<Dashboard> {
    if force {
        return None;
    }
    let state: State<AppState> = app.state();
    let conn = state.db.lock();
    let cached = read_cache(&conn)?;
    if cached.workspace != snapshot.workspace || cached.fingerprint != snapshot.fingerprint {
        return None;
    }
    if now_ms() - cached.dashboard.generated_at > CACHE_TTL_MS {
        return None;
    }
    let mut dashboard = cached.dashboard;
    dashboard.cached = true;
    Some(dashboard)
}

/// The deterministic snapshot, plus the last good brief as a body when the
/// model is unavailable.
fn fallback(app: &AppHandle, snapshot: &Snapshot, error: String) -> Dashboard {
    let last = last_good(app, snapshot);
    let mut dashboard = last.clone().unwrap_or_else(|| snapshot.dashboard.clone());
    dashboard.available = false;
    dashboard.stale = last.is_some();
    dashboard.cached = last.is_some();
    dashboard.error = Some(error);
    dashboard
}

/// The most recent digest for this workspace, even when its fingerprint is
/// old. Used only after a model failure: a truthful older brief beats a blank
/// dashboard, and the frontend labels it stale.
fn last_good(app: &AppHandle, snapshot: &Snapshot) -> Option<Dashboard> {
    let state: State<AppState> = app.state();
    let conn = state.db.lock();
    let cached = read_cache(&conn)?;
    (cached.workspace == snapshot.workspace).then_some(cached.dashboard)
}

fn people_line(people: &[PersonStat]) -> String {
    if people.is_empty() {
        return "none named".to_string();
    }
    people
        .iter()
        .map(|p| format!("{}: {}", p.name, p.turns))
        .collect::<Vec<_>>()
        .join(", ")
}

fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

fn read_cache(conn: &rusqlite::Connection) -> Option<Cached> {
    let raw = db::get_setting(conn, CACHE_KEY).ok().flatten()?;
    serde_json::from_str(&raw).ok()
}

fn cache(app: &AppHandle, snapshot: &Snapshot, dashboard: &Dashboard) {
    let value = match serde_json::to_string(&Cached {
        fingerprint: snapshot.fingerprint.clone(),
        workspace: snapshot.workspace.clone(),
        dashboard: dashboard.clone(),
    }) {
        Ok(value) => value,
        Err(e) => {
            eprintln!("[dashboard] serialize cache: {e}");
            return;
        }
    };
    let state: State<AppState> = app.state();
    let conn = state.db.lock();
    if let Err(e) = db::set_setting(&conn, CACHE_KEY, &value) {
        eprintln!("[dashboard] write cache: {e}");
    }
}

fn snapshot_from(app: &AppHandle, workspace: String, mut notes: Vec<db::Note>) -> Snapshot {
    let now = Local::now();
    let cutoff = now.timestamp_millis() - WINDOW_DAYS * 86_400_000;
    notes.retain(|n| n.deleted_at.is_none() && n.created_at >= cutoff);
    notes.sort_by_key(|n| n.created_at);

    let people = people_from(&notes);
    let stats = DashboardStats {
        notes: notes.len(),
        meetings: notes.iter().filter(|n| is_meeting(n)).count(),
        hours: meeting_hours(app, &notes),
        people: people.len(),
        open_loops: 0,
        decisions: 0,
    };
    let days = week_days(&notes);
    let note_ids = notes.iter().map(|n| n.id.clone()).collect();
    let note_titles = notes
        .iter()
        .map(|n| (n.id.clone(), title_of(n)))
        .collect::<HashMap<_, _>>();
    let context = note_context(&notes);
    let fingerprint = fingerprint(&workspace, &notes);

    Snapshot {
        workspace,
        fingerprint,
        dashboard: Dashboard {
            generated_at: now.timestamp_millis(),
            model: String::new(),
            cached: false,
            stale: false,
            available: false,
            error: None,
            headline: String::new(),
            brief: String::new(),
            focus: String::new(),
            themes: Vec::new(),
            open_loops: Vec::new(),
            decisions: Vec::new(),
            people,
            stats,
            days,
        },
        context,
        note_ids,
        note_titles,
    }
}

fn is_meeting(note: &db::Note) -> bool {
    !note.transcript.trim().is_empty() || !note.summary.trim().is_empty()
}

fn title_of(note: &db::Note) -> String {
    let title = note.title.trim();
    if title.is_empty() {
        "Untitled".to_string()
    } else {
        title.to_string()
    }
}

fn meeting_hours(app: &AppHandle, notes: &[db::Note]) -> f64 {
    let Ok(dir) = app.path().app_data_dir() else { return 0.0 };
    let mut ms = 0u64;
    for note in notes {
        let recordings = sessions::recordings_dir(&dir, &note.id);
        for (entry, _) in sessions::resolve_sessions(&recordings) {
            ms = ms.saturating_add(entry.duration_ms);
        }
    }
    (ms as f64 / 3_600_000.0 * 10.0).round() / 10.0
}

fn people_from(notes: &[db::Note]) -> Vec<PersonStat> {
    let mut turns: BTreeMap<String, usize> = BTreeMap::new();
    for note in notes {
        for raw in note.transcript.lines() {
            let line = raw.trim_start();
            let Some((name, _)) = line.split_once(": ") else { continue };
            let name = name.trim();
            if name.is_empty()
                || name.chars().count() > 40
                || name == "You"
                || name == "Call"
                || name.starts_with("Speaker ")
            {
                continue;
            }
            *turns.entry(name.to_string()).or_default() += 1;
        }
    }
    let mut out = turns
        .into_iter()
        .map(|(name, turns)| PersonStat { name, turns })
        .collect::<Vec<_>>();
    out.sort_by(|a, b| b.turns.cmp(&a.turns).then_with(|| a.name.cmp(&b.name)));
    out
}

fn week_days(notes: &[db::Note]) -> Vec<DayStat> {
    let today = Local::now().date_naive();
    (0..WINDOW_DAYS)
        .rev()
        .map(|back| {
            let day = today - Duration::days(back);
            let meetings = notes
                .iter()
                .filter(|n| {
                    Local
                        .timestamp_millis_opt(n.created_at)
                        .single()
                        .map(|d| d.date_naive() == day)
                        .unwrap_or(false)
                        && is_meeting(n)
                })
                .count();
            DayStat {
                date: format!("{:04}-{:02}-{:02}", day.year(), day.month(), day.day()),
                meetings,
            }
        })
        .collect()
}

fn note_context(notes: &[db::Note]) -> String {
    let mut out = String::new();
    let start = notes.len().saturating_sub(MAX_NOTES);
    for note in &notes[start..] {
        let body = if !note.summary.trim().is_empty() {
            note.summary.trim()
        } else {
            note.transcript.trim()
        };
        if body.is_empty() {
            continue;
        }
        let body = truncate(body, 1800);
        let when = Local
            .timestamp_millis_opt(note.created_at)
            .single()
            .map(|d| d.format("%a %d %b %H:%M").to_string())
            .unwrap_or_default();
        let block = format!(
            "### [{}] {when} — {}\n{body}\n\n",
            note.id,
            title_of(note)
        );
        if out.chars().count() + block.chars().count() > MAX_CONTEXT_CHARS {
            continue;
        }
        out.push_str(&block);
    }
    out
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn fingerprint(workspace: &str, notes: &[db::Note]) -> String {
    let mut hash = Sha256::new();
    hash.update(PROMPT_VERSION.as_bytes());
    hash.update(workspace.as_bytes());
    hash.update(Local::now().format("%Y-%m-%d").to_string().as_bytes());
    for note in notes {
        hash.update(note.id.as_bytes());
        hash.update(note.updated_at.to_le_bytes());
        hash.update(note.summary.as_bytes());
        hash.update(note.transcript.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

const SYSTEM_PROMPT: &str = r#"You are Eardrop's chief of staff. The user never types notes; these meeting recaps are their memory. Write the dashboard they read instead: what happened, what matters, and what is still open.

Return ONLY one JSON object, no markdown, with exactly these keys:
{"headline": string, "brief": string, "focus": string, "themes": [{"name": string, "summary": string, "noteIds": [string]}], "openLoops": [{"text": string, "noteId": string}], "decisions": [{"text": string, "noteId": string}]}

Rules:
- headline: at most 12 words, specific. Never start with "Here is".
- brief: 3 or 4 sentences, at most 90 words. What was actually worked on, by whom, and what changed. No filler.
- focus: one sentence naming the single next thing the user should do.
- themes: 2 to 4. Each is a project or thread, with a one-sentence summary. noteIds must be ids from the notes below, in square brackets.
- openLoops: at most 6. Things waiting on the user or unresolved. Use only the notes.
- decisions: at most 6. Something that was actually settled. Use only the notes.
- Never invent a note id, a person, a decision, or a task.
- Write in the language most of the notes are written in.
- If a list has nothing real, return an empty array."#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DigestJson {
    #[serde(default)]
    headline: String,
    #[serde(default)]
    brief: String,
    #[serde(default)]
    focus: String,
    #[serde(default)]
    themes: Option<Vec<ThemeJson>>,
    #[serde(default, alias = "open_loops")]
    open_loops: Option<Vec<LinkJson>>,
    #[serde(default)]
    decisions: Option<Vec<LinkJson>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThemeJson {
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default, alias = "note_ids")]
    note_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkJson {
    #[serde(default)]
    text: String,
    #[serde(default, alias = "note_id")]
    note_id: Option<String>,
}

#[derive(Debug, Default)]
struct DigestContent {
    headline: String,
    brief: String,
    focus: String,
    themes: Vec<Theme>,
    open_loops: Vec<DashboardLink>,
    decisions: Vec<DashboardLink>,
}

fn json_body(raw: &str) -> Result<&str, String> {
    let start = raw.find('{').ok_or("no JSON object in the reply")?;
    let end = raw.rfind('}').ok_or("the JSON object is not closed")?;
    if end <= start {
        return Err("the JSON object is empty".to_string());
    }
    Ok(&raw[start..=end])
}

fn parse_digest(raw: &str, snapshot: &Snapshot) -> Result<DigestContent, String> {
    let parsed: DigestJson =
        serde_json::from_str(json_body(raw)?).map_err(|e| format!("invalid JSON: {e}"))?;
    let mut digest = DigestContent {
        headline: clean(&parsed.headline, 140),
        brief: clean(&parsed.brief, 900),
        focus: clean(&parsed.focus, 300),
        ..Default::default()
    };
    if digest.headline.is_empty() {
        digest.headline = "Your week at a glance".to_string();
    }
    if digest.brief.is_empty() {
        digest.brief = "The local model did not return a brief this time.".to_string();
    }
    for theme in parsed.themes.unwrap_or_default().into_iter().take(4) {
        let name = clean(&theme.name, 70);
        let summary = clean(&theme.summary, 260);
        if name.is_empty() {
            continue;
        }
        let mut note_ids = Vec::new();
        for id in theme.note_ids {
            if snapshot.note_ids.contains(&id) && !note_ids.contains(&id) {
                note_ids.push(id);
            }
        }
        digest.themes.push(Theme { name, summary, note_ids });
    }
    digest.open_loops = links(parsed.open_loops, snapshot);
    digest.decisions = links(parsed.decisions, snapshot);
    Ok(digest)
}

fn links(items: Option<Vec<LinkJson>>, snapshot: &Snapshot) -> Vec<DashboardLink> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in items.unwrap_or_default().into_iter().take(6) {
        let text = clean(&item.text, 260);
        if text.is_empty() || !seen.insert(text.to_lowercase()) {
            continue;
        }
        let note_id = item
            .note_id
            .filter(|id| snapshot.note_ids.contains(id));
        let note_title = note_id
            .as_ref()
            .and_then(|id| snapshot.note_titles.get(id).cloned());
        out.push(DashboardLink { text, note_id, note_title });
    }
    out
}

fn clean(text: &str, max: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Snapshot {
        let mut note_ids = BTreeSet::new();
        note_ids.insert("n1".to_string());
        note_ids.insert("n2".to_string());
        let mut note_titles = HashMap::new();
        note_titles.insert("n1".to_string(), "One".to_string());
        note_titles.insert("n2".to_string(), "Two".to_string());
        Snapshot {
            workspace: String::new(),
            fingerprint: String::new(),
            dashboard: Dashboard::default(),
            context: String::new(),
            note_ids,
            note_titles,
        }
    }

    #[test]
    fn reads_json_through_markdown_fences_and_prose() {
        let raw = "Sure.\n```json\n{\"headline\":\"A \"}\n```\nDone.";
        assert_eq!(json_body(raw).unwrap(), "{\"headline\":\"A \"}");
        assert!(json_body("no object").is_err());
    }

    #[test]
    fn keeps_only_known_note_ids_and_caps_the_lists() {
        let raw = r#"{
          "headline": "  Shipping the calendar  ",
          "brief": "We shipped it.",
          "focus": "Test the feed.",
          "themes": [{"name": "Calendar", "summary": "Feed work", "noteIds": ["n1", "nope", "n1"]}],
          "openLoops": [{"text": "Verify the feed", "noteId": "n1"}, {"text": "Verify the feed", "noteId": "n2"}, {"text": "Unknown", "noteId": "nope"}],
          "decisions": [{"text": "Use ICS", "noteId": "n2"}]
        }"#;
        let digest = parse_digest(raw, &snapshot()).unwrap();
        assert_eq!(digest.headline, "Shipping the calendar");
        assert_eq!(digest.themes[0].note_ids, ["n1"]);
        assert_eq!(digest.open_loops.len(), 2, "one duplicate is dropped");
        assert_eq!(digest.open_loops[1].note_id, None, "unknown ids lose the link");
        assert_eq!(digest.decisions[0].note_title.as_deref(), Some("Two"));
    }

    #[test]
    fn an_unreadable_reply_is_an_error_not_an_empty_dashboard() {
        assert!(parse_digest("I could not do that.", &snapshot()).is_err());
        assert!(parse_digest(r#"{"headline": "ok", "themes": null}"#, &snapshot()).is_ok());
    }
}
