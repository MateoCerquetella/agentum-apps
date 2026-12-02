//! Notifications on Linux: the freedesktop notification daemon. There is no
//! per-app permission prompt, so the status is granted and `request` is a no-op.
//! A notification with buttons goes through `notify-send` (libnotify 0.8+),
//! which waits for the click and prints it; the plugin's banner has no buttons.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

/// The event a click on a notification is emitted as, as on macOS.
pub(crate) const RESPONSE_EVENT: &str = "notification_response";

/// What the user clicked on a notification Eardrop posted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Response {
    pub id: String,
    /// The button's id, or `None` for a click on the notification itself.
    pub action: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Authorization {
    Granted,
}

impl Authorization {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Authorization::Granted => "granted",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Action {
    pub id: String,
    pub title: String,
}

pub(crate) async fn status() -> Authorization {
    Authorization::Granted
}

pub(crate) async fn request() {}

pub(crate) fn install(_app: &AppHandle) {}

fn banner(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

pub(crate) fn notify(app: &AppHandle, id: &str, title: &str, body: &str, actions: &[Action]) {
    let Some(first) = actions.first() else { return banner(app, title, body) };
    let mut cmd = std::process::Command::new("notify-send");
    // "default" is what a click on the body sends; some daemons (mako) offer
    // nothing else, so it does what the first button does.
    cmd.args(["--app-name=Eardrop", "--icon=eardrop", "--expire-time=60000"])
        .arg(format!("--action=default={}", first.title));
    for action in actions {
        cmd.arg(format!("--action={}={}", action.id, action.title));
    }
    cmd.args(["--", title, body]);
    let spawned = cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn();
    let Ok(child) = spawned else { return banner(app, title, body) };
    let (app, id, title, body) = (app.clone(), id.to_owned(), title.to_owned(), body.to_owned());
    std::thread::spawn(move || {
        let Ok(out) = child.wait_with_output() else { return };
        // libnotify before 0.8 has no --action and refuses to show anything.
        if !out.status.success() {
            return banner(&app, &title, &body);
        }
        let clicked = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !clicked.is_empty() {
            let action = (clicked != "default").then_some(clicked);
            let _ = app.emit(RESPONSE_EVENT, Response { id, action });
        }
    });
}

pub(crate) fn dismiss(_id: &str) {}
