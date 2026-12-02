//! Putting a small window away without taking the app with it.
//!
//! A webview destroyed inside a call it made itself (the meeting prompt's
//! Start, the floating box's ✕) can abort the whole process on Linux: Start
//! crashed Eardrop with SIGABRT six seconds after the click, once the prompt's
//! close stopped being swallowed. So a window is hidden at once, and destroyed
//! a moment later on the main loop, outside anything it was doing, and only if
//! it is still hidden then (a new prompt or a reopened box is left alone).

use std::time::Duration;

use tauri::{AppHandle, Manager};

const SETTLE: Duration = Duration::from_millis(400);

pub(crate) fn retire(app: &AppHandle, label: &str) {
    let Some(window) = app.get_webview_window(label) else { return };
    let _ = window.hide();
    let app = app.clone();
    let label = label.to_string();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = handle.get_webview_window(&label) {
                if !window.is_visible().unwrap_or(true) {
                    let _ = window.destroy();
                }
            }
        });
    });
}

/// Where a desktop launch's stderr goes: `<data dir>/so.eardrop.app/logs/
/// eardrop.log`. Started from a launcher or at login, Eardrop's stderr is
/// /dev/null, so a crash left no message at all. Kept under 5 MB by moving
/// the old log aside. Only when stderr isn't a terminal.
#[cfg(target_os = "linux")]
pub(crate) fn log_stderr_to_file() {
    use std::os::fd::AsRawFd;
    if unsafe { libc::isatty(2) } == 1 {
        return;
    }
    let Some(dir) = dirs::data_dir().map(|d| d.join("so.eardrop.app").join("logs")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("eardrop.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 5 * 1024 * 1024) {
        let _ = std::fs::rename(&path, dir.join("eardrop.log.1"));
    }
    let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else { return };
    unsafe {
        libc::dup2(file.as_raw_fd(), 2);
    }
    eprintln!("==== eardrop {} started {}", env!("CARGO_PKG_VERSION"), chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
}
