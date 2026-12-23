//! The popup: unlock, search, copy, read an entry, add or change one. Keyboard first, like the
//! Quick Note: the search field always has the keys, Enter copies the password and closes.
use crate::bring::{self, Bring};
use crate::look::{self, Palette};
use crate::shared::{Shared, Status, Via};
use crate::vault::{self, Draft, Item, Key};
use eframe::egui::{self, Align, FontId, Key as K, Modifiers, RichText, Sense, Theme, Ui};
use keepass::db::{EntryId, GroupId};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const CMD: Modifiers = Modifiers::COMMAND;

/// Around the field at the top: the search, or the master password while the vault is locked.
const FIELD_MARGIN: egui::Margin = egui::Margin {
    left: 18,
    right: 18,
    top: 16,
    bottom: 12,
};

enum Screen {
    List,
    Entry(EntryId),
    Edit(Box<Form>),
    Bring(Box<Bring>),
}

struct Form {
    draft: Draft,
    groups: Vec<(GroupId, String)>,
    show_password: bool,
    first_frame: bool,
}

pub struct App {
    shared: Arc<Shared>,
    screen: Screen,
    query: String,
    selected: usize,
    hits: Vec<usize>,
    hits_for: Option<(String, u64)>,
    items: Vec<Item>,
    items_gen: u64,
    master: Zeroizing<String>,
    path_input: String,
    reveal: Option<(EntryId, Zeroizing<String>)>,
    focus: bool,
    was_focused: bool,
    opened: Instant,
    closing: bool,
    hide_sent: bool,
    /// The window has the notes table's size.
    wide: bool,
    /// Frames painted since the window was made (eframe shows it after the first).
    frames: u64,
    /// macOS: Touch ID can open the vault, and whether this show already asked.
    touch_ready: bool,
    touch_tried: bool,
}

impl App {
    pub fn new(shared: Arc<Shared>, wide: bool) -> App {
        let mut app = App {
            shared,
            screen: Screen::List,
            query: String::new(),
            selected: 0,
            hits: Vec::new(),
            hits_for: None,
            items: Vec::new(),
            items_gen: u64::MAX,
            master: Zeroizing::new(String::new()),
            path_input: String::new(),
            reveal: None,
            focus: true,
            was_focused: false,
            opened: Instant::now(),
            closing: false,
            hide_sent: false,
            wide,
            frames: 0,
            touch_ready: false,
            touch_tried: false,
        };
        app.fresh();
        app
    }

    /// What every show starts from. A search from the last minute comes back, so "copy the user
    /// name, paste, hotkey, Enter for the password" works.
    pub fn fresh(&mut self) {
        self.screen = Screen::List;
        self.master = Zeroizing::new(String::new());
        self.reveal = None;
        self.focus = true;
        self.was_focused = false;
        self.opened = Instant::now();
        self.closing = false;
        self.hide_sent = false;
        self.path_input = self
            .shared
            .vault_path()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let last = self.shared.last_query.lock().unwrap().take();
        match last {
            Some((q, sel, at)) if at.elapsed() < Duration::from_secs(60) => {
                self.query = q;
                self.selected = sel;
            }
            _ => {
                self.query.clear();
                self.selected = 0;
            }
        }
        self.touch_tried = false;
        #[cfg(target_os = "macos")]
        {
            self.touch_ready = self.shared.vault.lock().unwrap().is_none()
                && self
                    .shared
                    .vault_path()
                    .is_some_and(|p| crate::platform::touch::ready(&p));
        }
        self.shared.touch();
        self.shared.reload_if_changed();
        self.shared.merge_conflicts();
        look::refresh(self.shared.clone());
    }

    /// Closes the popup. One more, empty frame is painted first, so a Mac never flashes the old
    /// contents (a shown password, say) when it opens again.
    fn close(&mut self, ctx: &egui::Context) {
        if self.closing {
            return;
        }
        *self.shared.last_query.lock().unwrap() =
            Some((self.query.clone(), self.selected, Instant::now()));
        self.reveal = None;
        self.master = Zeroizing::new(String::new());
        forget_secret_fields(ctx);
        // The notes table is there again on the next open, until the vault locks.
        if let Screen::Bring(b) = std::mem::replace(&mut self.screen, Screen::List)
            && !b.over()
        {
            *self.shared.bringing.lock().unwrap() = Some(b);
        }
        self.closing = true;
        self.hide_sent = false;
        ctx.request_repaint();
    }

    /// Shows the notes table once it's asked for (Ctrl+I, `--notes`). It needs a wider window: a
    /// Mac's grows, Linux makes a new one.
    fn take_bring(&mut self, ctx: &egui::Context) {
        let mut asked = self.shared.bringing.lock().unwrap();
        if asked.is_none() {
            return;
        }
        if matches!(self.screen, Screen::Bring(_)) {
            *asked = None;
        } else if self.wide || cfg!(target_os = "macos") {
            self.screen = Screen::Bring(asked.take().unwrap());
            drop(asked);
            self.widen(ctx, true);
        } else {
            drop(asked);
            self.shared.reopen();
            self.close(ctx);
        }
    }

    fn widen(&mut self, ctx: &egui::Context, wide: bool) {
        if self.wide == wide || !cfg!(target_os = "macos") {
            return;
        }
        self.wide = wide;
        let size: egui::Vec2 = if wide { bring::SIZE } else { crate::SIZE }.into();
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        if let Some(screen) = ctx.input(|i| i.viewport().monitor_size) {
            let at = ((screen - size) / 2.0).to_pos2();
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(at));
        }
    }

    fn bring(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let Screen::Bring(b) = &mut self.screen else {
            return;
        };
        if b.show(ui, p, &self.shared) {
            // Left on purpose: nothing to come back to.
            self.screen = Screen::List;
            self.close(&ctx);
        }
    }

    fn palette(ctx: &egui::Context) -> Palette {
        let theme = ctx.theme();
        look::palette(
            &self_theme(),
            if theme == Theme::Dark {
                Theme::Dark
            } else {
                Theme::Light
            },
        )
    }

    fn sync_items(&mut self) {
        let g = self.shared.version();
        if g != self.items_gen {
            self.items = self
                .shared
                .vault
                .lock()
                .unwrap()
                .as_ref()
                .map(|v| v.items.clone())
                .unwrap_or_default();
            self.items_gen = g;
            self.hits_for = None;
        }
        let key = (self.query.clone(), self.items_gen);
        if self.hits_for.as_ref() != Some(&key) {
            let recent = self.shared.recent.lock().unwrap().clone();
            self.hits = vault::search(&self.items, &self.query, &recent);
            if self
                .hits_for
                .as_ref()
                .is_some_and(|(q, _)| q != &self.query)
            {
                self.selected = 0;
            }
            self.selected = self.selected.min(self.hits.len().saturating_sub(1));
            self.hits_for = Some(key);
        }
    }

    fn current(&self) -> Option<&Item> {
        self.hits.get(self.selected).map(|&i| &self.items[i])
    }

    fn copy_password(&mut self, ctx: &egui::Context, id: EntryId) {
        let pw = self
            .shared
            .vault
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|v| v.password(id));
        match pw {
            Some(pw) if !pw.is_empty() => {
                self.shared.copy_secret(pw);
                self.shared.used(id);
                self.close(ctx);
            }
            _ => self
                .shared
                .say(Status::Error("That entry has no password".into())),
        }
    }

    fn copy_user(&mut self, ctx: &egui::Context, item: &Item) {
        if item.user.is_empty() {
            self.shared
                .say(Status::Error("That entry has no user name".into()));
            return;
        }
        self.shared.copy_plain(&item.user);
        self.shared.used(item.id);
        self.close(ctx);
    }

    fn open_url(&mut self, ctx: &egui::Context, item: &Item) {
        if item.url.is_empty() {
            self.shared
                .say(Status::Error("That entry has no website".into()));
            return;
        }
        let url = if item.url.contains("://") {
            item.url.clone()
        } else {
            format!("https://{}", item.url)
        };
        crate::platform::open_url(&url);
        self.shared.used(item.id);
        self.close(ctx);
    }

    fn edit(&mut self, id: Option<EntryId>) {
        let guard = self.shared.vault.lock().unwrap();
        let Some(v) = guard.as_ref() else { return };
        let groups = v.groups();
        let draft = match id.and_then(|id| v.item(id).map(|i| (id, i))) {
            Some((id, i)) => Draft {
                id: Some(id),
                group: v.group_of(id),
                title: i.title.clone(),
                user: i.user.clone(),
                password: v.password(id).unwrap_or_default(),
                url: i.url.clone(),
                notes: i.notes.clone(),
                tags: Vec::new(),
            },
            None => Draft {
                group: groups.first().map(|g| g.0),
                title: self.query.trim().to_string(),
                password: vault::generate(20),
                ..Default::default()
            },
        };
        drop(guard);
        self.screen = Screen::Edit(Box::new(Form {
            draft,
            groups,
            show_password: id.is_none(),
            first_frame: true,
        }));
    }
}

fn self_theme() -> String {
    look::current().theme
}

impl eframe::App for App {
    /// Runs before every frame, and also without one when the compositor isn't drawing the window
    /// (on a workspace you're not looking at): the hotkey or --quit still close it then.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.shared.take_fresh() {
            self.fresh();
        }
        if self.shared.take_close_req() {
            self.close(ctx);
        }
        if look::take_changed() {
            look::apply(ctx, &look::current());
        }
        // Linux destroys the window, so there's no old frame to hide first: close right away.
        if cfg!(not(target_os = "macos")) && self.closing && !self.hide_sent {
            self.hide_sent = true;
            crate::platform::hide_now(ctx, &self.shared);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        if self.closing {
            let bg = Self::palette(&ctx).bg;
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(bg))
                .show(ui, |_| {});
            if !self.hide_sent {
                if self.frames == 1 {
                    // eframe shows the window once its first frame is painted, which would undo
                    // a hide now (starting hidden at login): hide on the next frame.
                    ctx.request_repaint();
                } else if self.frames == 2 {
                    self.hide_sent = true;
                    crate::platform::hide_at_launch(&ctx, &self.shared);
                } else {
                    self.hide_sent = true;
                    crate::platform::hide_now(&ctx, &self.shared);
                }
            }
            return;
        }
        self.shared.mark_drawn();
        if ctx.input(|i| !i.events.is_empty() || i.pointer.is_moving()) {
            self.shared.touch();
        }
        // Clicking away closes it on a Mac, as Spotlight does (Linux keeps it until Esc or the hotkey).
        let focused = ctx.input(|i| i.viewport().focused);
        if self.shared.prompting() {
            // Touch ID's prompt has the focus: losing it then isn't clicking away.
            self.was_focused = false;
        } else if focused == Some(true) {
            self.was_focused = true;
        }
        self.shared.set_focused(focused == Some(true));
        if cfg!(target_os = "macos")
            && !matches!(self.screen, Screen::Bring(_))
            && self.was_focused
            && focused == Some(false)
            && self.opened.elapsed() > Duration::from_millis(300)
        {
            self.close(&ctx);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            crate::platform::cancel_close(&ctx);
            self.close(&ctx);
            return;
        }

        let p = Self::palette(&ctx);
        let unlocked = self.shared.vault.lock().unwrap().is_some();
        if !unlocked {
            self.screen = Screen::List;
        } else {
            self.take_bring(&ctx);
            if self.closing {
                return;
            }
        }
        if !matches!(self.screen, Screen::Bring(_)) {
            self.widen(&ctx, false);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.bg)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ui, |ui| {
                // No title bar: drag the popup by any spot that isn't a field.
                let bg = ui.interact(
                    ui.max_rect(),
                    egui::Id::unique("move-window"),
                    Sense::drag(),
                );
                if bg.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if !unlocked {
                    self.locked(ui, &p);
                } else {
                    match &self.screen {
                        Screen::List => self.list(ui, &p),
                        Screen::Entry(id) => {
                            let id = *id;
                            self.entry(ui, &p, id)
                        }
                        Screen::Edit(_) => self.form(ui, &p),
                        Screen::Bring(_) => self.bring(ui, &p),
                    }
                }
            });
        // The clipboard countdown and the busy line tick on their own.
        if self.shared.status_ticks() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

// --- pieces -------------------------------------------------------------------------------------

pub fn footer(ui: &mut Ui, p: &Palette, shared: &Shared, hints: &str) {
    let rect = ui.available_rect_before_wrap();
    let y = rect.bottom() - 30.0;
    ui.painter()
        .hline(rect.x_range(), y, egui::Stroke::new(1.0, p.border));
    let status = shared.status_line();
    let (text, color) = match &status {
        Some(Status::Error(e)) => (e.clone(), p.negative),
        Some(Status::Busy(b)) => (b.clone(), p.base),
        Some(Status::Info(i)) => (i.clone(), p.positive),
        None => (hints.to_string(), p.subdue),
    };
    ui.painter().text(
        egui::pos2(rect.left() + 18.0, y + 15.0),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(12.0),
        color,
    );
}

pub fn key_label(k: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{k}")
    } else {
        format!("Ctrl+{k}")
    }
}

/// A text button with no box: the aside's actions.
pub fn action(ui: &mut Ui, p: &Palette, label: &str, keys: &str) -> bool {
    let r = ui.add(
        egui::Label::new(RichText::new(label).color(p.primary).size(14.0)).sense(Sense::click()),
    );
    let r = if keys.is_empty() {
        r
    } else {
        r.on_hover_text(keys)
    };
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.clicked()
}

/// A text field keeps its own undo history: drop it for the fields that held a password, so no
/// copy outlives the field.
fn forget_secret_fields(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_by_type::<egui::text_edit::TextEditState>());
}

/// Focus goes to a field before it's drawn, so the keys typed right after a switch land in it.
pub fn focus_now(ui: &Ui, id: &str) {
    ui.memory_mut(|m| m.request_focus(egui::Id::unique(id)));
}

pub fn big_field<'a>(
    text: &'a mut dyn egui::TextBuffer,
    hint: &str,
    p: &Palette,
) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text)
        .hint_text(RichText::new(hint).color(p.subdue).size(20.0))
        .font(FontId::proportional(20.0))
        .text_color(p.hi)
        .frame(egui::Frame::NONE)
        .desired_width(f32::INFINITY)
}

impl App {
    fn locked(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, K::Escape)) {
            self.close(&ctx);
            return;
        }
        let path = self.shared.vault_path();
        let busy = matches!(self.shared.status_line(), Some(Status::Busy(_)));
        let found = path.as_ref().is_some_and(|p| p.exists());
        if !found {
            ui.add_space((ui.available_height() * 0.26).max(26.0));
        }
        // Locked, the password goes where the search does: one field, in one place, that always has
        // the keys, and Enter turns it into the search.
        egui::Frame::new().inner_margin(if found { FIELD_MARGIN } else { egui::Margin::symmetric(22, 0) }).show(ui, |ui| {
            if found {
                let name = path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if !busy {
                    focus_now(ui, "master");
                    self.focus = false;
                }
                let field = big_field(&mut *self.master, "Master password", p).password(true).id(egui::Id::unique("master"));
                let r = ui.add_enabled(!busy, field);
                ui.painter().hline(ui.max_rect().x_range().expand(f32::from(FIELD_MARGIN.left)), r.rect.bottom() + f32::from(FIELD_MARGIN.bottom) + ui.spacing().item_spacing.y, egui::Stroke::new(1.0, p.border));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(K::Enter)) || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, K::Enter));
                if enter && !busy {
                    let key = Key { password: std::mem::take(&mut self.master), keyfile: crate::shared::config().keyfile_path() };
                    self.master = Zeroizing::new(String::new());
                    self.shared.unlock(path.clone().unwrap(), key, Via::Typed);
                    forget_secret_fields(&ctx);
                    self.focus = true;
                }
                #[cfg(target_os = "macos")]
                if self.touch_ready && !self.touch_tried && !busy {
                    self.touch_tried = true;
                    crate::platform::touch::unlock(&self.shared, path.clone().unwrap());
                }
                ui.add_space(f32::from(FIELD_MARGIN.bottom) + 20.0);
                ui.label(RichText::new(format!("{name} is locked")).color(p.base).size(14.0));
                let hint = if self.touch_ready {
                    "Touch ID, or type its password and Enter. Then search right here."
                } else {
                    "Type its password and Enter. Then search right here."
                };
                ui.label(RichText::new(hint).color(p.subdue).size(12.0));
            } else {
                ui.label(RichText::new("Where's your KeePass file?").color(p.hi).size(18.0));
                ui.add_space(6.0);
                if self.focus {
                    focus_now(ui, "path");
                    self.focus = false;
                }
                let r = ui.add(big_field(&mut self.path_input, "~/sync/keepass/passwords.kdbx", p).font(FontId::proportional(15.0)).id(egui::Id::unique("path")));
                ui.painter().hline(r.rect.x_range(), r.rect.bottom() + 4.0, egui::Stroke::new(1.0, p.border));
                if r.lost_focus() && ui.input(|i| i.key_pressed(K::Enter)) {
                    match crate::shared::set_vault_path(&self.path_input) {
                        Ok(()) => self.focus = true,
                        Err(e) => self.shared.say(Status::Error(e)),
                    }
                }
                ui.add_space(14.0);
                ui.label(RichText::new("The .kdbx you use in KeePassXC or KeePassium. It's saved in the app's settings.").color(p.subdue).size(12.0));
            }
        });
        footer(ui, p, &self.shared, "Esc closes");
    }

    fn list(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        self.sync_items();
        let n = self.hits.len();
        let (down, up, pgdn, pgup, enter, tab, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, K::ArrowDown),
                i.consume_key(Modifiers::NONE, K::ArrowUp),
                i.consume_key(Modifiers::NONE, K::PageDown),
                i.consume_key(Modifiers::NONE, K::PageUp),
                i.consume_key(Modifiers::NONE, K::Enter),
                i.consume_key(Modifiers::NONE, K::Tab) || i.consume_key(CMD, K::Enter),
                i.consume_key(Modifiers::NONE, K::Escape),
            )
        });
        if ctx.input_mut(|i| i.consume_key(CMD, K::I)) {
            self.shared.ask_bring();
            ctx.request_repaint();
            return;
        }
        let (c_user, c_url, c_new, c_edit, c_lock) = ctx.input_mut(|i| {
            (
                i.consume_key(CMD, K::B),
                i.consume_key(CMD, K::U),
                i.consume_key(CMD, K::N),
                i.consume_key(CMD, K::E),
                i.consume_key(CMD, K::L),
            )
        });
        let mut scroll = false;
        if n > 0 {
            if down {
                self.selected = (self.selected + 1).min(n - 1);
                scroll = true;
            }
            if up {
                self.selected = self.selected.saturating_sub(1);
                scroll = true;
            }
            if pgdn {
                self.selected = (self.selected + 8).min(n - 1);
                scroll = true;
            }
            if pgup {
                self.selected = self.selected.saturating_sub(8);
                scroll = true;
            }
        }
        if esc {
            if self.query.is_empty() {
                self.close(&ctx);
            } else {
                self.query.clear();
            }
            return;
        }
        if c_lock {
            self.shared.lock();
            return;
        }
        if c_new {
            self.edit(None);
            return;
        }
        let cur = self.current().cloned();
        if let Some(item) = &cur {
            if enter {
                self.copy_password(&ctx, item.id);
                return;
            }
            if c_user {
                self.copy_user(&ctx, item);
                return;
            }
            if c_url {
                self.open_url(&ctx, item);
                return;
            }
            if tab {
                self.screen = Screen::Entry(item.id);
                return;
            }
            if c_edit {
                self.edit(Some(item.id));
                return;
            }
        } else if enter && !self.query.trim().is_empty() {
            self.edit(None);
            return;
        }

        // The search field.
        egui::Frame::new()
            .inner_margin(FIELD_MARGIN)
            .show(ui, |ui| {
                focus_now(ui, "search");
                self.focus = false;
                ui.add(
                    big_field(&mut self.query, "Search passwords", p)
                        .id(egui::Id::unique("search")),
                );
            });
        let top = ui.cursor().top();
        ui.painter().hline(
            ui.max_rect().x_range(),
            top,
            egui::Stroke::new(1.0, p.border),
        );
        ui.add_space(4.0);

        let footer_h = 32.0;
        let avail = ui.available_height() - footer_h;
        let mut clicked: Option<(usize, bool)> = None;
        egui::ScrollArea::vertical()
            .max_height(avail)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if n == 0 {
                    ui.add_space(18.0);
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(18, 0))
                        .show(ui, |ui| {
                            let msg = if self.items.is_empty() {
                                "The vault is empty.".to_string()
                            } else {
                                format!("Nothing called “{}”.", self.query.trim())
                            };
                            ui.label(RichText::new(msg).color(p.base).size(14.0));
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} adds it as a new password.",
                                    if self.query.trim().is_empty() {
                                        key_label("N")
                                    } else {
                                        "Enter".into()
                                    }
                                ))
                                .color(p.subdue)
                                .size(12.0),
                            );
                        });
                }
                for (row, &idx) in self.hits.iter().enumerate() {
                    let item = &self.items[idx];
                    let h = 38.0;
                    let (rect, r) =
                        ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::click());
                    let sel = row == self.selected;
                    if sel || r.hovered() {
                        let fill = if sel { p.hl } else { p.hl.gamma_multiply(0.5) };
                        ui.painter()
                            .rect_filled(rect.shrink2(egui::vec2(8.0, 1.0)), 6.0, fill);
                    }
                    let x = rect.left() + 18.0;
                    let title = ui.painter().layout_no_wrap(
                        item.title.clone(),
                        FontId::proportional(15.0),
                        if sel { p.hi } else { p.text },
                    );
                    let tw = title.size().x;
                    ui.painter().galley(
                        egui::pos2(x, rect.center().y - title.size().y / 2.0),
                        title,
                        p.text,
                    );
                    let sub = [item.user.as_str(), vault::host(&item.url).unwrap_or("")]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" · ");
                    if !sub.is_empty() {
                        let room = rect.right() - 18.0 - (x + tw + 16.0);
                        if room > 40.0 {
                            let g = ui.painter().layout(
                                sub,
                                FontId::proportional(12.5),
                                p.subdue,
                                f32::INFINITY,
                            );
                            let g = if g.size().x > room {
                                ui.painter().layout(
                                    elide(&item.user, room, 12.5),
                                    FontId::proportional(12.5),
                                    p.subdue,
                                    f32::INFINITY,
                                )
                            } else {
                                g
                            };
                            ui.painter().galley(
                                egui::pos2(x + tw + 16.0, rect.center().y - g.size().y / 2.0),
                                g,
                                p.subdue,
                            );
                        }
                    }
                    if !item.group.is_empty() && (rect.right() - x) > 420.0 {
                        let g = ui.painter().layout_no_wrap(
                            item.group.clone(),
                            FontId::proportional(11.5),
                            p.subdue.gamma_multiply(0.8),
                        );
                        let gx = rect.right() - 18.0 - g.size().x;
                        if gx > x + tw + 200.0 {
                            ui.painter().galley(
                                egui::pos2(gx, rect.center().y - g.size().y / 2.0),
                                g,
                                p.subdue,
                            );
                        }
                    }
                    if sel && scroll {
                        r.scroll_to_me(Some(Align::Center));
                    }
                    if r.double_clicked() {
                        clicked = Some((row, true));
                    } else if r.clicked() {
                        clicked = Some((row, false));
                    }
                }
            });
        if let Some((row, twice)) = clicked {
            self.selected = row;
            if let Some(item) = self.current().cloned() {
                if twice {
                    self.copy_password(&ctx, item.id);
                } else {
                    self.screen = Screen::Entry(item.id);
                }
            }
        }
        let hints = format!(
            "Enter copies · {} user name · Tab details · {} new · {} from Notes",
            key_label("B"),
            key_label("N"),
            key_label("I")
        );
        footer(ui, p, &self.shared, &hints);
    }

    fn entry(&mut self, ui: &mut Ui, p: &Palette, id: EntryId) {
        let ctx = ui.ctx().clone();
        self.sync_items();
        let Some(item) = self.items.iter().find(|i| i.id == id).cloned() else {
            self.screen = Screen::List;
            return;
        };
        let (back, enter, c_user, c_url, c_edit, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, K::ArrowLeft)
                    || i.consume_key(Modifiers::NONE, K::Backspace)
                    || i.consume_key(Modifiers::SHIFT, K::Tab),
                i.consume_key(Modifiers::NONE, K::Enter),
                i.consume_key(CMD, K::B),
                i.consume_key(CMD, K::U),
                i.consume_key(CMD, K::E),
                i.consume_key(Modifiers::NONE, K::Escape),
            )
        });
        if back || esc {
            self.reveal = None;
            self.screen = Screen::List;
            self.focus = true;
            return;
        }
        if enter {
            self.copy_password(&ctx, id);
            return;
        }
        if c_user {
            self.copy_user(&ctx, &item);
            return;
        }
        if c_url {
            self.open_url(&ctx, &item);
            return;
        }
        if c_edit {
            self.edit(Some(id));
            return;
        }

        let footer_h = 32.0;
        let full = ui.available_rect_before_wrap();
        let aside_w = 170.0;
        let article = egui::Rect::from_min_max(
            full.min + egui::vec2(22.0, 20.0),
            egui::pos2(
                full.right() - aside_w - 20.0,
                full.bottom() - footer_h - 8.0,
            ),
        );
        let aside = egui::Rect::from_min_max(
            egui::pos2(full.right() - aside_w, full.top() + 24.0),
            egui::pos2(full.right() - 18.0, full.bottom() - footer_h - 8.0),
        );
        let mut act: Option<&str> = None;

        ui.scope_builder(egui::UiBuilder::new().max_rect(article), |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(RichText::new(&item.title).color(p.hi).size(22.0));
                    ui.add_space(2.0);
                    let mut meta = Vec::new();
                    if !item.group.is_empty() {
                        meta.push(item.group.clone());
                    }
                    if let Some(m) = &item.modified {
                        meta.push(format!("changed {m}"));
                    }
                    if !meta.is_empty() {
                        ui.label(RichText::new(meta.join(" · ")).color(p.subdue).size(12.0));
                    }
                    ui.add_space(16.0);
                    let line = |ui: &mut Ui, label: &str, value: &str| {
                        ui.label(RichText::new(label).color(p.subdue).size(12.0));
                        ui.label(RichText::new(value).color(p.text).size(15.0));
                        ui.add_space(10.0);
                    };
                    if !item.user.is_empty() {
                        line(ui, "User name", &item.user);
                    }
                    if !item.url.is_empty() {
                        line(ui, "Website", &item.url);
                    }
                    ui.label(RichText::new("Password").color(p.subdue).size(12.0));
                    let shown = self
                        .reveal
                        .as_ref()
                        .filter(|(rid, _)| *rid == id)
                        .map(|(_, s)| s.to_string());
                    let r = match shown {
                        Some(pw) => ui.add(
                            egui::Label::new(
                                RichText::new(pw)
                                    .color(p.hi)
                                    .size(15.0)
                                    .family(egui::FontFamily::Monospace),
                            )
                            .sense(Sense::click()),
                        ),
                        None if item.has_password => ui.add(
                            egui::Label::new(
                                RichText::new("•••••••••••• show").color(p.base).size(15.0),
                            )
                            .sense(Sense::click()),
                        ),
                        None => ui.label(RichText::new("none").color(p.subdue).size(15.0)),
                    };
                    if r.clicked() {
                        if self.reveal.is_some() {
                            self.reveal = None;
                        } else if let Some(pw) = self
                            .shared
                            .vault
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|v| v.password(id))
                        {
                            self.reveal = Some((id, pw));
                        }
                    }
                    ui.add_space(10.0);
                    if !item.notes.trim().is_empty() {
                        ui.label(RichText::new("Notes").color(p.subdue).size(12.0));
                        ui.add(
                            egui::Label::new(
                                RichText::new(item.notes.trim()).color(p.text).size(14.0),
                            )
                            .wrap(),
                        );
                    }
                });
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(aside), |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            if action(ui, p, "Copy password", "Enter") {
                act = Some("pw");
            }
            if !item.user.is_empty() && action(ui, p, "Copy user name", &key_label("B")) {
                act = Some("user");
            }
            if !item.url.is_empty() && action(ui, p, "Open website", &key_label("U")) {
                act = Some("url");
            }
            if action(ui, p, "Edit", &key_label("E")) {
                act = Some("edit");
            }
            ui.add_space(6.0);
            if action(ui, p, "Back", "Esc") {
                act = Some("back");
            }
        });
        // The line between the article and its aside.
        ui.painter().vline(
            aside.left() - 14.0,
            aside.top()..=aside.bottom(),
            egui::Stroke::new(1.0, p.border),
        );
        match act {
            Some("pw") => self.copy_password(&ctx, id),
            Some("user") => self.copy_user(&ctx, &item),
            Some("url") => self.open_url(&ctx, &item),
            Some("edit") => self.edit(Some(id)),
            Some("back") => {
                self.reveal = None;
                self.screen = Screen::List;
                self.focus = true;
            }
            _ => {}
        }
        ui.allocate_rect(full, Sense::hover());
        footer(
            ui,
            p,
            &self.shared,
            &format!(
                "Enter copies the password · {} edit · Esc back",
                key_label("E")
            ),
        );
    }

    fn form(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let busy = matches!(self.shared.status_line(), Some(Status::Busy(_)));
        let (save, esc, regen) = ctx.input_mut(|i| {
            (
                i.consume_key(CMD, K::S) || i.consume_key(CMD, K::Enter),
                i.consume_key(Modifiers::NONE, K::Escape),
                i.consume_key(CMD, K::G),
            )
        });
        let Screen::Edit(form) = &mut self.screen else {
            return;
        };
        if esc && !busy {
            let back = form.draft.id.map_or(Screen::List, Screen::Entry);
            self.screen = back;
            forget_secret_fields(&ctx);
            self.focus = true;
            return;
        }
        if regen {
            form.draft.password = vault::generate(20);
            form.show_password = true;
        }
        let new = form.draft.id.is_none();
        let mut do_save = save;
        let mut cancel = false;
        let footer_h = 32.0;
        let full = ui.available_rect_before_wrap();
        let body = egui::Rect::from_min_max(
            full.min + egui::vec2(22.0, 18.0),
            egui::pos2(full.right() - 22.0, full.bottom() - footer_h - 6.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(if new { "New password" } else { "Edit" })
                            .color(p.hi)
                            .size(20.0),
                    );
                    ui.add_space(10.0);
                    let field = |ui: &mut Ui,
                                 label: &str,
                                 text: &mut dyn egui::TextBuffer,
                                 password: bool,
                                 focus: bool| {
                        ui.label(RichText::new(label).color(p.subdue).size(12.0));
                        if focus {
                            focus_now(ui, label);
                        }
                        let r = ui.add(
                            egui::TextEdit::singleline(text)
                                .id(egui::Id::unique(label))
                                .font(FontId::proportional(15.0))
                                .text_color(p.hi)
                                .password(password)
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY),
                        );
                        ui.painter().hline(
                            r.rect.x_range(),
                            r.rect.bottom() + 3.0,
                            egui::Stroke::new(
                                1.0,
                                if r.has_focus() { p.primary } else { p.border },
                            ),
                        );
                        ui.add_space(10.0);
                    };
                    let first = form.first_frame;
                    form.first_frame = false;
                    let untitled = form.draft.title.is_empty();
                    field(
                        ui,
                        "Title",
                        &mut form.draft.title,
                        false,
                        first && new && untitled,
                    );
                    field(
                        ui,
                        "User name",
                        &mut form.draft.user,
                        false,
                        first && (!new || !untitled),
                    );
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Password").color(p.subdue).size(12.0));
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if action(ui, p, if form.show_password { "Hide" } else { "Show" }, "") {
                                form.show_password = !form.show_password;
                            }
                            ui.add_space(10.0);
                            if action(ui, p, "Generate", &key_label("G")) {
                                form.draft.password = vault::generate(20);
                                form.show_password = true;
                            }
                        });
                    });
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut *form.draft.password)
                            .id(egui::Id::unique("pw-field"))
                            .font(FontId::monospace(15.0))
                            .text_color(p.hi)
                            .password(!form.show_password)
                            .frame(egui::Frame::NONE)
                            .desired_width(f32::INFINITY),
                    );
                    ui.painter().hline(
                        r.rect.x_range(),
                        r.rect.bottom() + 3.0,
                        egui::Stroke::new(1.0, if r.has_focus() { p.primary } else { p.border }),
                    );
                    ui.add_space(10.0);
                    field(ui, "Website", &mut form.draft.url, false, false);
                    if form.groups.len() > 1 {
                        ui.label(RichText::new("Group").color(p.subdue).size(12.0));
                        let current = form
                            .groups
                            .iter()
                            .find(|g| Some(g.0) == form.draft.group)
                            .map(|g| g.1.clone())
                            .unwrap_or_default();
                        egui::ComboBox::from_id_salt("group")
                            .selected_text(current)
                            .width(ui.available_width().min(320.0))
                            .show_ui(ui, |ui| {
                                for (gid, name) in &form.groups {
                                    ui.selectable_value(&mut form.draft.group, Some(*gid), name);
                                }
                            });
                        ui.add_space(10.0);
                    }
                    ui.label(RichText::new("Notes").color(p.subdue).size(12.0));
                    let r = ui.add(
                        egui::TextEdit::multiline(&mut form.draft.notes)
                            .font(FontId::proportional(14.0))
                            .text_color(p.text)
                            .frame(egui::Frame::NONE)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    ui.painter().hline(
                        r.rect.x_range(),
                        r.rect.bottom() + 3.0,
                        egui::Stroke::new(1.0, if r.has_focus() { p.primary } else { p.border }),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let save_btn = egui::Button::new(
                            RichText::new(if busy { "Saving…" } else { "Save" })
                                .color(p.on_primary)
                                .size(14.0),
                        )
                        .fill(p.primary)
                        .stroke(egui::Stroke::NONE);
                        if ui.add_enabled(!busy, save_btn).clicked() {
                            do_save = true;
                        }
                        ui.add_space(8.0);
                        if !busy && action(ui, p, "Cancel", "Esc") {
                            cancel = true;
                        }
                    });
                });
        });
        if cancel {
            self.screen = form.draft.id.map_or(Screen::List, Screen::Entry);
            forget_secret_fields(&ctx);
            self.focus = true;
            return;
        }
        if do_save && !busy {
            if form.draft.title.trim().is_empty() && form.draft.url.trim().is_empty() {
                self.shared
                    .say(Status::Error("Give it a title or a website".into()));
            } else {
                form.draft.title = form.draft.title.trim().to_string();
                form.draft.url = form.draft.url.trim().to_string();
                self.shared.save(form.draft.clone());
            }
        }
        ui.allocate_rect(full, Sense::hover());
        // A finished save goes back to the entry it made or changed.
        if let Some(id) = self.shared.take_saved() {
            self.screen = Screen::Entry(id);
            forget_secret_fields(&ctx);
            self.query.clear();
            return;
        }
        footer(
            ui,
            p,
            &self.shared,
            &format!(
                "{} saves · {} new password · Esc cancels",
                key_label("S"),
                key_label("G")
            ),
        );
    }
}

/// Cuts `s` to about `width` pixels of `size`-point text, with an ellipsis.
fn elide(s: &str, width: f32, size: f32) -> String {
    let max = ((width / (size * 0.6)) as usize).max(4);
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 1).collect::<String>() + "…"
    }
}
