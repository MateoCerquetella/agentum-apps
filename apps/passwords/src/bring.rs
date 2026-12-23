//! Bring in from Notes: every account found in your notes in one table, to correct and tick. What's
//! ticked goes to the vault's "From Notes" group and out of the notes. Nothing changes until then,
//! and nothing here leaves this computer.
use crate::app::{action, big_field, focus_now, footer, key_label};
use crate::look::Palette;
use crate::notes::{self, Note, Row, Sealed};
use crate::shared::{Shared, Status};
use crate::vault::Draft;
use eframe::egui::{self, Align, FontId, Key as K, Modifiers, RichText, Sense, Ui};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use zeroize::Zeroizing;

pub const SIZE: [f32; 2] = [1120.0, 720.0];
const GROUP: &str = "From Notes";
const SIDE: f32 = 22.0;

/// What a background step came back with.
enum Ready {
    Loaded(Result<(Vec<Note>, Vec<Sealed>), String>),
    Opened(Vec<Note>, Vec<Sealed>),
    Moved(Vec<Note>, Result<Report, String>),
}

pub struct Report {
    entries: usize,
    deleted: usize,
    shortened: usize,
    /// Notes left as they were, and why.
    skipped: Vec<(String, String)>,
}

enum Step {
    Wait(&'static str),
    Password,
    Table,
    Failed(String),
    Done(Report),
}

pub struct Bring {
    step: Step,
    dir: PathBuf,
    job: Option<Receiver<Ready>>,
    notes: Vec<Note>,
    /// From here on, notes with nothing private found in them.
    quiet: usize,
    sealed: Vec<Sealed>,
    password: Zeroizing<String>,
    wrong: bool,
    /// Notes (by id) showing their rows, and the ones showing their text.
    open: HashSet<String>,
    text: HashSet<String>,
    /// Rows the vault has already, by note id and row.
    known: HashSet<(String, usize)>,
    hide: bool,
    leaving: bool,
}

/// What `rows` become: an entry per account, and one per note for its text.
fn drafts(note: &Note) -> Vec<Draft> {
    let draft = |r: &Row| Draft {
        title: r.title.trim().into(),
        user: r.user.trim().into(),
        password: r.password.clone(),
        url: r.url.trim().into(),
        notes: r.other.to_string(),
        ..Draft::default()
    };
    // Its tag, so that "northwind" finds the "Homebanking" of the note "Northwind Bank".
    let tag = note.title.replace([',', ';'], " ");
    let mut out = Vec::new();
    let mut text: Option<Draft> = None;
    for row in note.rows.iter().filter(|r| r.on) {
        // Text you gave a name of its own is an entry of its own.
        if row.is_account() || row.title.trim() != note.title {
            out.push(draft(row));
        } else if let Some(t) = &mut text {
            t.notes.push_str("\n\n");
            t.notes.push_str(&row.other);
        } else {
            text = Some(draft(row));
        }
    }
    out.extend(text);
    out.iter_mut().for_each(|d| d.tags = vec![tag.clone()]);
    out
}

/// The notes about to change, whole, as one more entry: whatever the table got wrong is still there.
fn originals(notes: &[Note]) -> Draft {
    let mut all = String::new();
    for n in notes.iter().filter(|n| n.ticked() > 0) {
        all.push_str(&format!("===== {} =====\n{}\n\n", n.title, n.text.trim()));
    }
    Draft {
        title: "Notes before the move".into(),
        notes: all,
        ..Draft::default()
    }
}

impl Bring {
    pub fn new() -> Bring {
        Bring {
            step: Step::Wait("Reading your notes…"),
            dir: notes::folder(),
            job: None,
            notes: Vec::new(),
            quiet: 0,
            sealed: Vec::new(),
            password: Zeroizing::default(),
            wrong: false,
            open: HashSet::new(),
            text: HashSet::new(),
            known: HashSet::new(),
            hide: false,
            leaving: false,
        }
    }

    /// Nothing to come back to after the window closes.
    pub fn over(&self) -> bool {
        matches!(self.step, Step::Done(_) | Step::Failed(_))
    }

    fn work(
        &mut self,
        shared: &Shared,
        what: &'static str,
        f: impl FnOnce() -> Ready + Send + 'static,
    ) {
        let (tx, rx) = channel();
        self.step = Step::Wait(what);
        self.job = Some(rx);
        let ctx = shared.ctx.lock().unwrap().clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    /// The table, with the notes worth a look first.
    fn lay_out(&mut self, shared: &Shared) {
        self.notes
            .sort_by_key(|n| (n.ticked() == 0, !n.locked, n.title.to_lowercase()));
        self.quiet = self.notes.partition_point(|n| n.ticked() > 0);
        let found = self.notes[..self.quiet].iter();
        self.open = found.map(|n| n.id.clone()).collect();
        self.known.clear();
        for n in 0..self.notes.len() {
            for r in 0..self.notes[n].rows.len() {
                self.look_up(shared, n, r);
            }
        }
        self.step = Step::Table;
    }

    /// Whether the vault has row `r` of note `n` already.
    fn look_up(&mut self, shared: &Shared, n: usize, r: usize) {
        let note = &self.notes[n];
        let row = Row {
            on: true,
            ..note.rows[r].clone()
        };
        let key = (note.id.clone(), r);
        let draft = Draft {
            title: row.title.trim().into(),
            user: row.user.trim().into(),
            password: row.password.clone(),
            url: row.url.trim().into(),
            notes: row.other.to_string(),
            ..Draft::default()
        };
        let vault = shared.vault.lock().unwrap();
        if row.is_account() && vault.as_ref().is_some_and(|v| v.knows(&draft)) {
            self.known.insert(key);
        } else {
            self.known.remove(&key);
        }
    }

    fn advance(&mut self, shared: &Arc<Shared>) {
        if self.job.is_none() && matches!(self.step, Step::Wait(_)) {
            let dir = self.dir.clone();
            self.work(shared, "Reading your notes…", move || {
                Ready::Loaded(notes::load(&dir))
            });
        }
        let ready = match self.job.as_ref().map(Receiver::try_recv) {
            Some(Ok(ready)) => ready,
            Some(Err(TryRecvError::Disconnected)) => {
                self.job = None;
                self.step =
                    Step::Failed("Something went wrong; your notes weren't touched.".into());
                return;
            }
            _ => return,
        };
        self.job = None;
        match ready {
            Ready::Loaded(Err(e)) => self.step = Step::Failed(e),
            Ready::Loaded(Ok((open, sealed))) => {
                (self.notes, self.sealed) = (open, sealed);
                if self.notes.is_empty() && self.sealed.is_empty() {
                    let dir = self.dir.display();
                    self.step = Step::Failed(format!("There are no notes in {dir}."));
                } else if self.sealed.is_empty() {
                    self.lay_out(shared);
                } else {
                    self.step = Step::Password;
                }
            }
            Ready::Opened(open, left) => {
                self.wrong = open.is_empty();
                self.sealed = left;
                if self.wrong {
                    self.step = Step::Password;
                } else {
                    self.notes.extend(open);
                    self.lay_out(shared);
                }
            }
            Ready::Moved(notes, Err(e)) => {
                self.notes = notes;
                self.step = Step::Table;
                shared.say(Status::Error(e));
            }
            Ready::Moved(_, Ok(report)) => {
                self.notes.clear();
                self.step = Step::Done(report);
            }
        }
    }

    /// Saves what's ticked, checks the saved vault, and only then changes the notes.
    fn go(&mut self, shared: &Arc<Shared>) {
        let Some(mut vault) = shared.vault.lock().unwrap().clone() else {
            return;
        };
        let notes = std::mem::take(&mut self.notes);
        let (me, dir) = (shared.clone(), self.dir.clone());
        self.work(shared, "Moving them to the vault…", move || {
            let mut all: Vec<Draft> = notes.iter().flat_map(drafts).collect();
            let entries = all.len();
            all.push(originals(&notes));
            let backups = crate::shared::state_dir().join("backups");
            if let Err(e) = vault.add_all(GROUP, &all, &backups) {
                return Ready::Moved(notes, Err(e));
            }
            me.replace(vault);
            let mut report = Report {
                entries,
                deleted: 0,
                shortened: 0,
                skipped: Vec::new(),
            };
            for n in notes.iter().filter(|n| n.ticked() > 0) {
                match (n.settle(&dir), n.rest()) {
                    (Ok(()), None) => report.deleted += 1,
                    (Ok(()), Some(_)) => report.shortened += 1,
                    (Err(e), _) => report.skipped.push((n.title.clone(), e)),
                }
            }
            Ready::Moved(notes, Ok(report))
        });
    }

    /// Draws it. True: you're leaving.
    pub fn show(&mut self, ui: &mut Ui, p: &Palette, shared: &Arc<Shared>) -> bool {
        let ctx = ui.ctx().clone();
        self.advance(shared);
        let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, K::Escape));
        let full = ui.available_rect_before_wrap();
        let body = egui::Rect::from_min_max(
            full.min + egui::vec2(SIDE, 18.0),
            egui::pos2(full.right() - SIDE, full.bottom() - 36.0),
        );
        let mut leave = false;
        let mut hints = "Esc closes".to_string();
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| match &self.step {
            Step::Wait(what) => {
                ui.label(RichText::new(*what).color(p.base).size(15.0));
                // Not halfway through a move.
                leave = esc && !self.notes.is_empty();
            }
            Step::Failed(e) => {
                ui.label(RichText::new(e).color(p.text).size(15.0));
                leave = esc;
            }
            Step::Done(report) => {
                done(ui, p, report);
                leave = esc;
            }
            Step::Password => leave = self.ask(ui, p, shared) || esc,
            Step::Table => {
                hints = format!(
                    "Tick what goes to the vault; the rest stays in the note · {} moves them · Esc closes",
                    key_label("Enter")
                );
                if esc {
                    if let Some(id) = ctx.memory(|m| m.focused()) {
                        ctx.memory_mut(|m| m.surrender_focus(id));
                    } else {
                        leave = std::mem::replace(&mut self.leaving, true);
                    }
                }
                if ctx.input(|i| i.pointer.any_pressed()) {
                    self.leaving = false;
                }
                if self.leaving {
                    hints = "Nothing has been moved yet. Esc again closes without moving anything.".into();
                }
                self.table(ui, p, shared);
            }
        });
        ui.allocate_rect(full, Sense::hover());
        footer(ui, p, shared, &hints);
        leave
    }

    /// The notes password, for the locked ones. True: you're leaving.
    fn ask(&mut self, ui: &mut Ui, p: &Palette, shared: &Arc<Shared>) -> bool {
        let n = self.sealed.len();
        let all = n + self.notes.len();
        ui.add_space(ui.available_height() * 0.22);
        let says = match (self.wrong, n) {
            (true, _) => "That isn't the notes password. Try again.".to_string(),
            (_, 1) => format!("1 of your {all} notes is locked."),
            _ => format!("{n} of your {all} notes are locked."),
        };
        let color = if self.wrong { p.negative } else { p.text };
        ui.label(RichText::new(says).color(color).size(15.0));
        ui.add_space(8.0);
        if ui.memory(|m| m.focused().is_none()) {
            focus_now(ui, "notes-password");
        }
        let field = big_field(&mut *self.password, "Notes password", p)
            .password(true)
            .id(egui::Id::unique("notes-password"));
        let r = ui.add(field);
        ui.painter().hline(
            r.rect.x_range(),
            r.rect.bottom() + 4.0,
            egui::Stroke::new(1.0, p.border),
        );
        ui.add_space(14.0);
        let hint = self
            .sealed
            .iter()
            .map(|s| s.hint.as_str())
            .find(|h| !h.is_empty());
        let mut line = "The one you type in Notes to open them. Enter to open.".to_string();
        if let Some(h) = hint {
            line = format!("Your hint: {h}");
        }
        ui.label(RichText::new(line).color(p.subdue).size(12.0));
        ui.add_space(8.0);
        if r.lost_focus() && ui.input(|i| i.key_pressed(K::Enter)) && !self.password.is_empty() {
            let password = std::mem::take(&mut self.password);
            let sealed = std::mem::take(&mut self.sealed);
            self.work(shared, "Opening the locked notes…", move || {
                let (open, left) = notes::unseal(sealed, &password);
                Ready::Opened(open, left)
            });
        } else if !self.notes.is_empty() && action(ui, p, "Go on without them", "") {
            self.wrong = false;
            self.lay_out(shared);
        }
        false
    }

    fn table(&mut self, ui: &mut Ui, p: &Palette, shared: &Arc<Shared>) {
        let (mut accounts, mut texts, mut from) = (0, 0, 0);
        for n in self.notes.iter().filter(|n| n.ticked() > 0) {
            let all = drafts(n);
            let has =
                |d: &&Draft| !(d.user.is_empty() && d.password.is_empty() && d.url.is_empty());
            let found = all.iter().filter(has).count();
            (accounts, texts, from) = (accounts + found, texts + all.len() - found, from + 1);
        }
        let mut go = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, K::Enter));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Bring in from Notes").color(p.hi).size(20.0));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let button = egui::Button::new(
                    RichText::new("Move to the vault")
                        .color(p.on_primary)
                        .size(14.0),
                )
                .fill(p.primary)
                .stroke(egui::Stroke::NONE);
                go |= ui.add_enabled(from > 0, button).clicked();
                ui.add_space(12.0);
                let label = if self.hide {
                    "Show passwords"
                } else {
                    "Hide passwords"
                };
                if action(ui, p, label, "") {
                    self.hide = !self.hide;
                }
            });
        });
        ui.add_space(2.0);
        let says = if from == 0 {
            "Nothing is ticked.".to_string()
        } else {
            format!(
                "{} and {} from {}.",
                count(accounts, "account", "accounts"),
                count(texts, "text", "texts"),
                count(from, "note", "notes")
            )
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(says).color(p.base).size(13.0));
            if !self.sealed.is_empty() {
                let n = self.sealed.len();
                let still = if n == 1 { "note is" } else { "notes are" };
                let line = format!("{n} {still} still locked.");
                ui.label(RichText::new(line).color(p.base).size(13.0));
                if action(ui, p, "Unlock", "") {
                    self.step = Step::Password;
                }
            }
        });
        if !matches!(self.step, Step::Table) {
            return;
        }
        ui.add_space(10.0);

        let cols = Cols::new(ui.available_width() - 14.0);
        let y = ui.cursor().top();
        let mut x = ui.max_rect().left() + cols.tick;
        for (name, w) in ["Title", "User", "Password", "Site", "Other"]
            .iter()
            .zip(cols.w)
        {
            let at = egui::pos2(x, y);
            let font = FontId::proportional(12.0);
            ui.painter()
                .text(at, egui::Align2::LEFT_TOP, name, font, p.subdue);
            x += w + GAP;
        }
        ui.add_space(20.0);
        let line = |ui: &Ui, y: f32| {
            let stroke = egui::Stroke::new(1.0, p.border);
            ui.painter().hline(ui.max_rect().x_range(), y, stroke);
        };
        line(ui, ui.cursor().top());

        let mut edited = Vec::new();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for n in 0..self.notes.len() {
                    if n == self.quiet {
                        ui.add_space(18.0);
                        let says = "Nothing private found in these. Tick one to move it anyway.";
                        ui.label(RichText::new(says).color(p.subdue).size(12.0));
                    }
                    self.head(ui, p, n);
                    let note = &mut self.notes[n];
                    if self.text.contains(&note.id) {
                        egui::Frame::new()
                            .inner_margin(egui::Margin {
                                left: cols.tick as i8,
                                bottom: 8,
                                ..Default::default()
                            })
                            .show(ui, |ui| {
                                let text = RichText::new(note.text.trim()).color(p.base).size(13.0);
                                ui.add(egui::Label::new(text).selectable(true).wrap());
                            });
                    }
                    if self.open.contains(&note.id) {
                        for r in 0..note.rows.len() {
                            let known = self.known.contains(&(note.id.clone(), r));
                            let id = (note.id.as_str(), r);
                            if cells(ui, p, &cols, id, &mut note.rows[r], known, self.hide) {
                                edited.push((n, r));
                            }
                        }
                    }
                    ui.add_space(4.0);
                    line(ui, ui.cursor().top());
                }
            });
        for (n, r) in edited {
            self.look_up(shared, n, r);
        }
        if go && from > 0 {
            self.go(shared);
        }
    }

    /// A note's own line: tick all of it, what will be left of it, and its text.
    fn head(&mut self, ui: &mut Ui, p: &Palette, n: usize) {
        let note = &mut self.notes[n];
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let on = note.ticked();
            let mut all = on == note.rows.len();
            let some = on > 0 && !all;
            let tick = egui::Checkbox::without_text(&mut all).indeterminate(some);
            if ui.add(tick).changed() {
                note.rows.iter_mut().for_each(|r| r.on = all);
                self.open.insert(note.id.clone());
            }
            let title = RichText::new(&note.title).color(p.hi).size(15.0);
            let title = egui::Label::new(title).truncate().sense(Sense::click());
            let room = ui.available_width() - 330.0;
            let r = ui
                .scope(|ui| {
                    ui.set_max_width(room.max(120.0));
                    ui.add(title)
                })
                .inner;
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() && !self.open.remove(&note.id) {
                self.open.insert(note.id.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                let shown = self.text.contains(&note.id);
                if action(
                    ui,
                    p,
                    if shown {
                        "Hide the note"
                    } else {
                        "See the note"
                    },
                    "",
                ) {
                    if shown {
                        self.text.remove(&note.id);
                    } else {
                        self.text.insert(note.id.clone());
                    }
                }
                ui.add_space(10.0);
                let (says, color) = match note.rest() {
                    _ if on == 0 && note.locked => ("stays locked".into(), p.subdue),
                    _ if on == 0 => ("stays as it is".into(), p.subdue),
                    None => ("all of it moves, the note goes".into(), p.base),
                    Some(rest) => {
                        let title = usize::from(!rest.trim_start().is_empty());
                        let left = rest.lines().filter(|l| !l.trim().is_empty()).count() - title;
                        let left = count(left.max(1), "line stays", "lines stay");
                        if note.locked {
                            (format!("{left}, not locked any more"), p.negative)
                        } else {
                            (left, p.base)
                        }
                    }
                };
                ui.label(RichText::new(says).color(color).size(12.0));
            });
        });
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

const GAP: f32 = 12.0;

struct Cols {
    tick: f32,
    w: [f32; 5],
}

impl Cols {
    fn new(width: f32) -> Cols {
        let tick = 28.0;
        let room = width - tick - GAP * 4.0;
        Cols {
            tick,
            w: [0.17, 0.22, 0.18, 0.15, 0.28].map(|part| (room * part).floor()),
        }
    }
}

/// One row. True: a cell changed.
fn cells(
    ui: &mut Ui,
    p: &Palette,
    cols: &Cols,
    id: (&str, usize),
    row: &mut Row,
    known: bool,
    hide: bool,
) -> bool {
    let mut changed = false;
    let ink = if row.on { p.hi } else { p.subdue };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            egui::vec2(cols.tick, 22.0),
            egui::Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_width(cols.tick);
                ui.checkbox(&mut row.on, "");
            },
        );
        let hint = if known { "already in the vault" } else { "" };
        let fields: [(&mut dyn egui::TextBuffer, bool); 5] = [
            (&mut row.title, false),
            (&mut row.user, false),
            (&mut *row.password, true),
            (&mut row.url, false),
            (&mut *row.other, false),
        ];
        for (col, (text, secret)) in fields.into_iter().enumerate() {
            let w = cols.w[col];
            let edit = if col == 4 {
                egui::TextEdit::multiline(text)
                    .desired_rows(1)
                    .hint_text(RichText::new(hint).color(p.positive).size(12.5))
            } else {
                egui::TextEdit::singleline(text)
            };
            let font = if secret {
                FontId::monospace(13.0)
            } else {
                FontId::proportional(13.0)
            };
            let edit = edit
                .id(egui::Id::unique(("bring", id, col)))
                .font(font)
                .text_color(ink)
                .password(secret && hide)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(0, 3))
                .desired_width(w);
            let r = ui
                .allocate_ui_with_layout(
                    egui::vec2(w, 22.0),
                    egui::Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(w);
                        ui.add(edit)
                    },
                )
                .inner;
            let mut under = p.border.gamma_multiply(0.6);
            if r.has_focus() {
                under = p.primary;
            }
            let y = r.rect.bottom() + 1.0;
            let x = r.rect.left()..=r.rect.left() + w;
            ui.painter().hline(x, y, egui::Stroke::new(1.0, under));
            changed |= r.changed();
            ui.add_space(GAP);
        }
    });
    changed
}

fn done(ui: &mut Ui, p: &Palette, report: &Report) {
    let say = |ui: &mut Ui, s: String| ui.label(RichText::new(s).color(p.text).size(14.0));
    let entries = count(report.entries, "entry is", "entries are");
    let head = format!("{entries} in the vault");
    ui.label(RichText::new(head).color(p.hi).size(20.0));
    ui.add_space(10.0);
    say(
        ui,
        format!(
            "New ones are in the {GROUP} group. {} deleted, {} shortened.",
            count(report.deleted, "note", "notes"),
            count(report.shortened, "note", "notes")
        ),
    );
    if !report.skipped.is_empty() {
        ui.add_space(8.0);
        ui.label(
            RichText::new("Left as they were:")
                .color(p.negative)
                .size(14.0),
        );
        for (title, why) in &report.skipped {
            say(ui, format!("{title}: {why}"));
        }
    }
    ui.add_space(14.0);
    for line in [
        "The notes as they were are in there too, as “Notes before the move”. Delete that entry when you've checked the rest.",
        "Older copies can still be in Notes: open Recently Deleted there and delete them for good.",
    ] {
        ui.add(egui::Label::new(RichText::new(line).color(p.base).size(13.0)).wrap());
        ui.add_space(4.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_becomes_its_accounts_and_one_text() {
        let dir = std::env::temp_dir().join(format!("agentum-bring-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let md = "Claves; varias\n\nDNI 30.111\n\n## Netflix\n\nuser: ana\n\npass: Luna22\n\n## Otra\n\ncaja 4\n";
        std::fs::write(dir.join("a.md"), md).unwrap();
        let (mut open, _) = notes::load(&dir).unwrap();
        let note = &mut open[0];
        note.rows.iter_mut().for_each(|r| r.on = true);
        let made = drafts(note);
        let short: Vec<_> = made
            .iter()
            .map(|d| {
                (
                    d.title.as_str(),
                    d.user.as_str(),
                    d.password.as_str(),
                    d.notes.as_str(),
                )
            })
            .collect();
        assert_eq!(
            short,
            [
                ("Netflix", "ana", "Luna22", ""),
                ("Claves; varias", "", "", "DNI 30.111\n\nOtra\ncaja 4"),
            ]
        );
        assert!(made.iter().all(|d| d.tags == ["Claves  varias"]));
        // Named by you: an entry of its own. Unticked: not there. Whole, either way, in the copy.
        note.rows[0].title = "Mi DNI".into();
        note.rows[2].on = false;
        assert_eq!(drafts(note).len(), 2);
        assert_eq!(drafts(note)[0].title, "Mi DNI");
        assert!(originals(&open).notes.contains(md.trim()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
