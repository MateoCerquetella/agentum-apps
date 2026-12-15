//! What outlives one window: the unlocked vault, the clipboard, the settings, and the timers that
//! clear the clipboard and lock the vault when it sits idle.
use crate::vault::{Draft, Key, Vault};
use eframe::egui;
use keepass::db::EntryId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};
use zeroize::Zeroizing;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Config {
    /// The .kdbx file. Found on its own in the usual Syncthing folders when unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    /// A key file, for a vault that uses one besides (or instead of) the password.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyfile: Option<String>,
    /// Agentum's look: "glance" (the default) or "studio".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// "system" (the default), "light" or "dark".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Lock after this many idle minutes (default 30; 0 never locks on its own).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_after_minutes: Option<u64>,
    /// Clear a copied password from the clipboard after this many seconds (default 30).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear_clipboard_seconds: Option<u64>,
    /// macOS: the global shortcut (default "Cmd+Shift+;"). On Linux, bind `agentum-passwords` in
    /// your compositor instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,
}

fn expand(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
        None => PathBuf::from(p),
    }
}

impl Config {
    pub fn keyfile_path(&self) -> Option<PathBuf> {
        self.keyfile
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(expand)
    }
}

/// `~/.config/agentum-passwords` on Linux, `~/Library/Application Support/dev.agentum.passwords` on a Mac.
pub fn config_dir() -> PathBuf {
    let base =
        dirs::config_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".config"));
    base.join(if cfg!(target_os = "macos") {
        "dev.agentum.passwords"
    } else {
        "agentum-passwords"
    })
}

/// Backups and the recently used list: `~/.local/state/agentum-passwords` on Linux.
pub fn state_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        return config_dir();
    }
    dirs::state_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".local/state"))
        .join("agentum-passwords")
}

static CONFIG: LazyLock<Mutex<Config>> = LazyLock::new(|| {
    let cfg = std::fs::read_to_string(config_dir().join("config.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    Mutex::new(cfg)
});

pub fn config() -> Config {
    CONFIG.lock().unwrap().clone()
}

/// Remembers the vault the user pointed at (from the unlock screen).
pub fn set_vault_path(input: &str) -> Result<(), String> {
    let p = expand(input.trim());
    if !p.is_file() {
        return Err(format!("There's no file at {}", p.display()));
    }
    let mut cfg = CONFIG.lock().unwrap();
    cfg.vault = Some(p.display().to_string());
    std::fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&*cfg).unwrap_or_default();
    std::fs::write(config_dir().join("config.json"), json + "\n")
        .map_err(|e| format!("Can't save the settings: {e}"))
}

/// The vault: the configured one, else the first .kdbx in the folders Syncthing and KeePass use.
pub fn find_vault() -> Option<PathBuf> {
    if let Some(v) = config().vault {
        return Some(expand(&v));
    }
    let home = dirs::home_dir()?;
    let named = [
        "sync/keepass/passwords.kdbx",
        "KeePass/passwords.kdbx",
        "Sync/keepass/passwords.kdbx",
        "Documents/passwords.kdbx",
    ];
    if let Some(p) = named.iter().map(|n| home.join(n)).find(|p| p.is_file()) {
        return Some(p);
    }
    for dir in ["sync/keepass", "KeePass", "Sync/keepass", "Documents"] {
        let mut found: Vec<PathBuf> = std::fs::read_dir(home.join(dir))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "kdbx"))
            .collect();
        found.sort();
        if let Some(p) = found.into_iter().next() {
            return Some(p);
        }
    }
    None
}

#[derive(Clone, Debug)]
pub enum Status {
    Busy(String),
    Error(String),
    Info(String),
}

pub struct Shared {
    pub vault: Mutex<Option<Vault>>,
    version: AtomicU64,
    status: Mutex<Option<(Status, Instant)>>,
    pub last_query: Mutex<Option<(String, usize, Instant)>>,
    pub recent: Mutex<HashMap<String, u64>>,
    last_activity: Mutex<Instant>,
    fresh: AtomicBool,
    close_req: AtomicBool,
    saved: Mutex<Option<EntryId>>,
    focused: AtomicBool,
    pub visible: AtomicBool,
    pub ctx: Mutex<Option<egui::Context>>,
    clip: Mutex<Option<arboard::Clipboard>>,
    clip_secret: Mutex<Option<(Zeroizing<String>, Instant)>>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Shared {
    pub fn new() -> Arc<Shared> {
        let recent = std::fs::read_to_string(state_dir().join("recent.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Arc::new(Shared {
            vault: Mutex::new(None),
            version: AtomicU64::new(0),
            status: Mutex::new(None),
            last_query: Mutex::new(None),
            recent: Mutex::new(recent),
            last_activity: Mutex::new(Instant::now()),
            fresh: AtomicBool::new(false),
            close_req: AtomicBool::new(false),
            saved: Mutex::new(None),
            focused: AtomicBool::new(false),
            visible: AtomicBool::new(false),
            ctx: Mutex::new(None),
            clip: Mutex::new(None),
            clip_secret: Mutex::new(None),
        })
    }

    pub fn repaint(&self) {
        if let Some(ctx) = self.ctx.lock().unwrap().as_ref() {
            ctx.request_repaint();
        }
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }

    fn set_vault(&self, v: Option<Vault>) {
        *self.vault.lock().unwrap() = v;
        self.version.fetch_add(1, Ordering::SeqCst);
        self.repaint();
    }

    pub fn vault_path(&self) -> Option<PathBuf> {
        if let Some(v) = self.vault.lock().unwrap().as_ref() {
            return Some(v.path.clone());
        }
        find_vault()
    }

    pub fn say(&self, s: Status) {
        *self.status.lock().unwrap() = Some((s, Instant::now()));
        self.repaint();
    }

    fn quiet(&self) {
        *self.status.lock().unwrap() = None;
        self.repaint();
    }

    /// The footer's message: work in progress, or a result for a few seconds, or how long a copied
    /// password stays on the clipboard.
    pub fn status_line(&self) -> Option<Status> {
        let st = self.status.lock().unwrap().clone();
        match st {
            Some((s @ Status::Busy(_), _)) => return Some(s),
            Some((s, at)) if at.elapsed() < Duration::from_secs(5) => return Some(s),
            _ => {}
        }
        let left = self
            .clip_secret
            .lock()
            .unwrap()
            .as_ref()
            .map(|(_, until)| until.saturating_duration_since(Instant::now()).as_secs());
        left.filter(|s| *s > 0)
            .map(|s| Status::Info(format!("The password stays on the clipboard for {s} s")))
    }

    pub fn status_ticks(&self) -> bool {
        self.status.lock().unwrap().is_some() || self.clip_secret.lock().unwrap().is_some()
    }

    pub fn touch(&self) {
        *self.last_activity.lock().unwrap() = Instant::now();
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn set_fresh(&self) {
        self.fresh.store(true, Ordering::SeqCst);
        self.repaint();
    }

    pub fn take_fresh(&self) -> bool {
        self.fresh.swap(false, Ordering::SeqCst)
    }

    /// Asks the open popup to close (the hotkey again, or --quit).
    pub fn request_close(&self) {
        self.close_req.store(true, Ordering::SeqCst);
        self.repaint();
    }

    pub fn take_close_req(&self) -> bool {
        self.close_req.swap(false, Ordering::SeqCst)
    }

    pub fn take_saved(&self) -> Option<EntryId> {
        self.saved.lock().unwrap().take()
    }

    pub fn set_focused(&self, f: bool) {
        self.focused.store(f, Ordering::SeqCst);
    }

    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn focused(&self) -> bool {
        self.focused.load(Ordering::SeqCst)
    }

    /// Opens the vault on another thread (key derivation takes about a second).
    pub fn unlock(self: &Arc<Self>, path: PathBuf, key: Key) {
        self.say(Status::Busy("Unlocking…".into()));
        let me = self.clone();
        std::thread::spawn(move || match Vault::open(path, key) {
            Ok(v) => {
                me.set_vault(Some(v));
                me.touch();
                me.quiet();
            }
            Err(e) => me.say(Status::Error(e)),
        });
    }

    /// Syncthing brought a newer file: read it again in the background, the list stays usable.
    pub fn reload_if_changed(self: &Arc<Self>) {
        let stale = self
            .vault
            .lock()
            .unwrap()
            .as_ref()
            .filter(|v| v.changed_on_disk())
            .map(|v| v.opener());
        let Some((path, key)) = stale else { return };
        let me = self.clone();
        let seen = self.version();
        std::thread::spawn(move || match Vault::open(path, key) {
            Ok(v) if me.version() == seen && me.vault.lock().unwrap().is_some() => {
                me.set_vault(Some(v))
            }
            Ok(_) => {}
            Err(e) => me.say(Status::Error(format!("Couldn't read the newer vault: {e}"))),
        });
    }

    pub fn save(self: &Arc<Self>, draft: Draft) {
        let Some(mut copy) = self.vault.lock().unwrap().clone() else {
            return;
        };
        self.say(Status::Busy("Saving…".into()));
        let me = self.clone();
        std::thread::spawn(
            move || match copy.save(&draft, &state_dir().join("backups")) {
                Ok(id) => {
                    if me.vault.lock().unwrap().is_some() {
                        me.set_vault(Some(copy));
                        *me.saved.lock().unwrap() = Some(id);
                    }
                    me.say(Status::Info("Saved".into()));
                }
                Err(e) => me.say(Status::Error(e)),
            },
        );
    }

    pub fn lock(&self) {
        self.set_vault(None);
        self.clear_clipboard(true);
        *self.last_query.lock().unwrap() = None;
        self.quiet();
    }

    fn clipboard<R>(&self, f: impl FnOnce(&mut arboard::Clipboard) -> R) -> Option<R> {
        let mut c = self.clip.lock().unwrap();
        if c.is_none() {
            *c = arboard::Clipboard::new().ok();
        }
        c.as_mut().map(f)
    }

    /// Puts a password on the clipboard, marked so clipboard managers skip it, and clears it later.
    pub fn copy_secret(&self, pw: Zeroizing<String>) {
        let ok = self.clipboard(|c| {
            #[cfg(target_os = "macos")]
            use arboard::SetExtApple;
            #[cfg(target_os = "linux")]
            use arboard::SetExtLinux;
            c.set().exclude_from_history().text(pw.as_str()).is_ok()
        });
        if ok == Some(true) {
            let secs = config().clear_clipboard_seconds.unwrap_or(30);
            *self.clip_secret.lock().unwrap() =
                Some((pw, Instant::now() + Duration::from_secs(secs)));
        } else {
            self.say(Status::Error("Couldn't reach the clipboard".into()));
        }
    }

    pub fn copy_plain(&self, s: &str) {
        if self.clipboard(|c| c.set_text(s).is_ok()) != Some(true) {
            self.say(Status::Error("Couldn't reach the clipboard".into()));
        }
    }

    /// Clears the clipboard if it still holds the password we put there (now, or once it's due).
    fn clear_clipboard(&self, now: bool) {
        let mut secret = self.clip_secret.lock().unwrap();
        let due = secret
            .as_ref()
            .is_some_and(|(_, until)| now || Instant::now() >= *until);
        if !due {
            return;
        }
        if let Some((pw, _)) = secret.take() {
            drop(secret);
            self.clipboard(|c| {
                if c.get_text().is_ok_and(|t| t == *pw) {
                    let _ = c.clear();
                }
            });
            self.repaint();
        }
    }

    pub fn used(&self, id: EntryId) {
        let mut recent = self.recent.lock().unwrap();
        recent.insert(id.uuid().to_string(), now_secs());
        let _ = std::fs::create_dir_all(state_dir());
        let _ = std::fs::write(
            state_dir().join("recent.json"),
            serde_json::to_string(&*recent).unwrap_or_default(),
        );
    }

    /// Once a second: clear a due clipboard, and lock a vault that sat idle too long.
    pub fn start_timers(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                me.clear_clipboard(false);
                let minutes = config().lock_after_minutes.unwrap_or(30);
                let idle = me.last_activity.lock().unwrap().elapsed();
                if minutes > 0
                    && idle > Duration::from_secs(minutes * 60)
                    && me.vault.lock().unwrap().is_some()
                {
                    me.lock();
                }
            }
        });
    }
}
