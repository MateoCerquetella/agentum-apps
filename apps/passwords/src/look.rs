//! Agentum's looks (light or dark, and a font) for egui, from the same `looks.json` and `fonts.json`
//! Agentum Notes and the recorder's live box read. Which look: this computer's (picked in Agentum Notes, or in Agentum's
//! Settings → Appearance), asked from the hub Agentum Notes is connected to, unless the settings
//! file picks one.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Theme, Visuals,
};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

static LOOKS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../agentum/crates/agentum-web/style/looks.json"
    ))
    .expect("looks.json")
});
static FONTS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../agentum/crates/agentum-web/style/fonts.json"
    ))
    .expect("fonts.json")
});

/// What the popup wears: a look's id, "system", "light" or "dark", and a font's id ("" is the
/// look's own).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub theme: String,
    pub mode: String,
    pub font: String,
}

/// The colours one look and scheme give, by Agentum's names.
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub widget: Color32,
    pub hl: Color32,
    pub border: Color32,
    pub hi: Color32,
    pub text: Color32,
    pub base: Color32,
    pub subdue: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub positive: Color32,
    pub negative: Color32,
}

fn hex(v: &Value) -> Color32 {
    let s = v.as_str().unwrap_or("#888888").trim_start_matches('#');
    let n = u32::from_str_radix(s, 16).unwrap_or(0x888888);
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

/// The looks.json id for `name`: Glance when it isn't there (a look that's gone, a typo).
pub fn theme_name(name: &str) -> &'static str {
    LOOKS
        .as_object()
        .and_then(|l| l.get_key_value(name))
        .filter(|(_, look)| look.is_object())
        .map_or("glance", |(id, _)| id)
}

/// The font to draw with, as the web app picks it: the first of `font`'s stack (the look's own
/// without one) that comes with the app. The system's own is Inter here.
fn font_file(theme: &str, font: &str) -> (&'static str, &'static [u8]) {
    let stack = FONTS[font]["font"]
        .as_str()
        .or_else(|| LOOKS[theme_name(theme)]["font"].as_str())
        .unwrap_or_default();
    stack
        .split(',')
        .find_map(|name| match name.trim().trim_matches('\'') {
            "JetBrains Mono" => Some(("JetBrains Mono", JETBRAINS)),
            "Geist Mono Variable" => Some((
                "Geist Mono",
                include_bytes!("../fonts/GeistMono-Regular.ttf") as &[u8],
            )),
            "Inter" => Some((
                "Inter",
                include_bytes!("../fonts/Inter-Regular.ttf") as &[u8],
            )),
            "Geist Variable" => Some(GEIST),
            _ => None,
        })
        .unwrap_or(GEIST)
}

const JETBRAINS: &[u8] = include_bytes!("../fonts/JetBrainsMono-Regular.ttf");
const GEIST: (&str, &[u8]) = ("Geist", include_bytes!("../fonts/Geist-Regular.ttf"));

pub fn palette(theme: &str, scheme: Theme) -> Palette {
    let t = &LOOKS[theme_name(theme)][if scheme == Theme::Dark {
        "dark"
    } else {
        "light"
    }];
    Palette {
        bg: hex(&t["bg"]),
        widget: hex(&t["widget"]),
        hl: hex(&t["hl"]),
        border: hex(&t["border"]),
        hi: hex(&t["hi"]),
        text: hex(&t["text"]),
        base: hex(&t["base"]),
        subdue: hex(&t["subdue"]),
        primary: hex(&t["primary"]),
        on_primary: hex(&t["on-primary"]),
        positive: hex(&t["positive"]),
        negative: hex(&t["negative"]),
    }
}

fn radius(theme: &str) -> u8 {
    LOOKS[theme_name(theme)]["radius"]
        .as_str()
        .and_then(|r| r.trim_end_matches("px").parse().ok())
        .unwrap_or(6)
}

fn visuals(theme: &str, scheme: Theme) -> Visuals {
    let p = palette(theme, scheme);
    let r = CornerRadius::same(radius(theme));
    let mut v = if scheme == Theme::Dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.subdue);
    v.hyperlink_color = p.primary;
    v.panel_fill = p.bg;
    v.window_fill = p.bg;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = r;
    v.menu_corner_radius = r;
    v.extreme_bg_color = p.widget;
    v.text_edit_bg_color = Some(p.widget);
    v.faint_bg_color = p.hl;
    v.error_fg_color = p.negative;
    v.warn_fg_color = p.negative;
    v.selection.bg_fill = p.primary.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, p.primary);
    v.text_cursor.stroke = Stroke::new(2.0, p.primary);
    for (w, fill, stroke) in [
        (&mut v.widgets.noninteractive, p.bg, p.border),
        (&mut v.widgets.inactive, p.widget, p.border),
        (&mut v.widgets.hovered, p.hl, p.border),
        (&mut v.widgets.active, p.hl, p.primary),
        (&mut v.widgets.open, p.hl, p.border),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, stroke);
        w.corner_radius = r;
        w.fg_stroke = Stroke::new(1.0, p.text);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.hi);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.hi);
    v
}

/// Sets the look's font and colours on `ctx`.
pub fn apply(ctx: &egui::Context, Look { theme, mode, font }: &Look) {
    let mut fonts = FontDefinitions::default();
    let (name, bytes) = font_file(theme, font);
    fonts
        .font_data
        .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    fonts.font_data.insert(
        "JetBrains Mono".into(),
        Arc::new(FontData::from_static(JETBRAINS)),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, name.into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "JetBrains Mono".into());
    ctx.set_fonts(fonts);

    ctx.set_visuals_of(Theme::Dark, visuals(theme, Theme::Dark));
    ctx.set_visuals_of(Theme::Light, visuals(theme, Theme::Light));
    let pref = match mode.as_str() {
        "light" => egui::ThemePreference::Light,
        "dark" => egui::ThemePreference::Dark,
        _ => match linux_scheme() {
            Some(t) => t.into(),
            None => egui::ThemePreference::System,
        },
    };
    ctx.set_theme(pref);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.interaction.selectable_labels = false;
    });
}

/// Linux desktops say light or dark in GNOME's setting (Hyprland and friends too, through the
/// portal); winit can't tell on Wayland.
fn linux_scheme() -> Option<Theme> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let out = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    if s.contains("dark") {
        Some(Theme::Dark)
    } else if s.contains("light") {
        Some(Theme::Light)
    } else {
        None
    }
}

// --- Agentum's look, from the hub -------------------------------------------------------------

/// The last look Agentum answered with (kept for the next start, so it opens in it offline).
static HUB: LazyLock<Mutex<Option<Look>>> = LazyLock::new(|| {
    let cached = std::fs::read_to_string(cache_file()).ok();
    Mutex::new(cached.and_then(|s| parse(&s)))
});
static CHANGED: AtomicBool = AtomicBool::new(false);
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);

fn cache_file() -> PathBuf {
    crate::shared::state_dir().join("look.json")
}

fn parse(json: &str) -> Option<Look> {
    let v: Value = serde_json::from_str(json).ok()?;
    let theme = v["theme"].as_str().filter(|t| theme_name(t) == *t)?;
    let mode = v["mode"]
        .as_str()
        .filter(|m| matches!(*m, "system" | "light" | "dark"))?;
    Some(Look {
        theme: theme.to_string(),
        mode: mode.to_string(),
        font: font_name(v["font"].as_str().unwrap_or_default()).to_string(),
    })
}

/// `font` if it's one of fonts.json's, else "": the look's own.
fn font_name(font: &str) -> &str {
    if FONTS[font].is_object() { font } else { "" }
}

/// The look to draw: the settings file's theme, mode and font when it sets them, else this
/// computer's, else Glance in the system's light or dark.
pub fn current() -> Look {
    let cfg = crate::shared::config();
    let hub = HUB.lock().unwrap().clone().unwrap_or_else(|| Look {
        theme: "glance".into(),
        mode: "system".into(),
        font: String::new(),
    });
    Look {
        theme: cfg.theme.unwrap_or(hub.theme),
        mode: cfg.mode.unwrap_or(hub.mode),
        font: cfg.font.unwrap_or(hub.font),
    }
}

/// This computer's look changed since the window last applied it.
pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::SeqCst)
}

/// Asks Agentum for this computer's look in the background (each open asks, but not twice in a row).
pub fn refresh(shared: Arc<crate::shared::Shared>) {
    {
        let mut asked = ASKED.lock().unwrap();
        if asked.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        *asked = Some(Instant::now());
    }
    std::thread::spawn(move || {
        let Some(json) = ask_hub() else { return };
        let Some(look) = parse(&json) else { return };
        let mut hub = HUB.lock().unwrap();
        if hub.as_ref() != Some(&look) {
            *hub = Some(look);
            let _ = std::fs::create_dir_all(crate::shared::state_dir());
            let _ = std::fs::write(cache_file(), json);
            CHANGED.store(true, Ordering::SeqCst);
            drop(hub);
            shared.repaint();
        }
    });
}

/// `GET /api/floatnote-device/look` on the hub in Agentum Notes' `device.json` (Notes and
/// Floatnote share it). The device key goes to curl on stdin, never on its command line.
fn ask_hub() -> Option<String> {
    let file = dirs::config_dir()?.join("dev.agentum.floatnote/device.json");
    let device: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    let hub = &device["hub"];
    let origin = hub["origin"].as_str()?.trim_end_matches('/');
    let key = hub["key"].as_str().filter(|k| !k.is_empty())?;
    let os = if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let url = format!(
        "{origin}/api/floatnote-device/look?machine={}&os={os}",
        computer()
    );
    let ca = hub["ca"].as_str().map(Path::new).filter(|p| p.is_file());
    // The hub's own CA first (a home hub's certificate), then the system's (a public one).
    ca.and_then(|ca| curl(&url, key, Some(ca)))
        .or_else(|| curl(&url, key, None))
}

/// This computer's name, as Agentum Notes says it: the hub keeps a look for each.
fn computer() -> String {
    let name = if cfg!(target_os = "macos") {
        // Not `hostname`: a Mac's follows the network it's on.
        std::process::Command::new("scutil")
            .args(["--get", "LocalHostName"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .ok()
    } else {
        std::fs::read_to_string("/proc/sys/kernel/hostname").ok()
    };
    // Host names are letters, digits and dashes: nothing to escape in the address.
    name.unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c))
        .collect()
}

fn curl(url: &str, key: &str, ca: Option<&Path>) -> Option<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("curl");
    cmd.args(["-sf", "--max-time", "8", "-K", "-"]);
    if let Some(ca) = ca {
        cmd.arg("--cacert").arg(ca);
    }
    let mut child = cmd
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let key = key.replace(['"', '\\', '\n', '\r'], "");
    let config = format!("header = \"Authorization: Bearer {key}\"\n");
    child.stdin.take()?.write_all(config.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glance_dark_is_agentums() {
        let p = palette("glance", Theme::Dark);
        assert_eq!(p.bg, Color32::from_rgb(0x23, 0x26, 0x38));
        assert_eq!(p.primary, Color32::from_rgb(0x8a, 0xae, 0xf4));
        assert_eq!(
            palette("nope", Theme::Light).bg,
            palette("glance", Theme::Light).bg
        );
        assert_eq!(radius("glance"), 6);
        assert_eq!(radius("studio"), 8);
    }

    #[test]
    fn every_look_of_agentums_draws() {
        let ids: Vec<&str> = LOOKS
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|k| *k != "_")
            .collect();
        for id in [
            "glance", "studio", "lavender", "ember", "forest", "notes", "paper",
        ] {
            assert!(ids.contains(&id), "{id}");
        }
        for id in ids {
            assert_eq!(theme_name(id), id);
            let (light, dark) = (palette(id, Theme::Light), palette(id, Theme::Dark));
            assert_ne!(light.bg, dark.bg, "{id}");
            let grey = Color32::from_rgb(0x88, 0x88, 0x88);
            for p in [light, dark] {
                assert!(p.bg != grey && p.hl != grey && p.on_primary != grey, "{id}");
            }
        }
        assert_eq!(theme_name("_"), "glance");
        assert!(!computer().is_empty());
    }

    #[test]
    fn every_font_is_here() {
        let name = |theme, font| font_file(theme, font).0;
        assert_eq!(name("forest", ""), "JetBrains Mono");
        assert_eq!(name("ember", ""), "Geist");
        assert_eq!(name("notes", ""), "Inter");
        assert_eq!(name("paper", ""), "Inter");
        assert_eq!(name("forest", "nope"), "JetBrains Mono");
        for (id, file) in [
            ("geist", "Geist"),
            ("inter", "Inter"),
            ("system", "Inter"),
            ("jetbrains", "JetBrains Mono"),
            ("geist-mono", "Geist Mono"),
        ] {
            assert_eq!(font_name(id), id);
            assert_eq!(name("forest", id), file);
            assert_eq!(name("ember", id), file);
        }
        // One more in fonts.json (besides its note) needs its file here.
        assert_eq!(FONTS.as_object().unwrap().len(), 6);
        // egui takes every one of them (it panics on a font it can't read).
        for id in FONTS.as_object().unwrap().keys() {
            let ctx = egui::Context::default();
            apply(
                &ctx,
                &Look {
                    theme: "ember".into(),
                    mode: "dark".into(),
                    font: id.clone(),
                },
            );
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.label("Contraseña · ⌘");
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn reads_agentums_answer() {
        let look = |theme: &str, mode: &str, font: &str| {
            Some(Look {
                theme: theme.into(),
                mode: mode.into(),
                font: font.into(),
            })
        };
        assert_eq!(
            parse(r#"{"theme":"studio","mode":"dark"}"#),
            look("studio", "dark", "")
        );
        assert_eq!(
            parse(r#"{"theme":"lavender","mode":"system","font":"inter"}"#),
            look("lavender", "system", "inter")
        );
        assert_eq!(
            parse(r#"{"theme":"ember","mode":"dark","font":"comic"}"#),
            look("ember", "dark", "")
        );
        assert_eq!(parse(r#"{"theme":"monokai","mode":"dark"}"#), None);
        assert_eq!(parse("<html>"), None);
    }
}
