//! The floating live transcript: a small window that stays above the meeting
//! app while a capture runs, so the text is in view without switching to the
//! note. It opens when recording starts; the user can drag it, or hide it for
//! the rest of that take; it closes once the take is saved. Driven from
//! `commands::emit_phase`, the funnel every phase change goes through, as the
//! tray is.

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::recording::{Phase, RecordingStatus};

const LABEL: &str = "live";
const WIDTH: f64 = 380.0;
const HEIGHT: f64 = 240.0;

pub(crate) fn on_phase(app: &AppHandle, status: &RecordingStatus) {
    match (status.phase, status.note_id.as_deref()) {
        (Phase::Recording, Some(note_id)) => open(app, note_id),
        (Phase::Idle, _) => {
            if let Some(window) = app.get_webview_window(LABEL) {
                let _ = window.close();
            }
        }
        _ => {}
    }
}

/// A window that already exists, shown or hidden by the user, is left alone, so
/// a resume after a pause doesn't bring back one the user put away.
fn open(app: &AppHandle, note_id: &str) {
    if app.get_webview_window(LABEL).is_some() {
        return;
    }
    // The frontend reads which note to follow before its first render.
    let script = format!("window.__EARDROP_LIVE_NOTE__ = {};", serde_json::json!(note_id));
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if handle.get_webview_window(LABEL).is_some() {
            return;
        }
        let built = WebviewWindowBuilder::new(&handle, LABEL, WebviewUrl::App("index.html".into()))
            .title("Eardrop Live")
            .inner_size(WIDTH, HEIGHT)
            .resizable(false)
            .decorations(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .skip_taskbar(true)
            .focused(false)
            .initialization_script(&script)
            .build();
        match built {
            Ok(window) => {
                // Linux and Windows hang the app's menu bar on every window, which
                // would take a sixth of this one. macOS's menu is app-wide.
                #[cfg(not(target_os = "macos"))]
                let _ = window.remove_menu();
                place_top_right(&window);
            }
            Err(e) => eprintln!("[live] window: {e}"),
        }
    });
}

/// Top right of the screen it opened on. Wayland compositors place windows
/// themselves and ignore this; Hyprland takes a window rule instead.
fn place_top_right(window: &WebviewWindow) {
    let Ok(Some(monitor)) = window.current_monitor() else { return };
    let scale = monitor.scale_factor();
    let x = monitor.position().x + monitor.size().width as i32 - ((WIDTH + 24.0) * scale) as i32;
    let y = monitor.position().y + (64.0 * scale) as i32;
    let _ = window.set_position(PhysicalPosition::new(x, y));
}
