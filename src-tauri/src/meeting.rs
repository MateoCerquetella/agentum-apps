//! Meeting detection. A call app taking the microphone is the signal, the same
//! one Granola-style recorders use: the capture sidecar's `mic-apps` names the
//! apps recording from a microphone (Core Audio on macOS, PulseAudio/PipeWire
//! on Linux). When one appears Eardrop offers to record, and when it lets go
//! during a recording Eardrop offers to stop. It never records on its own.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Listener};

use crate::notifications::{self, Action, Response, RESPONSE_EVENT};
use crate::recording::Phase;

/// Carries the meeting app's name while a call holds the microphone, `null`
/// once it lets go. The window shows its own prompt from it.
pub(crate) const EVENT: &str = "meeting_detected";
/// Asks the window to record the meeting into a new note.
pub(crate) const START_EVENT: &str = "meeting_start";
const DETECTED: &str = "meeting-detected";
const ENDED: &str = "meeting-ended";
const POLL: Duration = Duration::from_secs(3);

#[derive(Clone, Serialize)]
struct Meeting {
    app: Option<String>,
}

#[derive(Deserialize)]
struct MicApps {
    apps: Vec<MicApp>,
}

#[derive(Deserialize)]
struct MicApp {
    name: String,
}

#[derive(Debug, PartialEq)]
enum Prompt {
    Start(String),
    Stop(String),
}

/// What a change of the app holding the microphone asks the user, if anything.
fn prompt(before: Option<&str>, now: Option<&str>, phase: Phase) -> Option<Prompt> {
    match (before, now, phase) {
        (None, Some(app), Phase::Idle) => Some(Prompt::Start(app.to_owned())),
        (Some(app), None, Phase::Recording | Phase::Paused) => Some(Prompt::Stop(app.to_owned())),
        _ => None,
    }
}

/// The app recording from a microphone now; `None` when the probe failed, so a
/// hiccup is not read as the meeting ending.
async fn mic_app(app: &AppHandle) -> Option<Option<String>> {
    let out = crate::commands::run_sidecar_cmd(app, "mic-apps").await.ok()?;
    let apps: MicApps = serde_json::from_str(out.lines().last()?).ok()?;
    Some(apps.apps.into_iter().next().map(|a| a.name))
}

pub(crate) fn spawn(app: &AppHandle) {
    let handle = app.clone();
    // A click on either notification, body or button, does what it offered.
    app.listen(RESPONSE_EVENT, move |event| {
        let Ok(response) = serde_json::from_str::<Response>(event.payload()) else { return };
        match response.id.as_str() {
            DETECTED => {
                crate::menubar::show_main_window(&handle);
                let _ = handle.emit(START_EVENT, ());
            }
            ENDED => {
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move { crate::menubar::headless_stop(&handle).await });
            }
            _ => {}
        }
    });

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut current: Option<String> = None;
        loop {
            tokio::time::sleep(POLL).await;
            let Some(now) = mic_app(&app).await else { continue };
            if now == current {
                continue;
            }
            let phase = crate::menubar::current_phase(&app).unwrap_or(Phase::Idle);
            match prompt(current.as_deref(), now.as_deref(), phase) {
                Some(Prompt::Start(name)) => {
                    notifications::dismiss(ENDED);
                    notifications::notify(
                        &app,
                        DETECTED,
                        "Meeting detected",
                        &format!("{name} is using the microphone. Record it?"),
                        &[Action { id: "start".into(), title: "Start recording".into() }],
                    );
                }
                Some(Prompt::Stop(name)) => {
                    notifications::dismiss(DETECTED);
                    notifications::notify(
                        &app,
                        ENDED,
                        "Meeting ended",
                        &format!("{name} let go of the microphone. Stop recording?"),
                        &[Action { id: "stop".into(), title: "Stop recording".into() }],
                    );
                }
                None => {}
            }
            let _ = app.emit(EVENT, Meeting { app: now.clone() });
            current = now;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_taking_the_mic_offers_to_record_only_when_idle() {
        assert_eq!(prompt(None, Some("Zoom"), Phase::Idle), Some(Prompt::Start("Zoom".into())));
        assert_eq!(prompt(None, Some("Zoom"), Phase::Recording), None);
        assert_eq!(prompt(Some("Zoom"), Some("Google Chrome"), Phase::Idle), None);
    }

    #[test]
    fn the_call_letting_go_offers_to_stop_only_while_recording() {
        assert_eq!(prompt(Some("Zoom"), None, Phase::Recording), Some(Prompt::Stop("Zoom".into())));
        assert_eq!(prompt(Some("Zoom"), None, Phase::Paused), Some(Prompt::Stop("Zoom".into())));
        assert_eq!(prompt(Some("Zoom"), None, Phase::Idle), None);
    }
}
