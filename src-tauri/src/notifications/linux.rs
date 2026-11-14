//! Notifications on Linux: the freedesktop notification daemon through
//! `tauri-plugin-notification`. There is no per-app permission prompt, so the
//! status is granted and `request` is a no-op.

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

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

pub(crate) fn notify(app: &AppHandle, _id: &str, title: &str, body: &str, _actions: &[Action]) {
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .show();
}

pub(crate) fn dismiss(_id: &str) {}
