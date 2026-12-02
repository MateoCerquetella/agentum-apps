//! The meeting prompt as a small floating window on the screen in use: Record
//! when a call takes the microphone, Stop when it lets go. On Linux this
//! replaces both the banner inside Eardrop's own window, which only showed when
//! that window was in front, and the desktop notification, which not every
//! Linux desktop shows. macOS keeps its notification.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

use crate::recording::Phase;

const LABEL: &str = "meeting";

/// How long an unanswered prompt stays at most. A call takes the microphone
/// on its join screen, often minutes before the meeting starts, so the start
/// prompt stays until it is answered or the call lets go (meeting.rs); this is
/// only the backstop.
const LINGER: std::time::Duration = std::time::Duration::from_secs(30 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ask {
    /// A call took the microphone while nothing was recording.
    Start,
    /// The call let go of the microphone during a recording.
    Stop,
}

/// Whether this platform asks through the floating prompt.
pub(crate) fn floats() -> bool {
    cfg!(target_os = "linux")
}

/// Which prompt is the latest, so an earlier one's backstop timer never closes
/// the one that replaced it.
static SHOWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Shows the prompt, replacing any earlier one.
pub(crate) fn show(app: &AppHandle, ask: Ask, meeting_app: &str) {
    let generation = SHOWN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let boot = serde_json::json!({ "ask": ask, "app": meeting_app });
    let script = format!("window.__EARDROP_MEETING__ = {boot};");
    let handle = app.clone();
    let meeting_app = meeting_app.to_string();
    let _ = app.run_on_main_thread(move || {
        if let Some(old) = handle.get_webview_window(LABEL) {
            let _ = old.destroy();
        }
        let built = WebviewWindowBuilder::new(&handle, LABEL, WebviewUrl::App("index.html".into()))
            .title("Eardrop Meeting")
            .inner_size(460.0, 64.0)
            // Held at one size by equal limits: GTK gives a window that isn't
            // resizable its contents' natural size instead (live_window.rs).
            .resizable(cfg!(target_os = "linux"))
            .min_inner_size(460.0, 64.0)
            .max_inner_size(460.0, 64.0)
            .transparent(true)
            .decorations(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .skip_taskbar(true)
            .focused(false)
            .initialization_script(&script)
            .build();
        match built {
            Ok(window) => {
                crate::meeting::log(&handle, &format!("prompt {ask:?} for {meeting_app} opened"));
                #[cfg(not(target_os = "macos"))]
                let _ = window.remove_menu();
                // Top centre of its screen. Wayland compositors place windows
                // themselves; Hyprland takes a window rule on the title.
                if let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.outer_size()) {
                    let x = monitor.position().x + (monitor.size().width as i32 - size.width as i32) / 2;
                    let y = monitor.position().y + (48.0 * monitor.scale_factor()) as i32;
                    let _ = window.set_position(PhysicalPosition::new(x, y));
                }
                let app = handle.clone();
                let shown = window.label().to_string();
                tauri::async_runtime::spawn(async move {
                    // Where the compositor really put it, once it has mapped.
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    if let Some(w) = app.get_webview_window(&shown) {
                        let visible = w.is_visible().unwrap_or(false);
                        crate::meeting::log(&app, &format!("prompt is up: visible {visible}"));
                    }
                    tokio::time::sleep(LINGER).await;
                    if SHOWN.load(std::sync::atomic::Ordering::SeqCst) != generation {
                        return;
                    }
                    if app.get_webview_window(&shown).is_some() {
                        crate::meeting::log(&app, "prompt unanswered, closed");
                        close(&app);
                    }
                });
            }
            Err(e) => crate::meeting::log(&handle, &format!("prompt {ask:?} for {meeting_app} failed to open: {e}")),
        }
    });
}

pub(crate) fn close(app: &AppHandle) {
    crate::windows::retire(app, LABEL);
}

/// A recording starting answers "record it?", and one ending answers "stop?".
pub(crate) fn on_phase(app: &AppHandle, phase: Phase) {
    if matches!(phase, Phase::Starting | Phase::Recording | Phase::Stopping | Phase::Idle) {
        if app.get_webview_window(LABEL).is_some() {
            crate::meeting::log(app, &format!("prompt closed by {phase:?}"));
        }
        close(app);
    }
}

/// The prompt's main button: record the meeting into a new note, or stop.
// Async so the click returns to the prompt's webview at once, before the
// prompt is put away and the recording starts.
#[tauri::command]
pub async fn meeting_prompt_answer(app: AppHandle, ask: Ask) {
    crate::meeting::log(&app, &format!("prompt answered: {ask:?}"));
    close(&app);
    match ask {
        Ask::Start => {
            if crate::menubar::claim_start(&app) {
                let title = crate::menubar::headless_note_title(chrono::Local::now());
                tauri::async_runtime::spawn(async move {
                    crate::menubar::headless_start(&app, &title).await;
                });
            }
        }
        Ask::Stop => {
            tauri::async_runtime::spawn(async move { crate::menubar::headless_stop(&app).await });
        }
    }
}

/// Not now.
#[tauri::command]
pub async fn meeting_prompt_dismiss(app: AppHandle) {
    crate::meeting::log(&app, "prompt dismissed: Not now");
    close(&app);
}
