//! Agentum Passwords: your KeePass vault in a popup on a hotkey, like Agentum Notes' Quick Note.
//!
//!   agentum-passwords            opens the popup, or closes it (bind this to a key)
//!   agentum-passwords --show     opens it
//!   agentum-passwords --notes    opens it on Bring in from Notes
//!   agentum-passwords --move-notes [--dry-run]
//!                                the same move with no window, for a computer you aren't at: the
//!                                vault's password and the notes password on stdin, a line each
//!   agentum-passwords --lock     locks the vault
//!   agentum-passwords --hidden   starts without a window (login)
//!   agentum-passwords --quit     stops it
//!
//! The first run stays up in the background so the vault stays unlocked between opens; later
//! runs only tell it what to do over a local socket and exit.
mod app;
mod bring;
mod look;
mod notes;
mod platform;
mod shared;
mod vault;

use shared::Shared;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("AGENTUM_PASSWORDS_SOCKET") {
        return PathBuf::from(p);
    }
    if cfg!(target_os = "macos") {
        // Not $TMPDIR: a login item and Terminal don't always get the same one.
        let dir = shared::config_dir();
        let _ = std::fs::create_dir_all(&dir);
        return dir.join("ctl.sock");
    }
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(dir).join("agentum-passwords.sock");
    }
    use std::os::unix::fs::MetadataExt;
    let uid = dirs::home_dir()
        .and_then(|h| std::fs::metadata(h).ok())
        .map(|m| m.uid())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("agentum-passwords-{uid}.sock"))
}

/// Hands `cmd` to the running app. `Ok(())` means it took it.
fn send(cmd: &str) -> std::io::Result<()> {
    let mut s = UnixStream::connect(socket_path())?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    s.write_all(format!("{cmd}\n").as_bytes())?;
    let mut answer = String::new();
    BufReader::new(s).read_line(&mut answer)?;
    Ok(())
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
enum Cmd {
    Show,
    Quit,
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let cmd = match arg.as_str() {
        "" => "toggle",
        "--show" => "show",
        "--notes" => "notes",
        "--lock" => "lock",
        "--quit" => "quit",
        "--hidden" => "noop",
        "--version" => {
            println!("agentum-passwords {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        "--move-notes" => {
            let dry = std::env::args().nth(2).as_deref() == Some("--dry-run");
            match bring::headless(dry) {
                Ok(said) => println!("{said}"),
                Err(e) => {
                    eprintln!("agentum-passwords: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        _ => {
            eprintln!(
                "usage: agentum-passwords [--show | --notes | --move-notes | --lock | --hidden | --quit]"
            );
            std::process::exit(2);
        }
    };
    if send(cmd).is_ok() {
        return;
    }
    if matches!(cmd, "lock" | "quit") {
        return; // nothing running: nothing to lock or stop
    }

    // We're the first: listen for the next runs.
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            // Another first run won the race: hand it the command instead.
            if send(cmd).is_ok() {
                return;
            }
            eprintln!("agentum-passwords: can't listen on {}: {e}", path.display());
            std::process::exit(1);
        }
    };
    let shared = Shared::new();
    if cmd == "notes" {
        shared.ask_bring();
    }
    shared.start_timers();
    let (tx, rx) = std::sync::mpsc::channel::<Cmd>();
    listen(listener, shared.clone(), tx.clone());

    let show_now = cmd != "noop";
    run(shared, rx, show_now);
    let _ = std::fs::remove_file(&path);
}

fn listen(listener: UnixListener, shared: Arc<Shared>, tx: std::sync::mpsc::Sender<Cmd>) {
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let mut line = String::new();
            let mut reader = BufReader::new(&conn);
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let _ = (&conn).write_all(b"ok\n");
            handle(line.trim(), &shared, &tx);
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn handle(cmd: &str, shared: &Arc<Shared>, tx: &std::sync::mpsc::Sender<Cmd>) {
    let visible = shared.visible.load(Ordering::SeqCst);
    if cmd == "notes" {
        shared.ask_bring();
    }
    match cmd {
        "toggle" if visible && shared.focused() => shared.request_close(),
        "toggle" | "show" | "notes" if visible => platform::focus(shared),
        "toggle" | "show" | "notes" => {
            let _ = tx.send(Cmd::Show);
        }
        "lock" => shared.lock(),
        "quit" => {
            shared.lock();
            shared.request_close();
            let _ = tx.send(Cmd::Quit);
            // If the window can't close (the compositor stopped drawing it), stop anyway.
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                std::process::exit(0);
            });
        }
        _ => {}
    }
}

#[cfg(target_os = "macos")]
fn handle(cmd: &str, shared: &Arc<Shared>, tx: &std::sync::mpsc::Sender<Cmd>) {
    let _ = tx;
    let me = shared.clone();
    match cmd {
        "toggle" => platform::mac::on_main(move || platform::mac::toggle(&me)),
        "show" => platform::mac::on_main(move || platform::mac::show(&me)),
        "notes" => {
            shared.ask_bring();
            platform::mac::on_main(move || platform::mac::show(&me))
        }
        "lock" => shared.lock(),
        "quit" => platform::mac::on_main(|| std::process::exit(0)),
        _ => {}
    }
}

pub const SIZE: [f32; 2] = [640.0, 430.0];

fn options(size: [f32; 2]) -> eframe::NativeOptions {
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Passwords")
        .with_app_id("agentum-passwords")
        .with_inner_size(size)
        .with_min_inner_size([420.0, 300.0])
        .with_decorations(false)
        .with_always_on_top();
    if cfg!(target_os = "macos") {
        viewport = viewport.with_resizable(false);
    }
    eframe::NativeOptions {
        viewport,
        centered: true,
        renderer: eframe::Renderer::Glow,
        run_and_return: true,
        // Without vsync, drawing never waits on the compositor: a window it isn't showing (another
        // workspace) still closes and answers the socket. It only draws on input anyway.
        glow_options: eframe::egui_glow::GlowConfiguration {
            vsync: false,
            ..Default::default()
        },
        persist_window: false,
        ..Default::default()
    }
}

#[cfg(not(target_os = "macos"))]
fn creator(shared: Arc<Shared>, wide: bool) -> eframe::AppCreator<'static> {
    Box::new(move |cc| {
        look::apply(&cc.egui_ctx, &look::current());
        Ok(Box::new(app::App::new(shared, wide)))
    })
}

/// Linux: a window per show, the process waits between them.
#[cfg(not(target_os = "macos"))]
fn run(shared: Arc<Shared>, rx: std::sync::mpsc::Receiver<Cmd>, mut show: bool) {
    let ctx = eframe::egui::Context::default();
    *shared.ctx.lock().unwrap() = Some(ctx.clone());
    loop {
        if show {
            shared.visible.store(true, Ordering::SeqCst);
            shared.take_close_req();
            let wide = shared.bringing.lock().unwrap().is_some();
            if let Err(e) = eframe::run_native_ext(
                "Passwords",
                options(if wide { bring::SIZE } else { SIZE }),
                Some(ctx.clone()),
                creator(shared.clone(), wide),
            ) {
                eprintln!("agentum-passwords: can't open the window: {e}");
            }
            shared.visible.store(false, Ordering::SeqCst);
            shared.set_focused(false);
            if shared.take_reopen() {
                continue;
            }
        }
        // Drain shows that piled up while the window was open.
        match rx.recv() {
            Ok(Cmd::Show) => show = true,
            Ok(Cmd::Quit) | Err(_) => return,
        }
        while let Ok(c) = rx.try_recv() {
            if matches!(c, Cmd::Quit) {
                return;
            }
        }
    }
}

/// macOS: one window for the life of the app, hidden and shown; no Dock icon.
#[cfg(target_os = "macos")]
fn run(shared: Arc<Shared>, _rx: std::sync::mpsc::Receiver<Cmd>, show: bool) {
    let ctx = eframe::egui::Context::default();
    *shared.ctx.lock().unwrap() = Some(ctx.clone());
    let mut opts = options(SIZE);
    opts.run_and_return = false;
    opts.event_loop_builder = Some(Box::new(|b| {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        b.with_activation_policy(ActivationPolicy::Accessory);
    }));
    shared.visible.store(true, Ordering::SeqCst);
    let me = shared.clone();
    let start_hidden = !show;
    let result = eframe::run_native_ext(
        "Passwords",
        opts,
        Some(ctx),
        Box::new(move |cc| {
            platform::mac::register_hotkey(me.clone());
            platform::mac::watch_unhide(me.clone());
            look::apply(&cc.egui_ctx, &look::current());
            if start_hidden {
                me.request_close();
            }
            Ok(Box::new(app::App::new(me, false)))
        }),
    );
    if let Err(e) = result {
        eprintln!("agentum-passwords: can't open the window: {e}");
    }
}
