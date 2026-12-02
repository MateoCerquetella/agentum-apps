//! The Home dashboard's weekly brief.
//!
//! The local model writes the one thing a generic dashboard cannot: a short,
//! specific brief over the last seven days. Everything else on Home is
//! deterministic and graph-shaped: meetings, recorded hours, when the week was
//! busiest, and the action items the note summaries already carry.
//!
//! The cloud summary provider is deliberately not used here, even when it is
//! configured: the dashboard is a local-first surface, and a week of summaries
//! should not spend a cloud key.

use std::collections::{BTreeSet, HashMap};

use chrono::{Datelike, Duration, Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};

use crate::{db, sessions, AppState};

use super::summary::resolve_local_provider;

const WINDOW_DAYS: i64 = 7;
const MAX_NOTES: usize = 12;
const MAX_CONTEXT_CHARS: usize = 14_000;
const CACHE_KEY: &str = "dashboard_digest_v2";
const CACHE_TTL_MS: i64 = 6 * 60 * 60 * 1000;
/// Bump when the prompt or the schema changes, so old cached briefs are not
/// served against a new contract.
const PROMPT_VERSION: &str = "v2";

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
    pub stats: DashboardStats,
    pub days: Vec<DayStat>,
    pub hours_by_hour: Vec<HourStat>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DashboardStats {
    pub notes: usize,
    pub meetings: usize,
    pub hours: f64,
    pub people: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DayStat {
    /// `YYYY-MM-DD`, local time. The UI formats the weekday in the user's locale.
    pub date: String,
    pub meetings: usize,
    pub hours: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct HourStat {
    /// 0-23, local time.
    pub hour: u32,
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

    if snapshot.dashboard.stats.notes == 0 || snapshot.context.trim().is_empty() {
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
        "The window is the last seven days. Stats: {} notes, {} meetings, {:.1} hours, {} people.\n\nNotes:\n{}",
        snapshot.dashboard.stats.notes,
        snapshot.dashboard.stats.meetings,
        snapshot.dashboard.stats.hours,
        snapshot.dashboard.stats.people,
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
    let digest = match parse_digest(&raw) {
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
    let cutoff = now_ms() - WINDOW_DAYS * 86_400_000;
    notes.retain(|n| n.deleted_at.is_none() && n.created_at >= cutoff);
    notes.sort_by_key(|n| n.created_at);

    let session_ms = session_ms_by_note(app, &notes);
    let people = people_count(&notes);
    let stats = DashboardStats {
        notes: notes.len(),
        meetings: notes.iter().filter(|n| is_meeting(n)).count(),
        hours: round_hours(session_ms.values().sum::<u64>() as f64 / 3_600_000.0),
        people,
    };
    let days = week_days(&notes, &session_ms);
    let hours_by_hour = hours_by_hour(&notes);
    let context = note_context(&notes);
    let fingerprint = fingerprint(&workspace, &notes);

    Snapshot {
        workspace,
        fingerprint,
        dashboard: Dashboard {
            generated_at: now_ms(),
            model: String::new(),
            cached: false,
            stale: false,
            available: false,
            error: None,
            headline: String::new(),
            brief: String::new(),
            focus: String::new(),
            stats,
            days,
            hours_by_hour,
        },
        context,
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

fn session_ms_by_note(app: &AppHandle, notes: &[db::Note]) -> HashMap<String, u64> {
    let Ok(dir) = app.path().app_data_dir() else { return HashMap::new() };
    let mut out = HashMap::new();
    for note in notes {
        let recordings = sessions::recordings_dir(&dir, &note.id);
        let mut ms = 0u64;
        for (entry, _) in sessions::resolve_sessions(&recordings) {
            ms = ms.saturating_add(entry.duration_ms);
        }
        out.insert(note.id.clone(), ms);
    }
    out
}

fn round_hours(hours: f64) -> f64 {
    (hours * 10.0).round() / 10.0
}

fn people_count(notes: &[db::Note]) -> usize {
    let mut names = BTreeSet::new();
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
            names.insert(name.to_string());
        }
    }
    names.len()
}

fn week_days(notes: &[db::Note], session_ms: &HashMap<String, u64>) -> Vec<DayStat> {
    let today = Local::now().date_naive();
    (0..WINDOW_DAYS)
        .rev()
        .map(|back| {
            let day = today - Duration::days(back);
            let mut meetings = 0;
            let mut ms = 0u64;
            for note in notes {
                let Some(created) = Local.timestamp_millis_opt(note.created_at).single() else { continue };
                if created.date_naive() != day {
                    continue;
                }
                if is_meeting(note) {
                    meetings += 1;
                }
                ms = ms.saturating_add(session_ms.get(&note.id).copied().unwrap_or(0));
            }
            DayStat {
                date: format!("{:04}-{:02}-{:02}", day.year(), day.month(), day.day()),
                meetings,
                hours: round_hours(ms as f64 / 3_600_000.0),
            }
        })
        .collect()
}

fn hours_by_hour(notes: &[db::Note]) -> Vec<HourStat> {
    let mut counts = [0usize; 24];
    for note in notes.iter().filter(|n| is_meeting(n)) {
        if let Some(created) = Local.timestamp_millis_opt(note.created_at).single() {
            counts[created.hour() as usize] += 1;
        }
    }
    counts
        .into_iter()
        .enumerate()
        .map(|(hour, meetings)| HourStat { hour: hour as u32, meetings })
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
        let block = format!("### [{}] {when} — {}\n{body}\n\n", note.id, title_of(note));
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

const SYSTEM_PROMPT: &str = r#"You are Eardrop's chief of staff. The user never types notes; these meeting recaps are their memory. Write the brief they read instead.

Return ONLY one JSON object, no markdown, with exactly these keys:
{"headline": string, "brief": string, "focus": string}

Rules:
- headline: at most 12 words, specific. Never start with "Here is".
- brief: 3 or 4 sentences, at most 90 words. What was actually worked on, by whom, and what changed. No filler.
- focus: one sentence naming the single next thing the user should do.
- Use only the notes. Never invent a person, a decision, or a task.
- Write in the language most of the notes are written in."#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DigestJson {
    #[serde(default)]
    headline: String,
    #[serde(default)]
    brief: String,
    #[serde(default)]
    focus: String,
}

#[derive(Debug, Default)]
struct DigestContent {
    headline: String,
    brief: String,
    focus: String,
}

fn json_body(raw: &str) -> Result<&str, String> {
    let start = raw.find('{').ok_or("no JSON object in the reply")?;
    let end = raw.rfind('}').ok_or("the JSON object is not closed")?;
    if end <= start {
        return Err("the JSON object is empty".to_string());
    }
    Ok(&raw[start..=end])
}

fn parse_digest(raw: &str) -> Result<DigestContent, String> {
    let parsed: DigestJson =
        serde_json::from_str(json_body(raw)?).map_err(|e| format!("invalid JSON: {e}"))?;
    let mut digest = DigestContent {
        headline: clean(&parsed.headline, 140),
        brief: clean(&parsed.brief, 900),
        focus: clean(&parsed.focus, 300),
    };
    if digest.headline.is_empty() {
        digest.headline = "Your week at a glance".to_string();
    }
    if digest.brief.is_empty() {
        digest.brief = "The local model did not return a brief this time.".to_string();
    }
    Ok(digest)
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

    #[test]
    fn reads_json_through_markdown_fences_and_prose() {
        let raw = "Sure.\n```json\n{\"headline\":\"A \"}\n```\nDone.";
        assert_eq!(json_body(raw).unwrap(), "{\"headline\":\"A \"}");
        assert!(json_body("no object").is_err());
    }

    #[test]
    fn clamps_text_and_falls_back_to_a_usable_headline() {
        let digest = parse_digest(r#"{"headline":"  ","brief":"We shipped it.","focus":"Test the feed."}"#).unwrap();
        assert_eq!(digest.headline, "Your week at a glance");
        assert_eq!(digest.brief, "We shipped it.");
        assert_eq!(digest.focus, "Test the feed.");
    }

    #[test]
    fn an_unreadable_reply_is_an_error_not_an_empty_dashboard() {
        assert!(parse_digest("I could not do that.").is_err());
    }

    #[test]
    fn hourly_counts_cover_all_twenty_four_hours() {
        let empty = hours_by_hour(&[]);
        assert_eq!(empty.len(), 24);
        assert_eq!(empty[0].hour, 0);
        assert_eq!(empty[23].hour, 23);
    }
}
