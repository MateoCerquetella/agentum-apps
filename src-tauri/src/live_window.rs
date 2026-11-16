//! The floating live transcript. A see-through box opens in the middle of the
//! screen when recording starts and stays above the meeting app; the user can
//! drag it and resize it. Hide tucks it into a small tab at the bottom centre,
//! and the tab brings it back. Close puts it away for the rest of the take;
//! the note's recording header and the tray bring it back. Both go away when
//! the recording stops. Driven from `commands::emit_phase`, the funnel every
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
const CARD_TITLE: &str = "Eardrop Live";

/// Where the box was left and how big ("x,y" and "w,h"), so the next take opens
/// it the same way.
const SPOT: &str = "live_box_spot";
const SIZE: &str = "live_box_size";

/// The take the windows follow. Kept here because the pill can open long after
/// the take began, and it has to start with the right phase and time.
struct Live {
    note_id: Option<String>,
    phase: Phase,
    clock: Clock,
    /// The user closed the windows for this take: a resume after a pause must
    /// not bring them back. Asking for them again clears it.
    dismissed: bool,
}

static LIVE: Mutex<Live> = Mutex::new(Live {
    note_id: None,
    phase: Phase::Idle,
    clock: Clock { active_since: None, active_accum_ms: 0 },
    dismissed: false,
});

/// What a phase change does to the windows.
#[derive(Debug, PartialEq)]
enum Action {
    Open,
    Close,
    Nothing,
}

impl Live {
    fn apply(&mut self, phase: Phase, note_id: Option<&str>, now: u64) -> Action {
        self.clock.apply(phase, now);
        self.phase = phase;
        match (phase, note_id) {
            (Phase::Recording, Some(note_id)) => {
                self.note_id = Some(note_id.to_string());
                if self.dismissed {
                    Action::Nothing
                } else {
                    Action::Open
                }
            }
            // Over once the user stops it: the transcript's tail and the
            // speaker pass have the note to themselves.
            (Phase::Stopping | Phase::Diarizing | Phase::Idle, _) => {
                self.note_id = None;
                self.dismissed = false;
                Action::Close
            }
            _ => Action::Nothing,
        }
    }
}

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
    let action = live().apply(status.phase, status.note_id.as_deref(), now_ms());
    match action {
        Action::Open => open(app),
        Action::Close => close_all(app),
        Action::Nothing => {}
    }
}

fn close_all(app: &AppHandle) {
    remember(app);
    for label in [CARD, PILL] {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.close();
        }
    }
}

/// The ✕ on the box: put the windows away for the rest of this take.
#[tauri::command]
pub fn live_window_close(app: AppHandle) {
    live().dismissed = true;
    close_all(&app);
}

/// Bring the box back in the middle, from wherever the take's windows are:
/// closed, tucked into the tab, or already open. Does nothing between takes.
pub fn show(app: &AppHandle) {
    {
        let mut take = live();
        if take.note_id.is_none() {
            return;
        }
        take.dismissed = false;
    }
    if app.get_webview_window(CARD).is_none() && app.get_webview_window(PILL).is_none() {
        open(app);
    } else {
        swap(app, PILL, CARD);
    }
}

/// The note's recording header asks for the box back.
#[tauri::command]
pub fn live_window_show(app: AppHandle) {
    show(&app);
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
        if from == CARD {
            remember(&handle);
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
        ("Eardrop Live Pill", 120.0, 18.0)
    } else {
        let (w, h) = remembered(app, SIZE).unwrap_or((420.0, 380.0));
        (CARD_TITLE, w.clamp(280.0, 2400.0), h.clamp(200.0, 1600.0))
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

/// The box where it was last left, else in the middle of the screen it is on;
/// the tab at the bottom.
fn place(window: &WebviewWindow, label: &str) {
    if label == CARD {
        let spot = remembered(window.app_handle(), SPOT).map(|(x, y)| (x as i32, y as i32));
        if hypr::present() {
            // Hyprland's rule centres it as it maps; then it goes back to its spot.
            if let Some(spot) = spot.filter(|&spot| hypr::on_screen(spot)) {
                std::thread::spawn(move || {
                    for _ in 0..20 {
                        if hypr::spot(CARD_TITLE).is_some() {
                            hypr::move_to(CARD_TITLE, spot);
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                });
            }
            return;
        }
        match spot {
            Some((x, y)) if cfg!(target_os = "macos") => {
                let _ = window.set_position(PhysicalPosition::new(x, y));
            }
            _ => {
                let _ = window.center();
            }
        }
        return;
    }
    let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.outer_size()) else {
        return;
    };
    // Flush with the bottom edge, so only the tab shows.
    let x = monitor.position().x + (monitor.size().width as i32 - size.width as i32) / 2;
    let y = monitor.position().y + monitor.size().height as i32 - size.height as i32;
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

/// Keeps the box's size and spot before it hides or closes. On Hyprland the
/// spot comes from the compositor: a Wayland window doesn't know where it is.
fn remember(app: &AppHandle) {
    let Some(window) = app.get_webview_window(CARD) else { return };
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    let size = window.inner_size().ok().map(|s| s.to_logical::<f64>(scale));
    let spot = if hypr::present() {
        hypr::spot(CARD_TITLE)
    } else if cfg!(target_os = "macos") {
        window.outer_position().ok().map(|p| (p.x, p.y))
    } else {
        None
    };
    let state = app.state::<crate::AppState>();
    let conn = state.db.lock();
    if let Some(size) = size {
        let _ = crate::db::set_setting(&conn, SIZE, &format!("{:.0},{:.0}", size.width, size.height));
    }
    if let Some((x, y)) = spot {
        let _ = crate::db::set_setting(&conn, SPOT, &format!("{x},{y}"));
    }
}

/// A remembered "a,b" pair.
fn remembered(app: &AppHandle, key: &str) -> Option<(f64, f64)> {
    let state = app.state::<crate::AppState>();
    let conn = state.db.lock();
    parse_pair(&crate::db::get_setting(&conn, key).ok()??)
}

fn parse_pair(text: &str) -> Option<(f64, f64)> {
    let (a, b) = text.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// Hyprland, through hyprctl: where this app's window is, and moving it there
/// again. Wayland gives a client neither.
mod hypr {
    use std::process::Command;

    pub fn present() -> bool {
        cfg!(target_os = "linux") && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
    }

    fn json(args: &[&str]) -> Option<serde_json::Value> {
        let out = Command::new("hyprctl").args(args).output().ok()?;
        serde_json::from_slice(&out.stdout).ok()
    }

    /// The top-left of this process's window titled `title`, in layout pixels.
    pub fn spot(title: &str) -> Option<(i32, i32)> {
        let me = std::process::id() as u64;
        json(&["clients", "-j"])?.as_array()?.iter().find_map(|c| {
            (c["title"] == title && c["pid"].as_u64() == Some(me))
                .then(|| Some((c["at"][0].as_i64()? as i32, c["at"][1].as_i64()? as i32)))
                .flatten()
        })
    }

    /// Whether a spot is still on a monitor, so a window isn't sent off screen
    /// after a monitor went away.
    pub fn on_screen((x, y): (i32, i32)) -> bool {
        let Some(monitors) = json(&["monitors", "-j"]) else { return false };
        monitors.as_array().is_some_and(|ms| {
            ms.iter().any(|m| {
                let (mx, my) = (m["x"].as_i64().unwrap_or(0) as i32, m["y"].as_i64().unwrap_or(0) as i32);
                let (w, h) = (m["width"].as_i64().unwrap_or(0) as i32, m["height"].as_i64().unwrap_or(0) as i32);
                x + 40 >= mx && x + 40 < mx + w && y + 40 >= my && y + 40 < my + h
            })
        })
    }

    pub fn move_to(title: &str, (x, y): (i32, i32)) {
        let dispatch = format!("hl.dsp.window.move({{ x = {x}, y = {y}, window = \"title:^({title})$\" }})");
        let _ = Command::new("hyprctl").args(["dispatch", &dispatch]).output();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take() -> Live {
        Live { note_id: None, phase: Phase::Idle, clock: Clock::default(), dismissed: false }
    }

    #[test]
    fn a_remembered_pair_is_read_back_and_nonsense_is_not() {
        assert_eq!(parse_pair("612, 340"), Some((612.0, 340.0)));
        assert_eq!(parse_pair("-20,15"), Some((-20.0, 15.0)));
        assert_eq!(parse_pair("612"), None);
        assert_eq!(parse_pair("a,b"), None);
    }

    #[test]
    fn a_closed_box_stays_closed_for_the_take_and_comes_back_with_the_next() {
        let mut live = take();
        assert_eq!(live.apply(Phase::Recording, Some("n1"), 0), Action::Open);
        live.dismissed = true; // the ✕
        assert_eq!(live.apply(Phase::Paused, Some("n1"), 10), Action::Nothing);
        assert_eq!(live.apply(Phase::Recording, Some("n1"), 20), Action::Nothing, "a resume keeps it closed");
        assert_eq!(live.apply(Phase::Stopping, Some("n1"), 30), Action::Close);
        assert!(!live.dismissed && live.note_id.is_none());
        assert_eq!(live.apply(Phase::Recording, Some("n2"), 40), Action::Open, "the next take opens it again");
    }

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
