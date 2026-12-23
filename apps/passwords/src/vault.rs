//! The .kdbx file: open it, search it, and save one entry at a time without ever leaving a half
//! written file behind. Passwords stay inside keepass's protected values; the list the window
//! draws (`Item`) only has what's safe to show.
use keepass::db::{EntryId, GroupId, fields};
use keepass::{Database, DatabaseKey};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use zeroize::Zeroizing;

/// What unlocks the file: the master password and, if the vault uses one, a key file.
#[derive(Clone)]
pub struct Key {
    pub password: Zeroizing<String>,
    pub keyfile: Option<PathBuf>,
}

impl Key {
    fn database_key(&self) -> Result<DatabaseKey, String> {
        let mut key = DatabaseKey::new();
        if !self.password.is_empty() {
            key = key.with_password(&self.password);
        }
        if let Some(path) = &self.keyfile {
            let mut f = fs::File::open(path)
                .map_err(|e| format!("Can't read the key file {}: {e}", path.display()))?;
            key = key
                .with_keyfile(&mut f)
                .map_err(|e| format!("Can't read the key file: {e}"))?;
        }
        Ok(key)
    }
}

/// One entry as the list shows it. No password here.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: EntryId,
    pub uuid: String,
    pub title: String,
    pub user: String,
    pub url: String,
    pub group: String,
    pub notes: String,
    pub has_password: bool,
    pub modified: Option<String>,
    title_lc: String,
    rest_lc: String,
}

#[derive(Clone)]
pub struct Vault {
    pub path: PathBuf,
    key: Key,
    db: Database,
    mtime: Option<SystemTime>,
    pub items: Vec<Item>,
}

/// A new entry or an edit, as the form fills it in.
#[derive(Clone, Default)]
pub struct Draft {
    pub id: Option<EntryId>,
    pub group: Option<GroupId>,
    pub title: String,
    pub user: String,
    pub password: Zeroizing<String>,
    pub url: String,
    pub notes: String,
    /// Only for a new entry; an edit leaves its tags alone.
    pub tags: Vec<String>,
}

fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn open_db(path: &Path, key: &Key) -> Result<Database, String> {
    let bytes = fs::read(path).map_err(|e| format!("Can't read {}: {e}", path.display()))?;
    Database::parse(&bytes, key.database_key()?).map_err(|e| {
        let msg = e.to_string();
        if msg.contains("Incorrect key") || msg.contains("HMAC") || msg.contains("hash") {
            "Wrong password".to_string()
        } else {
            format!("Can't open the vault: {msg}")
        }
    })
}

impl Vault {
    /// Opens the vault (the slow part is the file's key derivation: about a second).
    pub fn open(path: PathBuf, key: Key) -> Result<Vault, String> {
        let stamp = mtime(&path);
        let db = open_db(&path, &key)?;
        let mut vault = Vault {
            path,
            key,
            db,
            mtime: stamp,
            items: Vec::new(),
        };
        vault.index();
        Ok(vault)
    }

    /// The file changed on disk since we read it (Syncthing brought an edit from another computer).
    pub fn changed_on_disk(&self) -> bool {
        mtime(&self.path) != self.mtime
    }

    /// What it takes to open the same file again, without holding on to `self`.
    pub fn opener(&self) -> (PathBuf, Key) {
        (self.path.clone(), self.key.clone())
    }

    pub fn password(&self, id: EntryId) -> Option<Zeroizing<String>> {
        self.db
            .entry(id)
            .and_then(|e| e.get_password().map(|p| Zeroizing::new(p.to_string())))
    }

    pub fn item(&self, id: EntryId) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Every group but the recycle bin, as "Parent / Child" paths, root first.
    pub fn groups(&self) -> Vec<(GroupId, String)> {
        let bin = self.db.recycle_bin().map(|g| g.id());
        let mut out = Vec::new();
        let mut stack = vec![(self.db.root().id(), String::new())];
        while let Some((id, path)) = stack.pop() {
            if Some(id) == bin {
                continue;
            }
            let Some(group) = self.db.group(id) else {
                continue;
            };
            let label = if path.is_empty() {
                group.name.clone()
            } else {
                path.clone()
            };
            out.push((id, label));
            let mut kids: Vec<_> = group.groups().map(|g| (g.id(), g.name.clone())).collect();
            kids.sort_by_key(|k| std::cmp::Reverse(k.1.to_lowercase()));
            for (kid, name) in kids {
                let p = if path.is_empty() {
                    name
                } else {
                    format!("{path} / {name}")
                };
                stack.push((kid, p));
            }
        }
        out
    }

    pub fn group_of(&self, id: EntryId) -> Option<GroupId> {
        self.db.entry(id).map(|e| e.parent().id())
    }

    fn index(&mut self) {
        let bin = self.db.recycle_bin().map(|g| g.id());
        let mut items = Vec::new();
        let mut stack = vec![(self.db.root().id(), String::new())];
        while let Some((gid, path)) = stack.pop() {
            if Some(gid) == bin {
                continue;
            }
            let Some(group) = self.db.group(gid) else {
                continue;
            };
            for e in group.entries() {
                let get = |k: &str| e.get(k).unwrap_or_default().to_string();
                let (title, user, url, notes) = (
                    get(fields::TITLE),
                    get(fields::USERNAME),
                    get(fields::URL),
                    get(fields::NOTES),
                );
                let title = if title.trim().is_empty() {
                    host(&url).unwrap_or("(untitled)").to_string()
                } else {
                    title
                };
                let rest_lc = format!(
                    "{user} {} {path} {}",
                    host(&url).unwrap_or(&url),
                    e.tags.join(" ")
                )
                .to_lowercase();
                items.push(Item {
                    id: e.id(),
                    uuid: e.id().uuid().to_string(),
                    title_lc: title.to_lowercase(),
                    title,
                    user,
                    url,
                    group: path.clone(),
                    notes,
                    has_password: e.get_password().is_some_and(|p| !p.is_empty()),
                    modified: e
                        .times
                        .last_modification
                        .map(|t| t.format("%-d %b %Y").to_string()),
                    rest_lc,
                });
            }
            for g in group.groups() {
                let p = if path.is_empty() {
                    g.name.clone()
                } else {
                    format!("{path} / {}", g.name)
                };
                stack.push((g.id(), p));
            }
        }
        items.sort_by(|a, b| a.title_lc.cmp(&b.title_lc));
        self.items = items;
    }

    /// Saves one new or changed entry. The file is read again first if it changed on disk, so an
    /// edit from another computer isn't lost; the result goes to a temporary file, is opened again
    /// and checked, the old file is copied to `backups`, and only then replaces the vault.
    /// The file as it is now, ready to change: read again if Syncthing brought a newer one.
    fn current_db(&self) -> Result<Database, String> {
        let mut db = if self.changed_on_disk() {
            open_db(&self.path, &self.key)?
        } else {
            self.db.clone()
        };
        // KeePassXC writes KDBX 4.0; saving writes 4.1, which KeePassXC 2.7+ and KeePassium read.
        // A KDBX 3 vault can only be read here.
        db.upgrade().map_err(|_| {
            "This vault is in the old KDBX 3 format: in KeePassXC, Database settings → Security → \
             Encryption settings, switch it to KDBX 4 and save; then it can be edited here"
                .to_string()
        })?;
        Ok(db)
    }

    pub fn save(&mut self, draft: &Draft, backups: &Path) -> Result<EntryId, String> {
        let mut db = self.current_db()?;
        let before = count_entries(&db);
        let id = apply(&mut db, draft)?;
        let expect = before + usize::from(draft.id.is_none());
        self.write(&db, backups, |check| {
            let saved = check
                .entry(id)
                .ok_or("The saved file lost the entry; the vault is unchanged")?;
            let same = |k: &str, v: &str| saved.get(k).unwrap_or_default() == v;
            if !(same(fields::TITLE, &draft.title)
                && same(fields::USERNAME, &draft.user)
                && same(fields::PASSWORD, &draft.password)
                && same(fields::URL, &draft.url)
                && same(fields::NOTES, &draft.notes))
            {
                return Err(
                    "The saved file didn't read back the same; the vault is unchanged".to_string(),
                );
            }
            if count_entries(check) != expect {
                return Err(
                    "The saved file has a different number of entries; the vault is unchanged"
                        .to_string(),
                );
            }
            Ok(())
        })?;
        Ok(id)
    }

    /// Adds `drafts` to the root's group called `group` (made if it's missing) in one checked save.
    /// Ones the vault already has are left out. Returns how many it added.
    pub fn add_all(
        &mut self,
        group: &str,
        drafts: &[Draft],
        backups: &Path,
    ) -> Result<usize, String> {
        let mut db = self.current_db()?;
        let known = in_use(&db);
        let mut new: Vec<&Draft> = Vec::new();
        for d in drafts {
            let twice = new.iter().any(|n| has(std::slice::from_ref(n), d));
            if !twice && !has(&known, d) {
                new.push(d);
            }
        }
        if new.is_empty() {
            return Ok(0);
        }
        let expect = count_entries(&db) + new.len();
        let bin = db.recycle_bin().map(|g| g.id());
        let found = db
            .root()
            .groups()
            .find(|g| g.name == group && Some(g.id()) != bin)
            .map(|g| g.id());
        let gid = found.unwrap_or_else(|| {
            let mut root = db.root_mut();
            let mut made = root.add_group();
            made.name = group.into();
            made.id()
        });
        for d in &new {
            let d = Draft {
                id: None,
                group: Some(gid),
                ..(*d).clone()
            };
            apply(&mut db, &d)?;
        }
        self.write(&db, backups, |check| {
            let saved = in_use(check);
            if count_entries(check) != expect || !new.iter().all(|d| has(&saved, d)) {
                return Err(
                    "The saved file didn't read back the same; the vault is unchanged".to_string(),
                );
            }
            Ok(())
        })?;
        Ok(new.len())
    }

    /// The vault has this account already: its user and password, under the same title or site.
    pub fn knows(&self, d: &Draft) -> bool {
        has(&in_use(&self.db), d)
    }

    /// Syncthing's copies from an edit made on two computers at once, next to the vault:
    /// `passwords.sync-conflict-20261215-101010-ABCD123.kdbx`.
    pub fn conflicts(&self) -> Vec<PathBuf> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        let Some(stem) = self.path.file_stem().and_then(|s| s.to_str()) else {
            return Vec::new();
        };
        let prefix = format!("{stem}.sync-conflict-");
        let mut found: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".kdbx"))
            })
            .collect();
        found.sort();
        found
    }

    /// Merges Syncthing's conflict copies into the vault as KeePassXC's "Merge from database"
    /// does: both sides' edits stay, the older one in the entry's history, and a delete wins over
    /// an older edit. The copies then move to the backups. A copy with another password stays.
    pub fn merge_conflicts(&mut self, backups: &Path) -> Result<usize, String> {
        let found = self.conflicts();
        if found.is_empty() {
            return Ok(0);
        }
        let mut db = self.current_db()?;
        let mut merged = Vec::new();
        for path in found {
            let Ok(other) = open_db(&path, &self.key) else {
                continue;
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            db.merge(&other)
                .map_err(|e| format!("Couldn't merge {name}: {e}; the vault is unchanged"))?;
            merged.push(path);
        }
        if merged.is_empty() {
            return Ok(0);
        }
        let expect = count_entries(&db);
        self.write(&db, backups, |check| {
            if count_entries(check) == expect {
                Ok(())
            } else {
                Err("The merged file read back different; the vault is unchanged".to_string())
            }
        })?;
        for path in &merged {
            stash(path, backups)?;
        }
        Ok(merged.len())
    }

    /// Writes `db` next to the vault, reads it back with the same key and lets `verify` look at
    /// it, keeps a backup of the old file, and only then swaps it in.
    fn write(
        &mut self,
        db: &Database,
        backups: &Path,
        verify: impl FnOnce(&Database) -> Result<(), String>,
    ) -> Result<(), String> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        let name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("vault.kdbx");
        let tmp = dir.join(format!(".{name}.agentum-saving"));
        let result = (|| {
            let mut f = fs::File::create(&tmp)
                .map_err(|e| format!("Can't write next to the vault: {e}"))?;
            db.save(&mut f, self.key.database_key()?)
                .map_err(|e| format!("Can't save: {e}"))?;
            f.flush()
                .and_then(|_| f.sync_all())
                .map_err(|e| format!("Can't save: {e}"))?;
            drop(f);
            if let Ok(meta) = fs::metadata(&self.path) {
                let _ = fs::set_permissions(&tmp, meta.permissions());
            }
            // Read back what we wrote, with the same key, before it replaces anything.
            let check = open_db(&tmp, &self.key).map_err(|e| {
                format!("The saved file didn't open again ({e}); the vault is unchanged")
            })?;
            verify(&check)?;
            backup(&self.path, backups)?;
            fs::rename(&tmp, &self.path).map_err(|e| format!("Can't replace the vault: {e}"))?;
            Ok(check)
        })();
        match result {
            Ok(check) => {
                self.db = check;
                self.mtime = mtime(&self.path);
                self.index();
                Ok(())
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                Err(e)
            }
        }
    }
}

/// Moves a merged conflict copy out of the synced folder into the backups (copying when they're
/// on different disks).
fn stash(path: &Path, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Can't make the backup folder: {e}"))?;
    let to = dir.join(path.file_name().unwrap_or_default());
    if fs::rename(path, &to).is_err() {
        fs::copy(path, &to)
            .and_then(|_| fs::remove_file(path))
            .map_err(|e| format!("Merged, but couldn't move {} away: {e}", path.display()))?;
    }
    Ok(())
}

/// Every entry outside the recycle bin.
fn in_use(db: &Database) -> Vec<Draft> {
    let bin = db.recycle_bin().map(|g| g.id());
    let mut out = Vec::new();
    let mut stack = vec![db.root().id()];
    while let Some(group) = stack.pop().and_then(|id| db.group(id)) {
        for e in group.entries() {
            let get = |k: &str| e.get(k).unwrap_or_default().to_string();
            out.push(Draft {
                title: get(fields::TITLE),
                user: get(fields::USERNAME),
                password: Zeroizing::new(e.get_password().unwrap_or_default().to_string()),
                url: get(fields::URL),
                notes: get(fields::NOTES),
                ..Draft::default()
            });
        }
        stack.extend(group.groups().map(|g| g.id()).filter(|g| Some(*g) != bin));
    }
    out
}

/// `d` is among `entries`. Many sites share a user and a password, so the title or the site has to
/// match too; and what its notes say has to be there.
fn has(entries: &[Draft], d: &Draft) -> bool {
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    let site = |d: &Draft| host(&d.url).map(|h| h.trim_start_matches("www.").to_lowercase());
    entries.iter().any(|e| {
        *e.password == *d.password
            && same(&e.user, &d.user)
            && (same(&e.title, &d.title) || site(d).is_some() && site(e) == site(d))
            && e.notes.contains(&d.notes)
    })
}

fn count_entries(db: &Database) -> usize {
    let mut n = 0;
    let mut stack = vec![db.root().id()];
    while let Some(gid) = stack.pop() {
        if let Some(g) = db.group(gid) {
            n += g.entries().count();
            stack.extend(g.groups().map(|g| g.id()));
        }
    }
    n
}

fn apply(db: &mut Database, d: &Draft) -> Result<EntryId, String> {
    let set = |e: &mut keepass::db::EntryTrack<'_>| {
        e.set_unprotected(fields::TITLE, d.title.clone());
        e.set_unprotected(fields::USERNAME, d.user.clone());
        e.set_protected(fields::PASSWORD, d.password.to_string());
        e.set_unprotected(fields::URL, d.url.clone());
        e.set_unprotected(fields::NOTES, d.notes.clone());
    };
    match d.id {
        Some(id) => {
            let mut e = db
                .entry_mut(id)
                .ok_or("That entry was deleted on another device")?;
            // KeePass keeps the old version in the entry's history, as KeePassXC does.
            e.edit_tracking(set);
            if let Some(g) = d
                .group
                .filter(|g| Some(*g) != db.entry(id).map(|e| e.parent().id()))
            {
                db.entry_mut(id)
                    .ok_or("entry vanished")?
                    .edit_tracking(|e| {
                        let _ = e.move_to(g);
                    });
            }
            Ok(id)
        }
        None => {
            let gid = d
                .group
                .filter(|g| db.group(*g).is_some())
                .unwrap_or(db.root().id());
            let mut group = db.group_mut(gid).ok_or("That group is gone")?;
            let mut e = group.add_entry();
            let id = e.id();
            e.set_unprotected(fields::TITLE, d.title.clone());
            e.set_unprotected(fields::USERNAME, d.user.clone());
            e.set_protected(fields::PASSWORD, d.password.to_string());
            e.set_unprotected(fields::URL, d.url.clone());
            e.set_unprotected(fields::NOTES, d.notes.clone());
            e.tags = d.tags.clone();
            Ok(id)
        }
    }
}

/// Copies the vault into `dir` with the time in its name, keeping the newest 20.
fn backup(path: &Path, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Can't make the backup folder: {e}"))?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("vault");
    fs::copy(path, dir.join(format!("{stem}-{stamp}.kdbx")))
        .map_err(|e| format!("Can't back up the vault first: {e}"))?;
    let mut old: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "kdbx"))
        .collect();
    old.sort();
    while old.len() > 20 {
        let _ = fs::remove_file(old.remove(0));
    }
    Ok(())
}

/// `https://accounts.example.com/login` → `accounts.example.com`.
pub fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let h = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let h = h.split(':').next()?;
    (!h.is_empty()).then_some(h)
}

/// The entries that match `query`, best first. Every word has to be somewhere (title, user,
/// site, group or tags); the title counts most. Ties go to what was copied most recently.
pub fn search(items: &[Item], query: &str, recent: &HashMap<String, u64>) -> Vec<usize> {
    let q = query.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let used = |i: &Item| recent.get(&i.uuid).copied().unwrap_or(0);
    let mut hits: Vec<(i64, u64, usize)> = Vec::new();
    for (n, item) in items.iter().enumerate() {
        let mut score = 0i64;
        let mut ok = true;
        for w in &words {
            if item.title_lc.starts_with(w) {
                score += 100;
            } else if item
                .title_lc
                .split(|c: char| !c.is_alphanumeric())
                .any(|part| part.starts_with(w))
            {
                score += 60;
            } else if item.title_lc.contains(w) {
                score += 40;
            } else if item.rest_lc.contains(w) {
                score += 15;
            } else {
                ok = false;
                break;
            }
        }
        if !ok && words.len() == 1 && subsequence(&item.title_lc, words[0]) {
            ok = true;
            score = 5;
        }
        if ok {
            hits.push((score, used(item), n));
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    hits.into_iter().map(|h| h.2).collect()
}

fn subsequence(hay: &str, needle: &str) -> bool {
    let mut it = hay.chars();
    needle.chars().all(|c| it.any(|h| h == c))
}

/// A random password: `len` characters from letters, digits and symbols, with at least one of each.
pub fn generate(len: usize) -> Zeroizing<String> {
    use rand::Rng;
    const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const DIGIT: &[u8] = b"23456789";
    const SYMBOL: &[u8] = b"-_.!@#$%^&*+=?";
    let all: Vec<u8> = [LOWER, UPPER, DIGIT, SYMBOL].concat();
    let mut rng = rand::rng();
    loop {
        let s: String = (0..len.max(8))
            .map(|_| all[rng.random_range(0..all.len())] as char)
            .collect();
        let has = |set: &[u8]| s.bytes().any(|b| set.contains(&b));
        if has(LOWER) && has(UPPER) && has(DIGIT) && has(SYMBOL) {
            return Zeroizing::new(s);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use keepass::config::{DatabaseConfig, KdfConfig};

    /// A small vault with a cheap key derivation, so tests are quick.
    pub fn fixture(dir: &Path, password: &str) -> PathBuf {
        let mut config = DatabaseConfig::default();
        config.kdf_config = KdfConfig::Argon2 {
            iterations: 2,
            memory: 1024 * 1024,
            parallelism: 1,
            version: argon2::Version::Version13,
        };
        let mut db = Database::with_config(config);
        db.root_mut().name = "Passwords".into();
        let add = |g: &mut keepass::db::GroupMut<'_>, t: &str, u: &str, p: &str, url: &str| {
            let mut e = g.add_entry();
            e.set_unprotected(fields::TITLE, t);
            e.set_unprotected(fields::USERNAME, u);
            e.set_protected(fields::PASSWORD, p);
            e.set_unprotected(fields::URL, url);
        };
        {
            let mut root = db.root_mut();
            add(
                &mut root,
                "GitHub",
                "octo",
                "gh-secret",
                "https://github.com/login",
            );
            add(
                &mut root,
                "Google",
                "me@example.com",
                "g-secret",
                "https://accounts.google.com",
            );
            let mut work = root.add_group();
            work.name = "Work".into();
            add(
                &mut work,
                "Jira",
                "me@work.test",
                "jira-secret",
                "https://work.atlassian.net",
            );
        }
        let path = dir.join("test.kdbx");
        db.save(
            &mut fs::File::create(&path).unwrap(),
            DatabaseKey::new().with_password(password),
        )
        .unwrap();
        path
    }

    fn key(p: &str) -> Key {
        Key {
            password: Zeroizing::new(p.into()),
            keyfile: None,
        }
    }

    fn tempdir() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "agentum-passwords-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn opens_and_lists_without_passwords() {
        let dir = tempdir();
        let path = fixture(&dir, "pw");
        assert_eq!(
            Vault::open(path.clone(), key("nope")).err().as_deref(),
            Some("Wrong password")
        );
        let v = Vault::open(path, key("pw")).unwrap();
        let titles: Vec<_> = v.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["GitHub", "Google", "Jira"]);
        let jira = v.items.iter().find(|i| i.title == "Jira").unwrap();
        assert_eq!(jira.group, "Work");
        assert_eq!(
            v.password(jira.id).as_deref().map(|s| s.as_str()),
            Some("jira-secret")
        );
        assert!(v.groups().iter().any(|(_, p)| p == "Work"));
    }

    #[test]
    fn search_ranks_titles_first() {
        let dir = tempdir();
        let v = Vault::open(fixture(&dir, "pw"), key("pw")).unwrap();
        let titles = |q: &str| {
            search(&v.items, q, &HashMap::new())
                .into_iter()
                .map(|i| v.items[i].title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(titles("g"), ["GitHub", "Google"]);
        assert_eq!(titles("work"), ["Jira"]);
        assert_eq!(titles("atlassian"), ["Jira"]);
        assert_eq!(titles("ghb"), ["GitHub"]);
        assert_eq!(titles("goo me"), ["Google"]);
        assert!(titles("zzz").is_empty());
        let mut recent = HashMap::new();
        recent.insert(v.items[1].uuid.clone(), 10);
        let order = search(&v.items, "", &recent)
            .into_iter()
            .map(|i| v.items[i].title.clone())
            .collect::<Vec<_>>();
        assert_eq!(order, ["Google", "GitHub", "Jira"]);
    }

    #[test]
    fn saves_new_and_edited_entries_with_a_backup() {
        let dir = tempdir();
        let path = fixture(&dir, "pw");
        let backups = dir.join("backups");
        let mut v = Vault::open(path.clone(), key("pw")).unwrap();
        let draft = Draft {
            title: "Bank".into(),
            user: "me".into(),
            password: Zeroizing::new("b4nk!".into()),
            url: "https://bank.test".into(),
            ..Default::default()
        };
        let id = v.save(&draft, &backups).unwrap();
        assert_eq!(v.items.len(), 4);
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);

        let again = Vault::open(path.clone(), key("pw")).unwrap();
        assert_eq!(again.password(id).unwrap().as_str(), "b4nk!");

        let gh = v.items.iter().find(|i| i.title == "GitHub").unwrap().id;
        let edit = Draft {
            id: Some(gh),
            title: "GitHub".into(),
            user: "octo".into(),
            password: Zeroizing::new("new-gh".into()),
            url: "https://github.com".into(),
            ..Default::default()
        };
        v.save(&edit, &backups).unwrap();
        let again = Vault::open(path.clone(), key("pw")).unwrap();
        assert_eq!(again.password(gh).unwrap().as_str(), "new-gh");
        assert_eq!(
            again
                .db
                .entry(gh)
                .unwrap()
                .history
                .as_ref()
                .map(|h| h.get_entries().len()),
            Some(1),
            "the old password is kept in history"
        );
        assert_eq!(again.items.len(), 4);
        assert!(!dir.join(".test.kdbx.agentum-saving").exists());
    }

    #[test]
    fn adds_many_at_once_and_skips_what_it_has() {
        let dir = tempdir();
        let path = fixture(&dir, "pw");
        let backups = dir.join("backups");
        let mut v = Vault::open(path.clone(), key("pw")).unwrap();
        let draft = |title: &str, user: &str, pw: &str, notes: &str| Draft {
            tags: vec!["Northwind Bank".into()],
            title: title.into(),
            user: user.into(),
            password: Zeroizing::new(pw.into()),
            notes: notes.into(),
            ..Draft::default()
        };
        let all = [
            draft("github", "Octo", "gh-secret", ""), // there already
            draft("GitLab", "octo", "gh-secret", ""), // same password, another site
            draft("GitHub", "octo", "gh-secret", "a new line"),
            draft("Text", "", "", " a <b> & \"c\"\n\n\tñandú 🔑 ]]>\n"),
        ];
        assert!(v.knows(&all[0]) && !v.knows(&all[1]) && !v.knows(&all[2]));
        assert_eq!(v.add_all("From Notes", &all, &backups).unwrap(), 3);
        assert_eq!(
            v.add_all("From Notes", &all, &backups).unwrap(),
            0,
            "again: nothing new"
        );
        assert_eq!(
            fs::read_dir(&backups).unwrap().count(),
            1,
            "one save, one backup"
        );
        let again = Vault::open(path, key("pw")).unwrap();
        assert_eq!(again.items.len(), 6);
        let groups = again.groups();
        assert_eq!(groups.iter().filter(|g| g.1 == "From Notes").count(), 1);
        let text = again.items.iter().find(|i| i.title == "Text").unwrap();
        assert_eq!(
            (text.group.as_str(), &text.notes),
            ("From Notes", &all[3].notes)
        );
        // Found by the note it came from.
        assert_eq!(search(&again.items, "northwind", &HashMap::new()).len(), 3);
    }

    #[test]
    fn an_edit_made_elsewhere_is_kept() {
        let dir = tempdir();
        let path = fixture(&dir, "pw");
        let mut mine = Vault::open(path.clone(), key("pw")).unwrap();
        // Another computer adds an entry (Syncthing replaces the file).
        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut theirs = Vault::open(path.clone(), key("pw")).unwrap();
        theirs
            .save(
                &Draft {
                    title: "From mars".into(),
                    ..Default::default()
                },
                &dir.join("b2"),
            )
            .unwrap();
        assert!(mine.changed_on_disk());
        mine.save(
            &Draft {
                title: "From jupiter".into(),
                ..Default::default()
            },
            &dir.join("b1"),
        )
        .unwrap();
        let titles: Vec<_> = Vault::open(path, key("pw"))
            .unwrap()
            .items
            .into_iter()
            .map(|i| i.title)
            .collect();
        assert!(
            titles.contains(&"From mars".to_string())
                && titles.contains(&"From jupiter".to_string()),
            "{titles:?}"
        );
    }

    #[test]
    fn merges_a_syncthing_conflict_copy() {
        let dir = tempdir();
        let path = fixture(&dir, "pw");
        // Two computers edit the same vault offline; Syncthing keeps one and renames the other.
        let conflict = dir.join("test.sync-conflict-20261215-101010-ABCD123.kdbx");
        fs::copy(&path, &conflict).unwrap();
        let mut theirs = Vault::open(conflict.clone(), key("pw")).unwrap();
        let gh = theirs
            .items
            .iter()
            .find(|i| i.title == "GitHub")
            .unwrap()
            .id;
        std::thread::sleep(std::time::Duration::from_millis(1100));
        theirs
            .save(
                &Draft {
                    id: Some(gh),
                    title: "GitHub".into(),
                    user: "octo".into(),
                    password: Zeroizing::new("from-mars".into()),
                    url: "https://github.com".into(),
                    ..Default::default()
                },
                &dir.join("b2"),
            )
            .unwrap();
        let mut mine = Vault::open(path.clone(), key("pw")).unwrap();
        mine.save(
            &Draft {
                title: "From jupiter".into(),
                ..Default::default()
            },
            &dir.join("b1"),
        )
        .unwrap();
        // Another vault's conflict copy, and a copy with another password, are left alone.
        let other = dir.join("other.sync-conflict-20261215-101010-ABCD123.kdbx");
        fs::copy(&path, &other).unwrap();

        assert_eq!(mine.conflicts(), std::slice::from_ref(&conflict));
        let backups = dir.join("backups");
        assert_eq!(mine.merge_conflicts(&backups).unwrap(), 1);
        assert!(!conflict.exists() && other.exists());
        assert!(backups.join(conflict.file_name().unwrap()).exists());
        let again = Vault::open(path, key("pw")).unwrap();
        assert_eq!(again.password(gh).unwrap().as_str(), "from-mars");
        assert!(again.items.iter().any(|i| i.title == "From jupiter"));
        assert_eq!(again.items.len(), 4);
        assert_eq!(mine.merge_conflicts(&backups).unwrap(), 0);
    }

    /// A vault KeePassXC made: `AGENTUM_PASSWORDS_COMPAT=/path/file.kdbx PW=… cargo test -- --ignored`
    /// changes the first entry's password and adds "Gamma", in place, for KeePassXC to check.
    #[test]
    #[ignore]
    fn edits_a_keepassxc_vault() {
        let path = PathBuf::from(
            std::env::var("AGENTUM_PASSWORDS_COMPAT").expect("AGENTUM_PASSWORDS_COMPAT"),
        );
        let pw = std::env::var("PW").unwrap_or_default();
        let mut v = Vault::open(path.clone(), key(&pw)).unwrap();
        let n = v.items.len();
        let first = v.items[0].clone();
        let edit = Draft {
            id: Some(first.id),
            group: v.group_of(first.id),
            title: first.title,
            user: first.user,
            password: Zeroizing::new("first-changed".into()),
            url: first.url,
            notes: first.notes,
            ..Draft::default()
        };
        v.save(&edit, &path.with_extension("backups")).unwrap();
        let new = Draft {
            title: "Gamma".into(),
            user: "carol".into(),
            password: Zeroizing::new("gamma-secret".into()),
            url: "https://gamma.example".into(),
            notes: "made by agentum-passwords".into(),
            ..Default::default()
        };
        v.save(&new, &path.with_extension("backups")).unwrap();
        assert_eq!(Vault::open(path, key(&pw)).unwrap().items.len(), n + 1);
    }

    #[test]
    fn generated_passwords_mix_every_kind() {
        let p = generate(20);
        assert_eq!(p.len(), 20);
        assert_ne!(generate(20), p);
    }

    #[test]
    fn hosts() {
        assert_eq!(
            host("https://user@accounts.example.com:443/x?y"),
            Some("accounts.example.com")
        );
        assert_eq!(host("example.com/login"), Some("example.com"));
        assert_eq!(host(""), None);
    }
}
