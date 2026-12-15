//! Showing and hiding the popup. Linux closes the window and makes a new one on the next show
//! (Wayland can't hide a window), with the process and the unlocked vault staying up between.
//! A Mac keeps one window and hides the app, as Spotlight does, with its own global shortcut.
use crate::shared::Shared;
use eframe::egui;
use std::sync::Arc;

pub fn open_url(url: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(opener)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// The window's own close (the compositor's "kill", or the Mac's red button) only hides it.
pub fn cancel_close(ctx: &egui::Context) {
    if cfg!(target_os = "macos") {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
    }
}

/// Hides the popup now (the app has already painted an empty frame, so nothing old shows on the
/// next open).
pub fn hide_now(ctx: &egui::Context, shared: &Arc<Shared>) {
    #[cfg(target_os = "macos")]
    {
        let _ = ctx;
        mac::hide(shared);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = shared;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// Brings an open popup to the front (the hotkey pressed while another window has the focus).
#[cfg(not(target_os = "macos"))]
pub fn focus(shared: &Shared) {
    // Hyprland doesn't hand focus to a window that asks for it, but it does on its own command:
    // the Lua one (Hyprland with a Lua config), else the classic dispatcher.
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let hyprctl = |args: &[&str]| {
            std::process::Command::new("hyprctl")
                .args(args)
                .output()
                .is_ok_and(|o| {
                    let out = String::from_utf8_lossy(&o.stdout).to_lowercase();
                    o.status.success()
                        && !out.contains("error")
                        && !out.contains("unknown")
                        && !out.contains("not found")
                })
        };
        let lua = r#"hl.dispatch(hl.dsp.focus({ window = "class:^(agentum-passwords)$" }))"#;
        if hyprctl(&["eval", lua])
            || hyprctl(&["dispatch", "focuswindow", "class:^(agentum-passwords)$"])
        {
            return;
        }
    }
    if let Some(ctx) = shared.ctx.lock().unwrap().as_ref() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }
}

#[cfg(target_os = "macos")]
pub mod mac {
    use crate::shared::Shared;
    use eframe::egui;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    fn app() -> Option<objc2::rc::Retained<NSApplication>> {
        MainThreadMarker::new().map(NSApplication::sharedApplication)
    }

    pub fn hide(shared: &Shared) {
        shared.visible.store(false, Ordering::SeqCst);
        if let Some(app) = app() {
            app.hide(None);
        }
    }

    pub fn show(shared: &Shared) {
        shared.set_fresh();
        shared.visible.store(true, Ordering::SeqCst);
        if let Some(app) = app() {
            app.unhide(None);
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
        if let Some(ctx) = shared.ctx.lock().unwrap().as_ref() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.request_repaint();
        }
    }

    /// The shortcut: open it, bring it forward, or close it when it's already in front.
    pub fn toggle(shared: &Shared) {
        let active = app().is_some_and(|a| a.isActive() && !a.isHidden());
        if shared.visible.load(Ordering::SeqCst) && active {
            shared.request_close();
        } else {
            show(shared);
        }
    }

    /// Runs `f` on the main thread (AppKit only answers there).
    pub fn on_main(f: impl FnOnce() + Send + 'static) {
        dispatch2::DispatchQueue::main().exec_async(f);
    }

    /// Registers the global shortcut; it lives as long as the app.
    pub fn register_hotkey(shared: Arc<Shared>) {
        use global_hotkey::hotkey::{Code, HotKey, Modifiers};
        use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
        let wanted = crate::shared::config().hotkey;
        let hotkey = wanted
            .as_deref()
            .and_then(|s| {
                s.replace("Cmd", "Super")
                    .replace(';', "Semicolon")
                    .parse::<HotKey>()
                    .ok()
            })
            .unwrap_or_else(|| {
                HotKey::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Semicolon)
            });
        let Ok(manager) = GlobalHotKeyManager::new() else {
            eprintln!("agentum-passwords: no global shortcut (bind `agentum-passwords` yourself)");
            return;
        };
        if let Err(e) = manager.register(hotkey) {
            eprintln!("agentum-passwords: couldn't register the shortcut: {e}");
        }
        Box::leak(Box::new(manager));
        GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
            if ev.state == HotKeyState::Pressed {
                toggle(&shared);
            }
        }));
    }
}
