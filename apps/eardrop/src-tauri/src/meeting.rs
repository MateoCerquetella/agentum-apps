//! Meeting detection. A call app taking the microphone is the signal, the same
//! one Granola-style recorders use: the capture sidecar's `mic-apps` names the
//! apps recording from a microphone (Core Audio on macOS, PulseAudio/PipeWire
//! on Linux). When one appears Eardrop offers to record, and when it lets go
//! during a recording Eardrop offers to stop. With "Record meetings
//! automatically" on it does both itself, the stop once the call has let go of
//! the microphone for a while. On Linux the offers are a floating prompt
//! (meeting_prompt.rs); on macOS, notifications.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Listener, Manager};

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
/// How long a call must have let go of the microphone before an automatic
/// recording stops: switching headsets releases it for a moment.
const AUTO_STOP_GRACE: Duration = Duration::from_secs(15);
/// The setting that records detected meetings without asking.
pub(crate) const AUTO_RECORD: &str = "auto_record_meetings";

/// One line in `<app log dir>/meeting.log`: what the detector saw and what it
/// did about it, so a call that went unnoticed can be explained afterwards.
/// The app's own stderr goes nowhere when the desktop launches it. Started
/// over past 512 KB.
pub(crate) fn log(app: &AppHandle, line: &str) {
    use std::io::Write;
    let Ok(dir) = app.path().app_log_dir() else { return };
    let path = dir.join("meeting.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 512 * 1024) {
        let _ = std::fs::remove_file(&path);
    }
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{} {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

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

/// What a prompt turns into.
#[derive(Debug, PartialEq)]
enum Plan {
    /// Record the meeting into a new note now.
    Record,
    /// Stop once the call has stayed off the microphone for the grace period.
    StopLater,
    /// Ask through the floating prompt.
    Ask(crate::meeting_prompt::Ask),
    /// Ask through a notification.
    Notify,
}

fn plan(prompt: &Prompt, auto: bool, floats: bool) -> Plan {
    use crate::meeting_prompt::Ask;
    match (prompt, auto, floats) {
        (Prompt::Start(_), true, _) => Plan::Record,
        (Prompt::Stop(_), true, _) => Plan::StopLater,
        (Prompt::Start(_), false, true) => Plan::Ask(Ask::Start),
        (Prompt::Stop(_), false, true) => Plan::Ask(Ask::Stop),
        (_, false, false) => Plan::Notify,
    }
}

fn auto_record(app: &AppHandle) -> bool {
    let state = app.state::<crate::AppState>();
    let conn = state.db.lock();
    crate::db::get_setting(&conn, AUTO_RECORD).ok().flatten().as_deref() == Some("true")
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
        // When a call let go of the microphone during an automatic recording.
        let mut released_at: Option<std::time::Instant> = None;
        loop {
            tokio::time::sleep(POLL).await;
            let Some(now) = mic_app(&app).await else { continue };
            if now.is_some() {
                released_at = None;
            }
            if released_at.is_some_and(|since| since.elapsed() >= AUTO_STOP_GRACE) {
                released_at = None;
                let phase = crate::menubar::current_phase(&app).unwrap_or(Phase::Idle);
                if matches!(phase, Phase::Recording | Phase::Paused) {
                    crate::menubar::headless_stop(&app).await;
                }
            }
            if now == current {
                continue;
            }
            let phase = crate::menubar::current_phase(&app).unwrap_or(Phase::Idle);
            let next = prompt(current.as_deref(), now.as_deref(), phase);
            let chosen = next.as_ref().map(|next| plan(next, auto_record(&app), crate::meeting_prompt::floats()));
            log(&app, &format!("microphone: {current:?} -> {now:?} while {phase:?}: {chosen:?}"));
            // A call that left before the start prompt was answered takes the
            // prompt with it.
            if now.is_none() && !matches!(phase, Phase::Recording | Phase::Paused) {
                crate::meeting_prompt::close(&app);
            }
            if let (Some(next), Some(chosen)) = (next, chosen) {
                match chosen {
                    Plan::Record => {
                        if crate::menubar::claim_start(&app) {
                            let title = crate::menubar::headless_note_title(chrono::Local::now());
                            crate::menubar::headless_start(&app, &title).await;
                        }
                    }
                    Plan::StopLater => released_at = Some(std::time::Instant::now()),
                    Plan::Ask(ask) => {
                        let (Prompt::Start(name) | Prompt::Stop(name)) = &next;
                        crate::meeting_prompt::show(&app, ask, name);
                    }
                    Plan::Notify => match &next {
                        Prompt::Start(name) => {
                            notifications::dismiss(ENDED);
                            notifications::notify(
                                &app,
                                DETECTED,
                                "Meeting detected",
                                &format!("{name} is using the microphone. Record it?"),
                                &[Action { id: "start".into(), title: "Start recording".into() }],
                            );
                        }
                        Prompt::Stop(name) => {
                            notifications::dismiss(DETECTED);
                            notifications::notify(
                                &app,
                                ENDED,
                                "Meeting ended",
                                &format!("{name} let go of the microphone. Stop recording?"),
                                &[Action { id: "stop".into(), title: "Stop recording".into() }],
                            );
                        }
                    },
                }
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
    fn automatic_recording_records_and_stops_on_its_own_and_linux_asks_in_a_floating_prompt() {
        use crate::meeting_prompt::Ask;
        let start = Prompt::Start("Zoom".into());
        let stop = Prompt::Stop("Zoom".into());
        assert_eq!(plan(&start, true, true), Plan::Record);
        assert_eq!(plan(&stop, true, false), Plan::StopLater);
        assert_eq!(plan(&start, false, true), Plan::Ask(Ask::Start));
        assert_eq!(plan(&stop, false, true), Plan::Ask(Ask::Stop));
        assert_eq!(plan(&start, false, false), Plan::Notify);
    }

    #[test]
    fn the_call_letting_go_offers_to_stop_only_while_recording() {
        assert_eq!(prompt(Some("Zoom"), None, Phase::Recording), Some(Prompt::Stop("Zoom".into())));
        assert_eq!(prompt(Some("Zoom"), None, Phase::Paused), Some(Prompt::Stop("Zoom".into())));
        assert_eq!(prompt(Some("Zoom"), None, Phase::Idle), None);
    }
}
