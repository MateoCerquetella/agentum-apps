//! Action items and decisions while the call is still on. Every couple of
//! minutes of a live recording, the local model reads what was said since its
//! last look, with the list so far, and returns the list updated; the floating
//! box (LiveWindow.tsx) shows it.
//!
//! It runs on the CPU: during a call the GPU belongs to Whisper, and a model
//! loaded beside it can run the card out of memory. On the user's 8-core Ryzen
//! the 9B model took 124 s for 1,900 tokens on every core, so it reads only
//! the new text, on six threads, and unloads after each look rather than
//! holding 6 GB of RAM through the call.

use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::recording::Phase;
use crate::{db, AppState};

/// The setting that turns it off ("false"); on by default.
pub(crate) const SETTING: &str = "live_action_items";
/// How long between looks.
const INTERVAL: Duration = Duration::from_secs(120);
/// Less new text than this waits for the next look.
const MIN_NEW_CHARS: usize = 300;
/// At most this much new text in one look (about 1,000 tokens).
const MAX_NEW_CHARS: usize = 4000;
/// A list longer than this keeps its latest items.
const MAX_ITEMS: usize = 8;

/// The note a look loop is running for, so a resume doesn't start a second one.
static RUNNING: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub actions: Vec<String>,
    pub decisions: Vec<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LiveNotes {
    note_id: String,
    actions: Vec<String>,
    decisions: Vec<String>,
}

/// Starts the looks for a recording that just began, when it is on and a local
/// model is set up.
pub(crate) fn on_phase(app: &AppHandle, phase: Phase, note_id: Option<&str>) {
    let (Phase::Recording, Some(note_id)) = (phase, note_id) else { return };
    {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if running.as_deref() == Some(note_id) {
            return;
        }
        *running = Some(note_id.to_string());
    }
    let app = app.clone();
    let note_id = note_id.to_string();
    tauri::async_runtime::spawn(async move {
        run(&app, &note_id).await;
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if running.as_deref() == Some(note_id.as_str()) {
            *running = None;
        }
    });
}

fn still_recording(app: &AppHandle, note_id: &str) -> bool {
    let live = matches!(crate::menubar::current_phase(app), Some(Phase::Recording | Phase::Paused));
    live && app.state::<AppState>().recording.lock().note_id.as_deref() == Some(note_id)
}

async fn run(app: &AppHandle, note_id: &str) {
    let mut seen = 0usize;
    let mut notes = Notes::default();
    loop {
        tokio::time::sleep(INTERVAL).await;
        if !still_recording(app, note_id) {
            return;
        }
        let (enabled, llm, transcript) = {
            let state = app.state::<AppState>();
            let enabled = {
                let conn = state.db.lock();
                db::get_setting(&conn, SETTING).ok().flatten().as_deref() != Some("false")
            };
            let llm = crate::commands::local_llm(&state);
            let conn = state.db.lock();
            (enabled, llm, db::get_note(&conn, note_id).map(|n| n.transcript).unwrap_or_default())
        };
        let (true, Some((base_url, model))) = (enabled, llm) else { return };
        let Some(new) = new_text(&transcript, seen) else { continue };
        match look(&base_url, &model, &notes, new).await {
            Ok(next) => {
                seen = transcript.len();
                notes = next;
                let _ = app.emit(
                    "live_notes",
                    LiveNotes { note_id: note_id.to_string(), actions: notes.actions.clone(), decisions: notes.decisions.clone() },
                );
            }
            Err(e) => eprintln!("[live notes] {e}"),
        }
    }
}

/// What was said since `seen` bytes, its last MAX_NEW_CHARS, once there is
/// enough of it.
fn new_text(transcript: &str, seen: usize) -> Option<&str> {
    let new = transcript.get(seen..)?;
    if new.trim().len() < MIN_NEW_CHARS {
        return None;
    }
    let mut start = new.len().saturating_sub(MAX_NEW_CHARS);
    while !new.is_char_boundary(start) {
        start += 1;
    }
    Some(&new[start..])
}

async fn look(base_url: &str, model: &str, notes: &Notes, new: &str) -> anyhow::Result<Notes> {
    let api = crate::openai::ollama_native_url(base_url).ok_or_else(|| anyhow::anyhow!("not an Ollama server: {base_url}"))?;
    let prompt = format!(
        "You keep the running list of action items (who will do what) and decisions from a meeting that is \
         still going on. The list so far:\n{}\n\nWhat was said since then:\n{new}\n\nReturn the whole list, \
         updated, as JSON {{\"actions\": [...], \"decisions\": [...]}}. Short phrases, only what was actually \
         said; keep earlier items unless they were taken back.",
        serde_json::to_string(notes)?
    );
    let body = serde_json::json!({
        "model": model,
        "stream": false,
        "think": false,
        "format": "json",
        "keep_alive": 0,
        "messages": [{ "role": "user", "content": prompt }],
        "options": { "num_gpu": 0, "num_thread": 6, "num_ctx": 4096, "temperature": 0 },
    });
    let reply: serde_json::Value = reqwest::Client::builder()
        .timeout(Duration::from_secs(600))
        .build()?
        .post(format!("{api}/chat"))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let content = reply["message"]["content"].as_str().unwrap_or_default();
    Ok(parse(content))
}

/// The model's list, trimmed and capped. Anything unreadable is an empty list.
fn parse(content: &str) -> Notes {
    let mut notes: Notes = serde_json::from_str(content).unwrap_or_default();
    for list in [&mut notes.actions, &mut notes.decisions] {
        list.retain(|item| !item.trim().is_empty());
        for item in list.iter_mut() {
            *item = item.trim().to_string();
        }
        if list.len() > MAX_ITEMS {
            list.drain(..list.len() - MAX_ITEMS);
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_reads_only_what_is_new_and_waits_for_enough_of_it() {
        let transcript = "a".repeat(1000);
        assert_eq!(new_text(&transcript, 900), None, "100 new characters wait");
        assert_eq!(new_text(&transcript, 500).map(str::len), Some(500));
        let long = "é".repeat(5000); // two bytes each: the cut lands on a character
        assert!(new_text(&long, 0).is_some_and(|t| t.len() <= MAX_NEW_CHARS));
        assert_eq!(new_text(&transcript, 2000), None, "a shorter transcript than seen reads nothing");
    }

    #[test]
    fn the_models_list_is_trimmed_capped_and_never_fails() {
        let notes = parse(r#"{"actions": [" Ana sends the deck ", "", "x1","x2","x3","x4","x5","x6","x7","x8"], "decisions": ["Ship Friday"]}"#);
        assert_eq!(notes.actions.len(), MAX_ITEMS);
        assert_eq!(notes.actions.last().map(String::as_str), Some("x8"));
        assert_eq!(notes.decisions, ["Ship Friday"]);
        assert_eq!(parse("not json"), Notes::default());
        assert_eq!(parse(r#"{"actions": ["only this"]}"#).actions, ["only this"]);
    }
}
