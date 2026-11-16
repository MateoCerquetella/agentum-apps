//! The floating live transcript. A see-through box opens in the middle of the
//! screen when recording starts and stays above the meeting app; the user can
//! drag it and resize it. Hide shrinks it to a small bar at the bottom, and the
//! bar brings it back. Both go away when the recording stops. Driven from `commands::emit_phase`, the funnel every
//! phase change goes through, as the tray is.
//!
//! Wayland compositors place windows themselves, so there the middle and the
//! bottom come from the compositor: Hyprland centres a floating window, and a
//! window rule on the pill's title moves it down. Elsewhere they are placed
//! here.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::recording::{Phase, RecordingStatus};

const CARD: &str = "live";
const PILL: &str = "live-pill";

/// The take the windows follow. Kept here because the pill can open long after
/// the take began, and it has to start with the right phase and time.
struct Live {
    note_id: Option<String>,
    phase: Phase,
    clock: Clock,
}

static LIVE: Mutex<Live> = Mutex::new(Live {
    note_id: None,
    phase: Phase::Idle,
    clock: Clock { active_since: None, active_accum_ms: 0 },
});

fn live() -> std::sync::MutexGuard<'static, Live> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The take's recording time, kept as the main window's store keeps it: time
/// banked from earlier stretches plus, while recording, when the current
/// stretch began (Unix ms).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Clock {
    active_since: Option<u64>,
    active_accum_ms: u64,
}

impl Clock {
    fn apply(&mut self, phase: Phase, now: u64) {
        match phase {
            Phase::Recording => {
                self.active_since.get_or_insert(now);
            }
            Phase::Idle => *self = Clock::default(),
            Phase::Starting => {}
            _ => {
                if let Some(since) = self.active_since.take() {
                    self.active_accum_ms += now.saturating_sub(since);
                }
            }
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn on_phase(app: &AppHandle, status: &RecordingStatus) {
    let mut take = live();
    take.clock.apply(status.phase, now_ms());
    take.phase = status.phase;
    match (status.phase, status.note_id.as_deref()) {
        (Phase::Recording, Some(note_id)) => {
            take.note_id = Some(note_id.to_string());
            drop(take);
            open(app);
        }
        // Over once the user stops it: the transcript's tail and the speaker
        // pass have the note to themselves.
        (Phase::Stopping | Phase::Diarizing | Phase::Idle, _) => {
            take.note_id = None;
            drop(take);
            for label in [CARD, PILL] {
                if let Some(window) = app.get_webview_window(label) {
                    let _ = window.close();
                }
            }
        }
        _ => {}
    }
}

/// The card, unless the take already has a window: a resume after a pause
/// keeps whichever one the user left.
fn open(app: &AppHandle) {
    if app.get_webview_window(CARD).is_some() || app.get_webview_window(PILL).is_some() {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if handle.get_webview_window(CARD).is_none() && handle.get_webview_window(PILL).is_none() {
            if let Err(e) = build(&handle, CARD) {
                eprintln!("[live] card: {e}");
            }
        }
    });
}

/// Hide on the card: the pill takes its place at the bottom.
#[tauri::command]
pub fn live_window_collapse(app: AppHandle) {
    swap(&app, CARD, PILL);
}

/// The pill's expand: the card comes back in the middle.
#[tauri::command]
pub fn live_window_expand(app: AppHandle) {
    swap(&app, PILL, CARD);
}

fn swap(app: &AppHandle, from: &'static str, to: &'static str) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if live().note_id.is_none() {
            return; // the take ended meanwhile
        }
        let shown = match handle.get_webview_window(to) {
            Some(window) => {
                place(&window, to);
                window.show().is_ok()
            }
            None => build(&handle, to).map_err(|e| eprintln!("[live] {to}: {e}")).is_ok(),
        };
        if shown {
            if let Some(window) = handle.get_webview_window(from) {
                let _ = window.hide();
            }
        }
    });
}

fn build(app: &AppHandle, label: &'static str) -> tauri::Result<WebviewWindow> {
    let pill = label == PILL;
    let boot = {
        let take = live();
        serde_json::json!({
            "view": if pill { "pill" } else { "card" },
            "noteId": take.note_id,
            "phase": take.phase,
            "clock": take.clock,
        })
    };
    // The frontend reads which note and view before its first render.
    let script = format!("window.__EARDROP_LIVE__ = {boot};");
    let (title, width, height) = if pill {
        ("Eardrop Live Pill", 240.0, 28.0)
    } else {
        ("Eardrop Live", 420.0, 380.0)
    };
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(title)
        .inner_size(width, height)
        // The page draws its own see-through glass.
        .transparent(true);
    let builder = if pill {
        // GTK sizes a window that isn't resizable to its contents' natural
        // size, not the size asked for: the bar came out square. A resizable
        // window held at one size by equal limits is the size asked for.
        builder
            .resizable(cfg!(target_os = "linux"))
            .min_inner_size(width, height)
            .max_inner_size(width, height)
    } else {
        // The box is the user's to resize, down to a size its controls fit.
        builder.resizable(true).min_inner_size(280.0, 200.0)
    };
    let window = builder
        .decorations(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .focused(false)
        .initialization_script(&script)
        .build()?;
    // Linux and Windows hang the app's menu bar on every window, which would
    // take a sixth of the card and all of the pill. macOS's menu is app-wide.
    #[cfg(not(target_os = "macos"))]
    let _ = window.remove_menu();
    place(&window, label);
    Ok(window)
}

/// The card in the middle of the screen it is on, the pill at the bottom.
fn place(window: &WebviewWindow, label: &str) {
    if label == CARD {
        let _ = window.center();
        return;
    }
    let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.outer_size()) else {
        return;
    };
    let margin = (10.0 * monitor.scale_factor()) as i32;
    let x = monitor.position().x + (monitor.size().width as i32 - size.width as i32) / 2;
    let y = monitor.position().y + monitor.size().height as i32 - size.height as i32 - margin;
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_counts_only_recording_time_and_restarts_with_the_next_take() {
        let mut clock = Clock::default();
        clock.apply(Phase::Starting, 0);
        clock.apply(Phase::Recording, 1_000);
        clock.apply(Phase::Recording, 5_000); // a repeat doesn't restart the stretch
        clock.apply(Phase::Paused, 11_000);
        assert_eq!(clock, Clock { active_since: None, active_accum_ms: 10_000 });
        clock.apply(Phase::Recording, 20_000);
        clock.apply(Phase::Stopping, 25_000);
        clock.apply(Phase::Diarizing, 40_000);
        assert_eq!(clock, Clock { active_since: None, active_accum_ms: 15_000 });
        clock.apply(Phase::Idle, 50_000);
        assert_eq!(clock, Clock::default());
    }
}
