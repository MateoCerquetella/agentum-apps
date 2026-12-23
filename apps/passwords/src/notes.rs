//! Accounts written down in Agentum Notes, as rows for the vault. A note's lines are read into a
//! table (title, user, password, site, other) that the "Bring in from Notes" screen shows for you
//! to correct; what you tick goes to the vault and leaves the note, the rest of the note stays.
//!
//! The rule everything here keeps: every line of a note but its title is in a row, and leaves the
//! note only when all the rows it's in do (a heading is in every row under it). Nothing is
//! dropped on the way.
//!
//! The notes are the Markdown files Agentum Notes keeps, including the ones it locked (`lock.js`
//! in Agentum: AES-256-GCM, the key from the notes password by PBKDF2-SHA256). They're only ever
//! decrypted in memory, here.
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// One line of the table. `text` rows are lines with no account in them: ticked ones of a note go
/// to the vault together, as one entry's notes.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub on: bool,
    pub title: String,
    pub user: String,
    pub password: Zeroizing<String>,
    pub url: String,
    pub other: Zeroizing<String>,
    /// The note's lines this row came from (0-based).
    pub lines: Vec<usize>,
}

impl Row {
    pub fn is_account(&self) -> bool {
        !(self.user.trim().is_empty() && self.password.is_empty() && self.url.trim().is_empty())
    }
}

pub struct Note {
    pub id: String,
    pub title: String,
    /// It was locked in Notes: everything in it starts ticked.
    pub locked: bool,
    /// The file as it was read. It's only changed while it still says this.
    raw: Zeroizing<String>,
    /// The note's text (the same as `raw`, unless it was locked).
    pub text: Zeroizing<String>,
    pub rows: Vec<Row>,
}

impl Note {
    fn new(id: String, raw: String, text: String, locked: bool) -> Note {
        // XML (the vault's insides) has no \r and no control characters.
        let text: String = text
            .replace("\r\n", "\n")
            .chars()
            .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
            .collect();
        let (title, rows) = parse(&text, locked);
        Note {
            id,
            title: if title.is_empty() {
                "Untitled note".into()
            } else {
                title
            },
            locked,
            raw: Zeroizing::new(raw),
            text: Zeroizing::new(text),
            rows,
        }
    }

    pub fn ticked(&self) -> usize {
        self.rows.iter().filter(|r| r.on).count()
    }

    /// What the note says once the ticked rows are gone. `None`: nothing but its title is left.
    pub fn rest(&self) -> Option<String> {
        let mut gone: Vec<bool> = vec![false; self.text.lines().count()];
        for on in [true, false] {
            let rows = self.rows.iter().filter(|r| r.on == on);
            rows.flat_map(|r| &r.lines).for_each(|l| gone[*l] = on);
        }
        let mut out = String::new();
        let mut blank = 0;
        let mut after_cut = false;
        let mut left = 0;
        for (n, line) in self.text.lines().enumerate() {
            if gone[n] {
                after_cut = true;
                continue;
            }
            if line.trim().is_empty() {
                blank += 1;
                continue;
            }
            if !out.is_empty() {
                // Where rows were cut out, one blank line instead of all the ones around them.
                let blank = if after_cut { blank.min(1) } else { blank };
                out.extend(std::iter::repeat_n('\n', blank + 1));
            }
            out.push_str(line);
            (blank, after_cut) = (0, false);
            left += 1;
        }
        let first = self.text.lines().position(|l| !l.trim().is_empty());
        let only_title = left == 1 && first.is_some_and(|f| !gone[f]);
        (left > 0 && !only_title).then(|| out + "\n")
    }

    /// Writes what's left of the note over its file, or removes the file when nothing is. Not into
    /// Recently Deleted: that would keep the passwords there, in plain text, for 30 days.
    pub fn settle(&self, dir: &Path) -> Result<(), String> {
        let path = dir.join(format!("{}.md", self.id));
        let _lock = lock(dir)?;
        let now = fs::read_to_string(&path).map_err(|e| format!("can't read it again: {e}"))?;
        if now != *self.raw {
            return Err("it changed meanwhile, so it was left as it is".into());
        }
        match self.rest() {
            None => fs::remove_file(&path).map_err(|e| format!("can't delete it: {e}")),
            Some(text) => {
                let tmp = dir.join(format!(".{}.agentum-passwords.tmp", self.id));
                let done = File::create(&tmp)
                    .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|_| f.sync_all()))
                    .and_then(|_| fs::set_permissions(&tmp, fs::metadata(&path)?.permissions()))
                    .and_then(|_| fs::rename(&tmp, &path));
                done.map_err(|e| {
                    let _ = fs::remove_file(&tmp);
                    format!("can't write it: {e}")
                })
            }
        }
    }
}

/// Notes' own bin, in the notes folder.
pub const BIN: &str = ".deleted";

impl Note {
    /// Deletes this note's file in Recently Deleted for good, if it still says what was read.
    pub fn erase(&self, dir: &Path) -> Result<(), String> {
        let _lock = lock(dir)?;
        let path = dir.join(BIN).join(format!("{}.md", self.id));
        match fs::read_to_string(&path) {
            Ok(now) if now == *self.raw => fs::remove_file(&path).map_err(|e| e.to_string()),
            _ => Err("it changed meanwhile".into()),
        }
    }
}

/// The lock Agentum's own writers take on the notes folder.
fn lock(dir: &Path) -> Result<File, String> {
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".floatnote.lock"))
        .map_err(|e| format!("can't write in the notes folder: {e}"))?;
    file.lock()
        .map_err(|e| format!("can't lock the notes folder: {e}"))?;
    Ok(file)
}

/// Agentum Notes' folder, found the way it finds it.
pub fn folder() -> PathBuf {
    let from_env = ["AGENTUM_NOTES_DIR", "MOTE_DIR", "FLOATNOTE_DIR"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    let configured = || {
        let file = dirs::config_dir()?.join("dev.agentum.floatnote/device.json");
        let device: Value = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
        Some(device["notes_dir"].as_str()?.to_string()).filter(|s| !s.is_empty())
    };
    match from_env.or_else(configured) {
        Some(dir) => crate::shared::expand(&dir),
        None => dirs::home_dir().unwrap_or_default().join("Documents/Notes"),
    }
}

/// A note still locked: its file, waiting for the notes password.
pub struct Sealed {
    id: String,
    raw: String,
    salt: Vec<u8>,
    iv: Vec<u8>,
    rounds: u32,
    pub hint: String,
    data: Vec<u8>,
}

/// Every note in `dir`: the readable ones, and the locked ones.
pub fn load(dir: &Path) -> Result<(Vec<Note>, Vec<Sealed>), String> {
    let files = fs::read_dir(dir)
        .map_err(|e| format!("Can't read your notes folder, {}: {e}", dir.display()))?;
    let (mut open, mut sealed) = (Vec::new(), Vec::new());
    for path in files.flatten().map(|e| e.path()) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let Some(id) = name.strip_suffix(".md").filter(|n| !n.starts_with('.')) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        if raw.lines().any(|l| l.trim_end() == FENCE) {
            // A damaged lock is left alone: Notes says so when you open it.
            sealed.extend(parse_lock(id, raw));
        } else if !raw.trim().is_empty() {
            open.push(Note::new(id.into(), raw.clone(), raw, false));
        }
    }
    Ok((open, sealed))
}

const FENCE: &str = "```agentum-lock";

fn parse_lock(id: &str, raw: String) -> Option<Sealed> {
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s).ok();
    let mut lines = raw.lines().skip_while(|l| l.trim_end() != FENCE).skip(1);
    let meta: Value = serde_json::from_str(lines.next()?).ok()?;
    let data: String = lines
        .take_while(|l| l.trim_end() != "```")
        .map(str::trim)
        .collect();
    if meta["v"] != 1 {
        return None;
    }
    let (salt, iv, data) = (
        b64(meta["salt"].as_str()?)?,
        b64(meta["iv"].as_str()?).filter(|iv| iv.len() == 12)?,
        b64(&data)?,
    );
    Some(Sealed {
        id: id.into(),
        salt,
        iv,
        rounds: meta["iter"].as_u64().unwrap_or(600_000).min(10_000_000) as u32,
        hint: meta["hint"].as_str().unwrap_or("").into(),
        data,
        raw,
    })
}

/// Opens the locked notes with the notes password. The ones another password locked come back
/// still sealed. The key takes a moment to make on purpose; notes locked together share it.
pub fn unseal(sealed: Vec<Sealed>, password: &str) -> (Vec<Note>, Vec<Sealed>) {
    let mut keys: HashMap<(Vec<u8>, u32), Zeroizing<[u8; 32]>> = HashMap::new();
    let (mut open, mut left) = (Vec::new(), Vec::new());
    for s in sealed {
        let key = keys.entry((s.salt.clone(), s.rounds)).or_insert_with(|| {
            let mut key = Zeroizing::new([0u8; 32]);
            pbkdf2::pbkdf2_hmac::<sha2::Sha256>(password.as_bytes(), &s.salt, s.rounds, &mut *key);
            key
        });
        let text = Aes256Gcm::new_from_slice(&key[..])
            .ok()
            .and_then(|gcm| {
                let nonce = Nonce::try_from(&s.iv[..]).ok()?;
                let sealed = Payload {
                    msg: &s.data,
                    aad: b"agentum-lock v1",
                };
                gcm.decrypt(&nonce, sealed).ok()
            })
            .and_then(|bytes| String::from_utf8(bytes).ok());
        match text {
            Some(text) => open.push(Note::new(s.id, s.raw, text, true)),
            None => left.push(s),
        }
    }
    (open, left)
}

// --- reading a note into rows -------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Heading,
    Plain,
    /// A table's row, as cells.
    Cells(Vec<String>),
    /// A table's `| --- |` line.
    Rule,
    /// A code block, as it is.
    Code,
}

#[derive(Clone, Debug)]
struct Line {
    kind: Kind,
    text: String,
    /// A gap above it that separates (an empty paragraph).
    apart: bool,
    src: Vec<usize>,
}

const SPACES: &[char] = &[' ', '\t', '\u{a0}'];

/// The note's lines without their Markdown. The editor puts a blank line between any two lines,
/// so there only two or more blank ones separate; in a file typed by hand, one does.
fn read_lines(md: &str) -> Vec<Line> {
    let raw: Vec<&str> = md.lines().collect();
    let mut out: Vec<(Line, usize)> = Vec::new();
    let (mut gap, mut tight) = (0, false);
    let mut before_plain = false; // the line right above is plain text without a hard break
    let mut n = 0;
    while n < raw.len() {
        let line = raw[n];
        let trimmed = line.trim_matches(SPACES);
        if trimmed.is_empty() {
            (gap, before_plain, n) = (gap + 1, false, n + 1);
            continue;
        }
        let mut src = vec![n];
        let mut kind = Kind::Plain;
        let text;
        let mut plain = false;
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let fence = &trimmed[..3];
            kind = Kind::Code;
            let mut inner = Vec::new();
            while n + 1 < raw.len() {
                n += 1;
                src.push(n);
                if raw[n].trim().starts_with(fence) {
                    break;
                }
                inner.push(raw[n]);
            }
            text = inner.join("\n");
        } else if trimmed.starts_with('|') && trimmed.len() > 1 {
            let cells = cells(trimmed);
            let rule = |c: &String| !c.is_empty() && c.chars().all(|c| "-: ".contains(c));
            kind = if cells.iter().all(rule) {
                Kind::Rule
            } else {
                Kind::Cells(cells.iter().map(|c| plain_text(c)).collect())
            };
            text = cells
                .iter()
                .map(|c| plain_text(c))
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
                .join(" | ");
        } else {
            let level = trimmed.chars().take_while(|c| *c == '#').count();
            if (1..=6).contains(&level) && trimmed[level..].starts_with(SPACES) {
                kind = Kind::Heading;
                text = plain_text(trimmed[level..].trim());
            } else {
                let body = item(trimmed);
                text = plain_text(body);
                plain = body.len() == trimmed.len();
                let bold = body.len() > 4 && body.starts_with("**") && body.ends_with("**");
                if bold && !body[2..body.len() - 2].contains("**") && field(&text, true).is_none() {
                    kind = Kind::Heading;
                }
            }
        }
        tight |= plain && gap == 0 && before_plain;
        before_plain = plain && !line.ends_with("  ") && !line.ends_with('\\');
        out.push((
            Line {
                kind,
                text,
                apart: false,
                src,
            },
            gap,
        ));
        gap = 0;
        n += 1;
    }
    out.into_iter()
        .map(|(l, gap)| Line {
            apart: gap >= if tight { 1 } else { 2 },
            ..l
        })
        .collect()
}

/// A line without its bullet, number, checkbox or quote mark.
fn item(line: &str) -> &str {
    let mut s = line;
    while let Some(rest) = s.strip_prefix('>') {
        s = rest.trim_start_matches(SPACES);
    }
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    let body = if ["- ", "* ", "+ "].iter().any(|m| s.starts_with(m)) {
        &s[2..]
    } else if (1..=3).contains(&digits)
        && (s[digits..].starts_with(". ") || s[digits..].starts_with(") "))
    {
        &s[digits + 2..]
    } else {
        s
    };
    let body = body.trim_start_matches(SPACES);
    ["[ ] ", "[x] ", "[X] "]
        .iter()
        .find_map(|m| body.strip_prefix(m))
        .unwrap_or(body)
}

fn cells(row: &str) -> Vec<String> {
    let inner = row.strip_prefix('|').unwrap_or(row);
    let mut out = vec![String::new()];
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        let cell = out.last_mut().unwrap();
        match c {
            '\\' => {
                cell.push('\\');
                cell.extend(chars.next());
            }
            '|' => out.push(String::new()),
            c => cell.push(c),
        }
    }
    if out.last().is_some_and(|c| c.trim().is_empty()) {
        out.pop();
    }
    out.iter().map(|c| c.trim().to_string()).collect()
}

/// Markdown as the text it shows. The editor escapes what you typed (`a*b_c<d>` is saved as
/// `a\*b\_c&lt;d&gt;`), so a password copied as it is in the file would be wrong. Marks that
/// aren't around a whole word (`a*b*c`, in a file typed by hand) are part of the text.
fn plain_text(md: &str) -> String {
    let s: Vec<char> = md.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let find = |from: usize, mark: &[char]| -> Option<usize> {
        let mut j = from;
        while j + mark.len() <= s.len() {
            if s[j] == '\\' {
                j += 2;
                continue;
            }
            if s[j..].starts_with(mark) {
                return Some(j);
            }
            j += 1;
        }
        None
    };
    let text = |a: usize, b: usize| s[a..b].iter().collect::<String>();
    'next: while i < s.len() {
        let c = s[i];
        match c {
            '\\' if s.get(i + 1).is_some_and(char::is_ascii_punctuation) => {
                out.push(s[i + 1]);
                i += 2;
                continue;
            }
            // A hard break.
            '\\' if i + 1 == s.len() => break,
            '&' => {
                const NAMED: [(&str, char); 7] = [
                    ("&amp;", '&'),
                    ("&lt;", '<'),
                    ("&gt;", '>'),
                    ("&quot;", '"'),
                    ("&#39;", '\''),
                    ("&apos;", '\''),
                    ("&nbsp;", ' '),
                ];
                for (name, is) in NAMED {
                    if s[i..].iter().take(name.len()).collect::<String>() == name {
                        out.push(is);
                        i += name.len();
                        continue 'next;
                    }
                }
            }
            '`' => {
                if let Some(end) = find(i + 1, &['`']).filter(|e| *e > i + 1) {
                    out.push_str(&text(i + 1, end));
                    i = end + 1;
                    continue;
                }
            }
            '<' => {
                if let Some(end) = find(i + 1, &['>']) {
                    let inner = text(i + 1, end);
                    if !inner.contains(' ') && (inner.contains("://") || inner.contains('@')) {
                        out.push_str(inner.strip_prefix("mailto:").unwrap_or(&inner));
                        i = end + 1;
                        continue;
                    }
                }
            }
            '[' => {
                if let Some(mid) = find(i + 1, &[']', '('])
                    && let Some(end) = find(mid + 2, &[')'])
                {
                    let (name, to) = (plain_text(&text(i + 1, mid)), text(mid + 2, end));
                    let to = to.split(" \"").next().unwrap_or("").to_string();
                    let bare = |s: &str| {
                        let s = s.split_once("://").map_or(s, |(_, r)| r);
                        s.trim_start_matches("mailto:")
                            .trim_end_matches('/')
                            .to_string()
                    };
                    out.push_str(&name);
                    if bare(&name) != bare(&to) {
                        if !name.is_empty() {
                            out.push(' ');
                        }
                        out.push_str(&to);
                    }
                    i = end + 1;
                    continue;
                }
            }
            _ => {}
        }
        for mark in ["**", "__", "~~", "==", "*", "_"] {
            let m: Vec<char> = mark.chars().collect();
            let opens = s[i..].starts_with(&m)
                && out
                    .chars()
                    .next_back()
                    .is_none_or(|c| c.is_whitespace() || "([{:\"'".contains(c))
                && s.get(i + m.len()).is_some_and(|c| !c.is_whitespace());
            if !opens {
                continue;
            }
            if let Some(end) = find(i + m.len(), &m).filter(|e| {
                *e > i + m.len()
                    && !s[e - 1].is_whitespace()
                    && s.get(e + m.len())
                        .is_none_or(|c| c.is_whitespace() || ")]}:,.;\"'".contains(*c))
            }) {
                out.push_str(&plain_text(&text(i + m.len(), end)));
                i = end + m.len();
                continue 'next;
            }
        }
        out.push(c);
        i += 1;
    }
    out.trim_matches(SPACES).to_string()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    User,
    Pass,
    Url,
    Title,
}

/// `Contraseña` → `contrasena`.
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' => 'a',
            'é' | 'è' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect::<String>()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_string()
}

/// What a label means, in Spanish and English.
fn label(s: &str) -> Option<What> {
    Some(match fold(s).as_str() {
        "user" | "username" | "user name" | "usuario" | "usr" | "nombre de usuario" | "login"
        | "email" | "e-mail" | "mail" | "correo" | "correo electronico" | "cuenta" | "account"
        | "id" | "nick" | "handle" | "apple id" => What::User,
        "pass" | "password" | "passwd" | "passw" | "psw" | "pwd" | "pw" | "contrasena"
        | "contrasenia" | "contra" | "clave" | "pin" | "passcode" | "passphrase" | "codigo"
        | "code" | "secret" | "key" | "api key" | "apikey" | "secret key" | "token" => What::Pass,
        "url" | "web" | "website" | "site" | "sitio" | "sitio web" | "pagina" | "pagina web"
        | "link" | "host" | "server" | "servidor" => What::Url,
        "title" | "titulo" | "servicio" | "service" | "app" => What::Title,
        _ => return None,
    })
}

struct Field {
    what: What,
    label: String,
    /// The label's other words: "wifi" in "clave wifi: …".
    hint: String,
    value: String,
}

fn email(s: &str) -> bool {
    let Some((name, host)) = s.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && !s.contains(|c: char| c.is_whitespace() || ":/,;|".contains(c))
        && host
            .rsplit_once('.')
            .is_some_and(|(a, b)| !a.is_empty() && b.len() >= 2 && !b.contains('@'))
}

fn website(s: &str) -> bool {
    if s.contains(char::is_whitespace) || s.contains('@') && !s.contains("://") {
        return false;
    }
    if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("www.") {
        return true;
    }
    let host = s.split(['/', ':']).next().unwrap_or("");
    const ENDS: &[&str] = &[
        "com", "ar", "net", "org", "io", "dev", "app", "es", "co", "uk", "eu", "me", "ai", "gov",
        "tv", "us", "br", "cl", "mx", "uy", "info", "lan", "local", "cloud", "gg", "xyz",
    ];
    host.rsplit_once('.').is_some_and(|(a, end)| {
        !a.is_empty()
            && ENDS.contains(&end)
            && host
                .chars()
                .all(|c| c.is_alphanumeric() || ".-".contains(c))
    })
}

/// One word that mixes kinds of characters, or (`private`, in a note you locked) just digits.
fn secretish(s: &str, private: bool) -> bool {
    let has = |f: fn(char) -> bool| s.chars().any(f);
    let digit = has(|c| c.is_ascii_digit());
    let letter = has(char::is_alphabetic);
    let symbol = has(|c| !c.is_alphanumeric());
    let cases = has(char::is_lowercase) && has(char::is_uppercase);
    !s.contains(char::is_whitespace)
        && !email(s)
        && !website(s)
        && s.chars().count() >= if private { 4 } else { 6 }
        && (letter && digit && (private || symbol || cases)
            || letter && symbol && private
            || digit && !letter && !symbol && private)
}

/// Splits `label: value` (or `=`, a dash, a tab), and `pass abc123` when `loose`.
fn field(line: &str, loose: bool) -> Option<Field> {
    let mut cut: Option<(usize, usize)> = None;
    for sep in [":", "=", " - ", " – ", " — ", " -> ", " → ", "\t"] {
        if let Some(at) = line.find(sep).filter(|at| cut.is_none_or(|c| *at < c.0)) {
            cut = Some((at, sep.len()));
        }
    }
    let made = |name: &str, value: &str| -> Option<Field> {
        let words: Vec<&str> = name.split_whitespace().collect();
        if words.is_empty() || words.len() > 6 {
            return None;
        }
        // The whole label, else its first or last words ("clave wifi", "Netflix pass").
        let n = words.len();
        for take in (1..=n.min(3)).rev() {
            for (from, to) in [(0, take), (n - take, n)] {
                let part = words[from..to].join(" ");
                if let Some(what) = label(&part) {
                    if take < n && !matches!(what, What::User | What::Pass) {
                        continue;
                    }
                    let mut hint: Vec<&str> = [&words[..from], &words[to..]].concat();
                    const SMALL: &[&str] = &[
                        "de", "del", "la", "el", "las", "los", "para", "of", "the", "for", "my",
                        "mi",
                    ];
                    while hint
                        .first()
                        .is_some_and(|w| SMALL.contains(&fold(w).as_str()))
                    {
                        hint.remove(0);
                    }
                    return Some(Field {
                        what,
                        label: name.trim().to_string(),
                        hint: hint
                            .join(" ")
                            .trim_matches(|c: char| " -–—:,".contains(c))
                            .into(),
                        value: value.trim_matches(SPACES).to_string(),
                    });
                }
            }
        }
        None
    };
    if let Some((at, len)) = cut
        && let Some(f) = made(&line[..at], &line[at + len..])
    {
        return Some(f);
    }
    if loose && cut.is_none() {
        let mut words = line.split_whitespace();
        let (name, value) = (words.next()?, words.next()?);
        let odd = value.contains(|c: char| c.is_ascii_digit() || !c.is_alphanumeric());
        if words.next().is_none() && odd && label(name) == Some(What::Pass) {
            return made(name, value);
        }
        if words.next().is_none() && email(value) && label(name) == Some(What::User) {
            return made(name, value);
        }
    }
    None
}

/// `user: a, pass: b` in one line: a field each.
fn fields(line: &str) -> Vec<Field> {
    let mut out = Vec::new();
    let mut rest = line.to_string();
    while let Some(mut f) = field(&rest, true) {
        // Another label further on, right before a : or =, starts the next field.
        let value = f.value.clone();
        let mut next = None;
        for (at, sep) in value.match_indices([':', '=']) {
            let start = value[..at]
                .rfind(|c: char| c.is_whitespace() || ",;".contains(c))
                .map_or(0, |i| {
                    i + value[i..].chars().next().map_or(1, char::len_utf8)
                });
            let spaced = start > 0;
            if spaced && label(&value[start..at]).is_some() && !value[at + sep.len()..].is_empty() {
                next = Some(start);
                break;
            }
        }
        let Some(start) = next else {
            out.push(f);
            return out;
        };
        // Without what separated them: ` / `, ` - `, `, `.
        let mut own = value[..start].trim_end();
        for sep in [" /", " |", " -", " –", ",", ";"] {
            own = own.strip_suffix(sep).unwrap_or(own).trim_end();
        }
        f.value = own.to_string();
        rest = value[start..].to_string();
        out.push(f);
    }
    out
}

/// `Netflix - me@x.com - abc123`, `me@x.com:abc123`, `Netflix: abc123`: a title, a user, a
/// password and what follows, by where the email or the password-looking word is.
fn unlabelled(line: &str, private: bool) -> Option<[String; 4]> {
    let mut parts: Vec<String> = vec![line.to_string()];
    for sep in [" / ", " | ", " - ", " – ", " — ", "\t", "; ", ", ", ": "] {
        parts = parts
            .iter()
            .flat_map(|p| p.split(sep))
            .map(|p| p.trim_matches(SPACES).to_string())
            .filter(|p| !p.is_empty())
            .collect();
    }
    // `me@x.com:abc123`, `me@x.com abc123`.
    parts = parts
        .iter()
        .flat_map(|p| {
            let cut = p.find([':', ' ', '/']).filter(|at| email(&p[..*at]));
            match cut {
                Some(at) if !p[at + 1..].trim().is_empty() => {
                    vec![p[..at].to_string(), p[at + 1..].trim().to_string()]
                }
                _ => vec![p.clone()],
            }
        })
        .collect();
    let join = |p: &[String]| p.join(" ");
    if let Some(at) = parts.iter().position(|p| email(p)) {
        let is_pass = |p: &&String| {
            !p.contains(' ') && !website(p) && !email(p) && (private || secretish(p, false))
        };
        let pass = parts.get(at + 1).filter(is_pass);
        if parts.len() == 1 || pass.is_none() && !private {
            return None;
        }
        let after = at + 1 + usize::from(pass.is_some());
        return Some([
            join(&parts[..at]),
            parts[at].clone(),
            pass.cloned().unwrap_or_default(),
            parts[after..].join("\n"),
        ]);
    }
    let last = parts.last().filter(|p| private && secretish(p, true))?;
    match parts.len() {
        2 => Some([parts[0].clone(), String::new(), last.clone(), String::new()]),
        3 => Some([
            parts[0].clone(),
            parts[1].clone(),
            last.clone(),
            String::new(),
        ]),
        _ => None,
    }
}

/// Words that say a line without an account in it is private too.
fn sounds_private(s: &str) -> bool {
    const WORDS: &[&str] = &[
        "clave",
        "claves",
        "pass",
        "password",
        "passwords",
        "contrasena",
        "contrasenas",
        "pin",
        "cvv",
        "cvc",
        "dni",
        "cuit",
        "cuil",
        "cbu",
        "cvu",
        "iban",
        "pasaporte",
        "passport",
        "ssn",
        "tarjeta",
        "seed",
        "mnemonic",
        "recovery",
        "token",
        "secret",
        "secreto",
        "candado",
        "codigo",
        "codigos",
        "apikey",
        "caja fuerte",
        "private key",
        "api key",
    ];
    let folded = fold(s);
    let words: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let all = format!(" {} ", words.join(" "));
    WORDS.iter().any(|w| all.contains(&format!(" {w} ")))
}

/// The account being read.
#[derive(Default)]
struct Open {
    /// The name the accounts under it share, and this one's own.
    base: String,
    row: Row,
    /// The label its password had, to tell "clave … pin …" (two passwords of one account) from
    /// the next account.
    pass_label: String,
    /// A `Password:` line waiting for its value on the next line.
    waiting: Option<What>,
}

struct Reader {
    private: bool,
    title: String,
    heading: String,
    rows: Vec<Row>,
    open: Open,
    /// Lines with no account, gathering into one row.
    text: Row,
}

impl Reader {
    /// Ends the account being read. One without a password isn't an account: back to text.
    fn close(&mut self) {
        let open = std::mem::take(&mut self.open);
        let mut row = open.row;
        if row.lines.is_empty() {
            return;
        }
        let named = !row.title.is_empty() || !row.url.is_empty();
        if !row.password.is_empty() || (self.private && !row.user.is_empty() && named) {
            self.close_text();
            if row.title.is_empty() {
                let site = crate::vault::host(&row.url).unwrap_or("");
                row.title = [self.heading.as_str(), site, self.title.as_str()]
                    .into_iter()
                    .find(|t| !t.is_empty())
                    .unwrap_or("")
                    .to_string();
            }
            self.rows.push(row);
        } else {
            self.text.lines.append(&mut row.lines);
        }
    }

    fn close_text(&mut self) {
        let mut row = std::mem::take(&mut self.text);
        if !row.lines.is_empty() {
            row.title = self.title.clone();
            self.rows.push(row);
        }
    }

    /// Starts the next account, called `title`.
    fn start(&mut self, title: &str) {
        self.close();
        self.open.base = title.to_string();
        self.open.row.title = title.to_string();
    }

    /// The account being read has (part of) this line.
    fn own(&mut self, src: &[usize]) {
        let lines = &mut self.open.row.lines;
        src.iter().for_each(|l| {
            if !lines.contains(l) {
                lines.push(*l);
            }
        });
    }

    fn add_other(&mut self, s: &str) {
        if !s.is_empty() {
            let other = &mut self.open.row.other;
            if !other.is_empty() {
                other.push('\n');
            }
            other.push_str(s);
        }
    }

    /// What the accounts being read are called: the name above them, else the section's.
    fn base(&self) -> String {
        let own = Some(&self.open.base).filter(|b| !b.is_empty());
        own.unwrap_or(&self.heading).clone()
    }

    fn put(&mut self, f: Field, more_follow: bool) {
        let base = self.base();
        let hinted = |base: &str, hint: &str| match (base.is_empty(), hint.is_empty()) {
            (true, _) => hint.to_string(),
            (_, true) => base.to_string(),
            _ if fold(base).contains(&fold(hint)) => base.to_string(),
            _ => format!("{base} {hint}"),
        };
        // "clave wifi" under "Casa" is "Casa wifi".
        let title = &mut self.open.row.title;
        if title.is_empty() && !f.hint.is_empty() {
            *title = base.clone();
        }
        if f.value.is_empty() {
            self.open.waiting = Some(f.what);
            if !f.hint.is_empty() {
                self.open.row.title = hinted(&self.open.row.title, &f.hint);
            }
            return;
        }
        let row = &mut self.open.row;
        match f.what {
            What::Pass if row.password.is_empty() => {
                *row.password = f.value;
                row.title = hinted(&row.title, &f.hint);
                self.open.pass_label = fold(&f.label);
            }
            What::Pass => {
                // Another password: the same account's PIN, or the next account.
                let same = self.open.pass_label == fold(&f.label);
                self.start(&base);
                let hint = if same || !f.hint.is_empty() {
                    f.hint
                } else {
                    f.label.clone()
                };
                self.open.row.title = hinted(&base, &hint);
                *self.open.row.password = f.value;
                self.open.pass_label = fold(&f.label);
            }
            What::User if row.user.is_empty() && (row.password.is_empty() || !more_follow) => {
                row.user = f.value;
                row.title = hinted(&row.title, &f.hint);
            }
            What::User if !row.password.is_empty() && more_follow => {
                self.start(&base);
                self.open.row.title = hinted(&base, &f.hint);
                self.open.row.user = f.value;
            }
            What::Url if row.url.is_empty() && website(&f.value) => row.url = f.value,
            What::Title if row.title.is_empty() => row.title = f.value,
            _ => self.add_other(&format!("{}: {}", f.label, f.value)),
        }
    }
}

/// A note's title and its rows.
fn parse(md: &str, locked: bool) -> (String, Vec<Row>) {
    let lines = read_lines(md);
    let mut start = 0;
    let mut title = String::new();
    if let Some(first) = lines.first() {
        // The first line is the note's title, unless it says a password itself.
        let said = !matches!(first.kind, Kind::Heading | Kind::Plain)
            || fields(&first.text)
                .iter()
                .any(|f| !f.value.is_empty() && first.text.contains([':', '=']))
            || unlabelled(&first.text, false).is_some();
        title = first
            .text
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(120)
            .collect();
        if said {
            title = title
                .split([':', '=', '|', '\t'])
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
        } else if lines.len() > 1 {
            start = 1;
        }
    }
    let private = locked || sounds_private(&title);
    let mut r = Reader {
        private,
        title: title.clone(),
        heading: String::new(),
        rows: Vec::new(),
        open: Open::default(),
        text: Row::default(),
    };
    // (its line, the first row under it)
    let mut sections: Vec<(usize, usize)> = Vec::new();
    let mut table: Option<(Vec<Option<What>>, Vec<String>)> = None;

    let begins = |l: Option<&Line>| -> bool {
        l.is_some_and(|l| {
            l.kind == Kind::Plain
                && (email(&l.text)
                    || website(&l.text)
                    || fields(&l.text)
                        .first()
                        .is_some_and(|f| f.what != What::Title && f.hint.is_empty()))
        })
    };
    let has_pass = |l: &Line| fields(&l.text).iter().any(|f| f.what == What::Pass);

    for n in start..lines.len() {
        let line = &lines[n];
        let next = lines.get(n + 1).filter(|l| !l.apart);
        if !matches!(line.kind, Kind::Cells(_) | Kind::Rule) {
            table = None;
        }
        // A gap ends an account, but not a name still waiting for its lines.
        if line.apart {
            let r = &mut r;
            if r.open.row.is_account() {
                r.close();
            }
            r.open.waiting = None;
            if !r.private {
                r.close_text();
            }
        }
        match &line.kind {
            Kind::Heading => {
                r.close();
                r.close_text();
                r.heading = line.text.clone();
                sections.push((line.src[0], r.rows.len()));
                continue;
            }
            Kind::Code => {
                r.close();
                r.text.lines.extend(&line.src);
                continue;
            }
            Kind::Rule => {
                // The header's rule goes where the header goes.
                match sections.last().filter(|_| table.is_some()) {
                    Some(s) => sections.push((line.src[0], s.1)),
                    None => r.text.lines.extend(&line.src),
                }
                continue;
            }
            Kind::Cells(cells) => {
                if table.is_none() {
                    let heads: Vec<_> = cells.iter().map(|c| label(c)).collect();
                    let ruled = lines.get(n + 1).is_some_and(|l| l.kind == Kind::Rule);
                    if ruled && heads.contains(&Some(What::Pass)) {
                        r.close();
                        r.close_text();
                        sections.push((line.src[0], r.rows.len()));
                        table = Some((heads, cells.clone()));
                        continue;
                    }
                }
                let Some((heads, names)) = &table else {
                    r.close();
                    r.text.lines.extend(&line.src);
                    continue;
                };
                let title_at = heads.iter().position(|h| *h == Some(What::Title));
                let title_at = title_at.or((heads.first() == Some(&None)).then_some(0));
                r.start("");
                r.own(&line.src);
                for (i, cell) in cells.iter().enumerate().filter(|(_, c)| !c.is_empty()) {
                    let row = &mut r.open.row;
                    match heads.get(i).copied().flatten() {
                        _ if title_at == Some(i) => row.title = cell.clone(),
                        Some(What::User) if row.user.is_empty() => row.user = cell.clone(),
                        Some(What::Pass) if row.password.is_empty() => *row.password = cell.clone(),
                        Some(What::Url) if row.url.is_empty() && website(cell) => {
                            row.url = cell.clone()
                        }
                        // "Site: Netflix" is its name.
                        Some(What::Url) if row.title.is_empty() => row.title = cell.clone(),
                        _ => {
                            let name = names.get(i).cloned().unwrap_or_default();
                            r.add_other(&format!("{name}: {cell}"));
                        }
                    }
                }
                r.close();
                continue;
            }
            Kind::Plain => {}
        }

        let text = line.text.as_str();
        // The value of the `Password:` line above.
        if let Some(what) = r.open.waiting.take() {
            let f = Field {
                what,
                label: String::new(),
                hint: String::new(),
                value: text.to_string(),
            };
            if fields(text).is_empty() {
                r.own(&line.src);
                r.put(f, false);
                continue;
            }
        }
        let found = fields(text);
        if !found.is_empty() {
            let last = found.len() - 1;
            // Does a password follow, before the next gap?
            let follows = lines[n + 1..]
                .iter()
                .take_while(|l| !l.apart && l.kind == Kind::Plain)
                .any(has_pass);
            for (i, f) in found.into_iter().enumerate() {
                r.put(f, i < last || follows);
                r.own(&line.src);
            }
            continue;
        }
        if let Some([name, user, pass, other]) = unlabelled(text, private) {
            let base = r.open.row.title.clone();
            let titled = !r.open.row.is_account() && !base.is_empty() && name.is_empty();
            if titled {
                // The name was the line above.
                r.own(&line.src);
            } else {
                r.start(&name);
                r.own(&line.src);
            }
            r.open.row.user = user;
            *r.open.row.password = pass;
            r.add_other(&other);
            continue;
        }
        let row = &mut r.open.row;
        if email(text) {
            if row.user.is_empty() && row.password.is_empty() {
                row.user = text.to_string();
            } else if !row.password.is_empty() {
                r.start("");
                r.open.row.user = text.to_string();
            } else {
                r.add_other(text);
            }
            r.own(&line.src);
            continue;
        }
        if website(text) {
            if !row.url.is_empty() && !row.password.is_empty() {
                r.start("");
            }
            if r.open.row.url.is_empty() {
                r.open.row.url = text.to_string();
            } else {
                r.add_other(text);
            }
            r.own(&line.src);
            continue;
        }
        let one_word = !text.contains(char::is_whitespace);
        // A lone word under a user name, or a password-looking one under a name.
        let after_user = !row.user.is_empty() && one_word && text.chars().count() >= 4;
        let named = !row.title.is_empty() || !r.heading.is_empty() && row.lines.is_empty();
        let after_name = private && named && secretish(text, true);
        if row.password.is_empty()
            && (after_user && (private || secretish(text, false)) || after_name)
        {
            *row.password = text.to_string();
            row.lines.extend(&line.src);
            continue;
        }
        // "Netflix", "mateo", "abc123": a word between a name and a password is the user.
        if private
            && one_word
            && !row.title.is_empty()
            && !row.is_account()
            && next.is_some_and(|l| l.kind == Kind::Plain && secretish(&l.text, true))
        {
            row.user = text.to_string();
            row.lines.extend(&line.src);
            continue;
        }
        let short = text.chars().count() <= 60;
        let names = short
            && (begins(lines.get(n + 1))
                || private
                    && next.is_some_and(|l| {
                        l.kind == Kind::Plain
                            && (secretish(&l.text, true)
                                || !l.text.contains(char::is_whitespace)
                                    && lines.get(n + 2).is_some_and(|m| {
                                        !m.apart
                                            && m.kind == Kind::Plain
                                            && secretish(&m.text, true)
                                    }))
                    }));
        if names {
            r.start(text);
            r.own(&line.src);
        } else if row.is_account() && !line.apart {
            r.add_other(text);
            r.own(&line.src);
        } else {
            r.close();
            r.text.lines.extend(&line.src);
        }
    }
    r.close();
    r.close_text();

    let mut rows = r.rows;
    // A heading is in the rows under it, up to the next one like it. With none, it's a row.
    for (i, (line, from)) in sections.iter().enumerate() {
        let mut later = sections[i + 1..].iter().map(|s| s.1);
        let to = later.find(|to| to > from).unwrap_or(rows.len());
        if *from == to {
            rows.push(Row {
                title: title.clone(),
                ..Row::default()
            });
        }
        let to = to.max(from + 1);
        rows[*from..to].iter_mut().for_each(|r| r.lines.push(*line));
    }
    let plain: HashMap<usize, &Line> = lines.iter().map(|l| (l.src[0], l)).collect();
    for row in &mut rows {
        row.lines.sort_unstable();
        if !row.is_account() {
            *row.other = row
                .lines
                .iter()
                .filter_map(|l| plain.get(l))
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
        }
        row.on = locked || row.is_account() || sounds_private(&title) || sounds_private(&row.other);
    }
    (title, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(md: &str, locked: bool) -> Note {
        let n = Note::new("n".into(), md.into(), md.into(), locked);
        // The rule: every line but the title is in a row.
        let mut first = true;
        for (i, line) in md.lines().enumerate().filter(|l| !l.1.trim().is_empty()) {
            let held = n.rows.iter().any(|r| r.lines.contains(&i));
            assert!(
                held || first,
                "line {i} is in no row: {line}\n{:#?}",
                n.rows
            );
            first = false;
        }
        n
    }

    /// title | user | password | site | other
    fn table(n: &Note) -> Vec<String> {
        n.rows
            .iter()
            .map(|r| {
                [&r.title, &r.user, &*r.password, &r.url, &*r.other]
                    .map(|s| s.replace('\n', "⏎"))
                    .join(" | ")
            })
            .collect()
    }

    /// As the editor saves it: a blank line between any two lines, more for an empty one.
    fn editor(s: &str) -> String {
        s.replace('\n', "\n\n")
    }

    #[test]
    fn reads_what_the_editor_escaped() {
        // The editor's own output for `pass: a*b*c_d_e<f>&g\h`i`#1~~z~~[q](r)`.
        let line = r"pass: a\*b\*c\_d\_e&lt;f&gt;&amp;g\\h\`i\`#1\~\~z\~\~\[q\](r)";
        assert_eq!(plain_text(line), r"pass: a*b*c_d_e<f>&g\h`i`#1~~z~~[q](r)");
        assert_eq!(plain_text("[me@x.com](mailto:me@x.com)"), "me@x.com");
        assert_eq!(
            plain_text("[site](https://site.com)"),
            "site https://site.com"
        );
        assert_eq!(plain_text("**user:** jo\\_an"), "user: jo_an");
        // Typed by hand in a file: marks inside a word are the word's.
        assert_eq!(plain_text("pass: a*b*c_d_e"), "pass: a*b*c_d_e");
        assert_eq!(plain_text(r"C:\dir a & b"), r"C:\dir a & b");
    }

    #[test]
    fn labelled_accounts_one_after_another() {
        let n = note(
            &editor(
                "Cuentas\nNetflix\nusuario: ana@x.com\ncontraseña: Luna\\_22\nSpotify\nuser: ana\npass: abc\nvence en marzo",
            ),
            true,
        );
        assert_eq!(n.title, "Cuentas");
        assert_eq!(
            table(&n),
            [
                "Netflix | ana@x.com | Luna_22 |  | ",
                "Spotify | ana | abc |  | vence en marzo",
            ]
        );
        assert_eq!(n.rest(), None, "only the title would be left");
    }

    #[test]
    fn headings_name_accounts_and_two_passwords_make_two_rows() {
        let n = note(
            "# Banco\n\n## Galicia\n\n- usuario: 30111222\n- clave: Sol99\n- PIN: 4321\n\n## Nación\n\n- web: bna.com.ar\n- clave homebanking: Mar_1\n",
            true,
        );
        assert_eq!(
            table(&n),
            [
                "Galicia | 30111222 | Sol99 |  | ",
                "Galicia PIN |  | 4321 |  | ",
                "Nación homebanking |  | Mar_1 | bna.com.ar | ",
            ]
        );
    }

    #[test]
    fn a_line_with_everything() {
        for (line, row) in [
            (
                "Netflix - ana@x.com - Luna22",
                "Netflix | ana@x.com | Luna22 |  | ",
            ),
            (
                "Netflix: ana@x.com / Luna22",
                "Netflix | ana@x.com | Luna22 |  | ",
            ),
            ("ana@x.com:Luna22", "Claves | ana@x.com | Luna22 |  | "),
            ("user: ana pass: Lu,na", "Claves | ana | Lu,na |  | "),
            (
                "usuario: ana, contraseña: Luna",
                "Claves | ana | Luna |  | ",
            ),
            ("Wifi pass: casa 2020", "Wifi |  | casa 2020 |  | "),
            ("clave de la valija: 123", "valija |  | 123 |  | "),
            ("Netflix: Luna\\_22", "Netflix |  | Luna_22 |  | "),
            ("Steam / ana / Luna22", "Steam | ana | Luna22 |  | "),
        ] {
            assert_eq!(
                table(&note(&format!("Claves\n\n{line}"), true)),
                [row],
                "{line}"
            );
        }
    }

    #[test]
    fn unlabelled_lines_under_a_name() {
        let n = note(
            &editor(
                "Claves\nNetflix\nana@x.com\nLuna22\n\n\nSteam\nana\nSol!99\n\n\nGithub\nhttps://github.com\nana@x.com\nGh-1234",
            ),
            true,
        );
        assert_eq!(
            table(&n),
            [
                "Netflix | ana@x.com | Luna22 |  | ",
                "Steam | ana | Sol!99 |  | ",
                "Github | ana@x.com | Gh-1234 | https://github.com | ",
            ]
        );
    }

    #[test]
    fn a_label_with_its_value_below() {
        let n = note(
            &editor("Router\nUsuario:\nadmin\nContraseña:\nhola 123"),
            true,
        );
        assert_eq!(table(&n), ["Router | admin | hola 123 |  | "]);
    }

    #[test]
    fn tables() {
        let n = note(
            "Claves\n\n| Sitio | Usuario | Clave | Nota |\n| --- | --- | --- | --- |\n| Netflix | ana | a\\|b\\*c | casa |\n| x.com | ana2 | zz |  |\n",
            true,
        );
        assert_eq!(
            table(&n),
            [
                "Netflix | ana | a|b*c |  | Nota: casa",
                "x.com | ana2 | zz | x.com | "
            ]
        );
        assert_eq!(n.rest(), None);
        let mut n = n;
        n.rows[0].on = false;
        let rest = n.rest().unwrap();
        assert!(rest.contains("| Sitio |") && rest.contains("Netflix") && !rest.contains("ana2"));
    }

    #[test]
    fn an_ordinary_note_is_left_alone() {
        for md in [
            "Compras\n\n- [ ] leche\n- [x] pan: 2\n- queso - 200g",
            "Viaje\n\nVuelo: AR1234 a las 10:30\n\nhttps://aerolineas.com.ar/checkin\n\nReunión con ana@x.com mañana\n\nana@x.com, confirmar",
            "Ideas\n\nAlquiler: 450000\n\nHablar con Juan - lunes",
        ] {
            let n = note(md, false);
            assert_eq!(n.ticked(), 0, "{:#?}", table(&n));
        }
    }

    #[test]
    fn an_ordinary_note_gives_up_only_its_account() {
        let n = note(
            &editor("Casa\nllamar al plomero\n\n\nWifi\nclave: Luna22\n\n\ncomprar pintura"),
            false,
        );
        assert_eq!(n.ticked(), 1);
        assert_eq!(table(&n)[1], "Wifi |  | Luna22 |  | ");
        assert_eq!(
            n.rest().unwrap(),
            "Casa\n\nllamar al plomero\n\ncomprar pintura\n"
        );
    }

    #[test]
    fn a_locked_note_goes_whole_unless_you_untick() {
        let mut n = note(
            &editor("Agus\nDNI 30.111.222\ngrupo 0+\n\n\nalergia: polen"),
            true,
        );
        assert!(n.rows.iter().all(|r| r.on && !r.is_account()));
        assert_eq!(n.rest(), None);
        n.rows.iter_mut().for_each(|r| r.on = false);
        assert_eq!(n.rest().unwrap().matches("polen").count(), 1);
    }

    #[test]
    fn a_line_in_two_rows_goes_with_the_last() {
        let mut n = note("Claves\n\nBBVA user: ana clave: uno pin: 2222", true);
        assert_eq!(n.rows.len(), 2);
        n.rows[0].on = false;
        assert!(n.rest().unwrap().contains("pin: 2222"));
        n.rows[0].on = true;
        assert_eq!(n.rest(), None);
    }

    #[test]
    fn one_line_notes_and_odd_ones() {
        assert_eq!(
            table(&note("netflix pass: Luna22", true)),
            ["netflix |  | Luna22 |  | "]
        );
        assert_eq!(table(&note("4321", true)), ["4321 |  |  |  | 4321"]);
        for odd in [
            "", "\n\n", "```\nx\n", "|", "||", "# ", "**", "[](", "a\\", "&", ":", "pass:",
            "=\n\n=", "- ", "|a|\n|-|",
        ] {
            note(odd, true);
            note(odd, false);
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("agentum-notes-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Made by Agentum's `lock.js` (`seal`), password "luna ñandú", 1000 rounds.
    const LOCKED: &str = include_str!("../tests/locked-note.md");

    #[test]
    fn opens_a_note_locked_in_agentum_notes() {
        let d = dir("lock");
        fs::write(d.join("a.md"), LOCKED).unwrap();
        fs::write(d.join("b.md"), "Compras\n\npan").unwrap();
        fs::write(d.join(".c.md.tmp"), "x").unwrap();
        let (open, sealed) = load(&d).unwrap();
        assert_eq!((open.len(), sealed.len()), (1, 1));
        assert_eq!(sealed[0].hint, "la de siempre");
        let (none, sealed) = unseal(sealed, "nope");
        assert_eq!((none.len(), sealed.len()), (0, 1));
        let (open, sealed) = unseal(sealed, "luna ñandú");
        assert_eq!((open.len(), sealed.len()), (1, 0));
        assert_eq!(table(&open[0]), ["Netflix | ana@x.com | a*b_c<d>&e |  | "]);

        // Part of it stays: as plain text. Then nothing does, and the file goes, trash included.
        let mut n = open.into_iter().next().unwrap();
        n.settle(&d).unwrap();
        assert!(!d.join("a.md").exists() && !d.join(".deleted").exists());
        fs::write(d.join("a.md"), LOCKED).unwrap();
        n.rows[0].on = false;
        n.settle(&d).unwrap();
        assert!(
            fs::read_to_string(d.join("a.md"))
                .unwrap()
                .contains("ana@x.com")
        );
        // It isn't what was read any more: hands off.
        assert!(n.settle(&d).unwrap_err().contains("changed meanwhile"));
        fs::remove_dir_all(&d).unwrap();
    }
}
