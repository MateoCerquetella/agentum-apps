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

/// Starting hidden (at login). A Mac takes the window off the screen rather than hiding the app:
/// winit asks macOS to bring a launching app forward, and when that lands after a hide it un-hides
/// the app again, popup and all. Bringing the app forward doesn't put back a window that's off.
pub fn hide_at_launch(ctx: &egui::Context, shared: &Arc<Shared>) {
    #[cfg(target_os = "macos")]
    {
        shared
            .visible
            .store(false, std::sync::atomic::Ordering::SeqCst);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }
    #[cfg(not(target_os = "macos"))]
    hide_now(ctx, shared);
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

    pub fn show(shared: &Arc<Shared>) {
        shared.set_fresh();
        shared.visible.store(true, Ordering::SeqCst);
        if let Some(app) = app() {
            app.unhide(None);
        }
        activate();
        if let Some(ctx) = shared.ctx.lock().unwrap().as_ref() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        shared.repaint_until_drawn();
    }

    /// Opening the app from Spotlight, Finder or Launchpad while it's hidden un-hides it without
    /// the shortcut: show the popup properly then too (fresh, drawn, Esc and clicking away close
    /// it), not the empty frame it painted before hiding.
    pub fn watch_unhide(shared: Arc<Shared>) {
        use block2::RcBlock;
        use objc2_app_kit::NSApplicationDidUnhideNotification;
        use objc2_foundation::{NSNotification, NSNotificationCenter};
        use std::ptr::NonNull;
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            if !shared.visible.load(Ordering::SeqCst) {
                show(&shared);
            }
        });
        let name = unsafe { NSApplicationDidUnhideNotification };
        let token = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                None,
                &block,
            )
        };
        // Observed for the life of the app.
        std::mem::forget(token);
    }

    /// To the front, with the keys. Both ways: macOS 14 may turn one down for an app that has no
    /// Dock icon.
    pub fn activate() {
        use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
        if let Some(app) = app() {
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
        #[allow(deprecated)]
        NSRunningApplication::currentApplication()
            .activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps);
    }

    /// The shortcut: open it, bring it forward, or close it when it's already in front.
    pub fn toggle(shared: &Arc<Shared>) {
        // Clicking away closes it, so a popup that's up is the one in front.
        if shared.visible.load(Ordering::SeqCst) {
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
        // "Cmd+Shift+\\", "Cmd+Alt+P", … (global-hotkey reads Cmd and the key's own character).
        let hotkey = wanted
            .as_deref()
            .and_then(|s| s.parse::<HotKey>().ok())
            .unwrap_or_else(|| {
                HotKey::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Backslash)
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

/// Touch ID, as Agentum Notes does it for locked notes: the master password sits in the login
/// Keychain (one item per vault), and Touch ID has to pass before it's read. The read never shows
/// the Keychain's own prompt: after an update changes the app's signature it fails instead, and
/// typing the password once saves it again.
#[cfg(target_os = "macos")]
pub mod touch {
    use crate::shared::{Shared, Status, Via, config};
    use crate::vault::Key;
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit, SearchResult};
    use security_framework::passwords::{delete_generic_password, set_generic_password};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use zeroize::Zeroizing;

    const SERVICE: &str = "dev.agentum.passwords";
    const BIOMETRICS: LAPolicy = LAPolicy::DeviceOwnerAuthenticationWithBiometrics;

    fn account(vault: &Path) -> String {
        vault.display().to_string()
    }

    fn wanted() -> bool {
        config().touch_id != Some(false)
    }

    pub fn available() -> bool {
        let ctx = unsafe { LAContext::new() };
        unsafe { ctx.canEvaluatePolicy_error(BIOMETRICS) }.is_ok()
    }

    /// Touch ID can open this vault: it's on, the Mac has it, and a password is saved (looking at
    /// the item's attributes only, which never prompts).
    pub fn ready(vault: &Path) -> bool {
        wanted()
            && available()
            && ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(SERVICE)
                .account(&account(vault))
                .load_attributes(true)
                .skip_authenticated_items(true)
                .limit(Limit::Max(1))
                .search()
                .is_ok_and(|found| !found.is_empty())
    }

    /// After the password was typed and opened the vault.
    pub fn remember(vault: &Path, password: &str) {
        if !wanted() || !available() {
            return;
        }
        let _ = delete_generic_password(SERVICE, &account(vault));
        let _ = set_generic_password(SERVICE, &account(vault), password.as_bytes());
    }

    pub fn forget(vault: &Path) {
        let _ = delete_generic_password(SERVICE, &account(vault));
    }

    fn read(vault: &Path) -> Option<Zeroizing<String>> {
        let found = ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(SERVICE)
            .account(&account(vault))
            .load_data(true)
            .skip_authenticated_items(true)
            .limit(Limit::Max(1))
            .search()
            .ok()?;
        match found.into_iter().next()? {
            SearchResult::Data(bytes) => String::from_utf8(bytes).ok().map(Zeroizing::new),
            _ => None,
        }
    }

    /// Asks for a fingerprint, then opens the vault with the saved password. Cancelling leaves
    /// the password field, as before.
    pub fn unlock(shared: &Arc<Shared>, vault: PathBuf) {
        shared.set_prompting(true);
        let me = shared.clone();
        let reply = RcBlock::new(move |ok: Bool, _err: *mut NSError| {
            let password = if ok.as_bool() { read(&vault) } else { None };
            me.set_prompting(false);
            match password {
                Some(password) => {
                    let keyfile = config().keyfile_path();
                    me.unlock(vault.clone(), Key { password, keyfile }, Via::TouchId);
                }
                None if ok.as_bool() => me.say(Status::Info(
                    "Type the password once to use Touch ID again".into(),
                )),
                None => {}
            }
            // The prompt had the keys: the popup's field takes them back.
            let shared = me.clone();
            super::mac::on_main(move || {
                super::mac::activate();
                if let Some(ctx) = shared.ctx.lock().unwrap().as_ref() {
                    ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Focus);
                }
            });
        });
        let ctx = unsafe { LAContext::new() };
        // The popup has its own password field: no "Use Password…" button on the prompt.
        unsafe { ctx.setLocalizedFallbackTitle(Some(&NSString::from_str(""))) };
        let reason = NSString::from_str("unlock your passwords");
        unsafe { ctx.evaluatePolicy_localizedReason_reply(BIOMETRICS, &reason, &reply) };
    }
}
