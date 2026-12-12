//! Floatnote's notes sync through the hub. Local Markdown files stay the working copy; the hub
//! keeps a revision per note, and the app pulls deltas and pushes dirty notes. The long-poll in
//! `run` makes a change on another computer arrive in about a second.
use crate::Floatnote;
use floatnote_core::hub::{Delta, Hub, PutOutcome, SyncNote};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;
use std::{collections::BTreeMap, path::PathBuf, time::Duration};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Journal {
    pub cursor: i64,
    #[serde(default)]
    pub notes: BTreeMap<String, NoteState>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NoteState {
    pub rev: i64,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub deleted: bool,
}

fn state(app: &AppHandle) -> tauri::State<'_, Floatnote> {
    app.state::<Floatnote>()
}

fn journal(app: &AppHandle) -> Journal {
    state(app).journal.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

fn save(app: &AppHandle, next: &Journal) -> Result<(), String> {
    let s = state(app);
    *s.journal.lock().unwrap_or_else(|p| p.into_inner()) = next.clone();
    let value = serde_json::to_value(next).map_err(|e| e.to_string())?;
    floatnote_core::save_state(&s.sync_file, &value).map_err(|e| e.to_string())
}

fn dir(app: &AppHandle) -> PathBuf {
    state(app).notes_dir.clone()
}

fn hash(md: &str) -> String {
    hex::encode(sha2::Sha256::digest(md.as_bytes()))
}

fn emit(app: &AppHandle, status: &str, ids: &[String], conflicts: usize) {
    *state(app).sync_state.lock().unwrap_or_else(|p| p.into_inner()) = status.to_string();
    let _ = app.emit("floatnote-sync", json!({"state": status, "ids": ids, "conflicts": conflicts}));
}

pub fn status(app: &AppHandle) -> String {
    state(app).sync_state.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// A local edit that races a change from another device is kept as its own note. Nothing is
/// overwritten without a copy of the older draft.
fn conflict_copy(app: &AppHandle, id: &str, md: &str) -> Result<(), String> {
    let stamp = format!("{id} conflict {}", chrono::Local::now().format("%Y-%m-%d %H.%M.%S"));
    floatnote_core::create_in(&dir(app), &stamp, md).map(|_| ()).map_err(|e| e.to_string())
}

fn write_local(app: &AppHandle, id: &str, md: &str) -> Result<(), String> {
    let d = dir(app);
    let result = floatnote_core::write_in(&d, id, md, None).map_err(|e| e.to_string())?;
    match result {
        Ok(_) => Ok(()),
        Err(_) => Err("The local note changed while it was being synced.".into()),
    }
}

fn delete_local(app: &AppHandle, id: &str) -> Result<(), String> {
    let d = dir(app);
    let result = floatnote_core::delete_in(&d, id, None).map_err(|e| e.to_string())?;
    match result {
        Ok(()) | Err(_) => Ok(()),
    }
}

fn remote_parts(note: &Value) -> Option<(String, i64, String)> {
    let md = note["md"].as_str()?.to_string();
    let rev = note["rev"].as_i64().unwrap_or(0);
    let h = note["hash"].as_str().map(str::to_string).unwrap_or_else(|| hash(&md));
    Some((md, rev, h))
}

async fn apply(app: &AppHandle, hub: &Hub, changes: &[SyncNote], j: &mut Journal) -> Result<(Vec<String>, usize), String> {
    let d = dir(app);
    let mut ids = Vec::new();
    let mut conflicts = 0;
    for change in changes {
        // This device already holds this revision, usually the echo of its own save. Comparing
        // it against newer typing would split a conflict copy.
        if j.notes.get(&change.id).is_some_and(|s| s.rev >= change.rev && s.deleted == change.deleted) {
            continue;
        }
        if change.deleted {
            let local = floatnote_core::read_in(&d, &change.id).ok();
            if let Some(note) = &local {
                let clean = j.notes.get(&change.id).is_some_and(|s| !s.deleted && s.hash == hash(&note.md));
                if clean {
                    let _ = floatnote_core::delete_in(&d, &change.id, None);
                }
            }
            j.notes.insert(change.id.clone(), NoteState { rev: change.rev, hash: String::new(), deleted: true });
            ids.push(change.id.clone());
            continue;
        }
        let remote = hub.note(&change.id).await.map_err(|e| e.to_string())?;
        let local = floatnote_core::read_in(&d, &change.id).ok();
        let state = j.notes.get(&change.id).cloned();
        let local_hash = local.as_ref().map(|n| hash(&n.md));
        let clean = state.as_ref().is_some_and(|s| !s.deleted && local_hash.as_deref() == Some(s.hash.as_str()));
        if let Some(note) = local {
            if clean {
                if note.md != remote.md {
                    write_local(app, &change.id, &remote.md)?;
                    ids.push(change.id.clone());
                }
            } else if local_hash.as_deref() == Some(remote.hash.as_str()) {
                // Same content on both sides (the first sync, usually): just take the revision.
            } else {
                conflict_copy(app, &change.id, &note.md)?;
                write_local(app, &change.id, &remote.md)?;
                ids.push(change.id.clone());
                conflicts += 1;
            }
        } else {
            write_local(app, &change.id, &remote.md)?;
            ids.push(change.id.clone());
        }
        j.notes.insert(change.id.clone(), NoteState { rev: remote.rev.max(change.rev), hash: remote.hash.clone(), deleted: false });
    }
    Ok((ids, conflicts))
}

fn apply_conflict(app: &AppHandle, id: &str, local_md: &str, remote: &Value, j: &mut Journal) -> Result<(), String> {
    if remote["deleted"].as_bool().unwrap_or(false) {
        conflict_copy(app, id, local_md)?;
        delete_local(app, id)?;
        j.notes.insert(id.to_string(), NoteState { rev: remote["rev"].as_i64().unwrap_or(0), hash: String::new(), deleted: true });
        return Ok(());
    }
    let Some((md, rev, h)) = remote_parts(remote) else {
        return Err("The hub sent an invalid conflict.".into());
    };
    conflict_copy(app, id, local_md)?;
    write_local(app, id, &md)?;
    j.notes.insert(id.to_string(), NoteState { rev, hash: h, deleted: false });
    Ok(())
}

async fn push(app: &AppHandle, hub: &Hub, j: &mut Journal) -> Result<usize, String> {
    let d = dir(app);
    let local: BTreeMap<String, String> = floatnote_core::list_in(&d)
        .into_iter()
        .filter_map(|s| floatnote_core::read_in(&d, &s.id).ok().map(|n| (n.id, n.md)))
        .collect();
    let mut conflicts = 0;
    for (id, md) in &local {
        let state = j.notes.get(id).cloned();
        let h = hash(md);
        if state.as_ref().is_some_and(|s| !s.deleted && s.hash == h) {
            continue;
        }
        let base = state.as_ref().map(|s| s.rev).unwrap_or(0);
        match hub.put_note(id, md, base).await.map_err(|e| e.to_string())? {
            PutOutcome::Saved { rev, hash, .. } => {
                j.notes.insert(id.clone(), NoteState { rev, hash, deleted: false });
            }
            PutOutcome::Conflict(remote) => {
                apply_conflict(app, id, md, &remote, j)?;
                conflicts += 1;
            }
            PutOutcome::Deleted { rev } => {
                j.notes.insert(id.clone(), NoteState { rev, hash: String::new(), deleted: true });
            }
        }
    }
    for (id, state) in j.notes.clone() {
        if state.deleted || local.contains_key(&id) {
            continue;
        }
        match hub.delete_note(&id, state.rev).await.map_err(|e| e.to_string())? {
            PutOutcome::Deleted { rev } => {
                j.notes.insert(id, NoteState { rev, hash: String::new(), deleted: true });
            }
            PutOutcome::Conflict(remote) => {
                if let Some((md, rev, h)) = remote_parts(&remote) {
                    write_local(app, &id, &md)?;
                    j.notes.insert(id, NoteState { rev, hash: h, deleted: false });
                } else {
                    conflict_copy(app, &id, "")?;
                }
                conflicts += 1;
            }
            PutOutcome::Saved { .. } => {}
        }
    }
    Ok(conflicts)
}

async fn pass(app: &AppHandle, hub: &Hub) -> Result<(Vec<String>, usize), String> {
    let managed = state(app);
    let _run = managed.sync_run.lock().await;
    let mut j = journal(app);
    let mut cursor = j.cursor;
    let mut ids = Vec::new();
    let mut conflicts = 0;
    loop {
        let delta: Delta = hub.notes(cursor).await.map_err(|e| e.to_string())?;
        if delta.reset {
            j.cursor = 0;
            cursor = 0;
            continue;
        }
        if delta.notes.is_empty() {
            if delta.cursor > cursor {
                cursor = delta.cursor;
            }
            break;
        }
        let (changed, clash) = apply(app, hub, &delta.notes, &mut j).await?;
        ids.extend(changed);
        conflicts += clash;
        let next = delta.cursor.max(cursor);
        if next <= cursor {
            break;
        }
        cursor = next;
    }
    j.cursor = cursor;
    conflicts += push(app, hub, &mut j).await?;
    save(app, &j)?;
    Ok((ids, conflicts))
}

async fn run(app: &AppHandle) -> Result<(), String> {
    let hub = state(app).hub.clone().ok_or("Floatnote has no hub configured.")?;
    let (ids, conflicts) = pass(app, &hub).await?;
    emit(app, if conflicts > 0 { "conflict" } else { "synced" }, &ids, conflicts);
    loop {
        let cursor = journal(app).cursor;
        let delta = hub.wait(cursor, Duration::from_secs(25)).await.map_err(|e| e.to_string())?;
        if delta.reset {
            let (ids, conflicts) = pass(app, &hub).await?;
            emit(app, if conflicts > 0 { "conflict" } else { "synced" }, &ids, conflicts);
            continue;
        }
        let managed = state(app);
        let _run = managed.sync_run.lock().await;
        let mut j = journal(app);
        let (ids, mut conflicts) = apply(app, &hub, &delta.notes, &mut j).await?;
        j.cursor = delta.cursor.max(j.cursor);
        conflicts += push(app, &hub, &mut j).await?;
        save(app, &j)?;
        emit(app, if conflicts > 0 { "conflict" } else { "synced" }, &ids, conflicts);
    }
}

/// Start the background loop. A hub-less app keeps working locally and says so.
pub fn start(app: AppHandle) {
    if state(&app).hub.is_none() {
        emit(&app, "local", &[], 0);
        return;
    }
    tauri::async_runtime::spawn(async move {
        let mut backoff = Duration::from_secs(2);
        loop {
            match run(&app).await {
                Ok(()) => backoff = Duration::from_secs(2),
                Err(error) => {
                    eprintln!("floatnote sync: {error}");
                    emit(&app, "offline", &[], 0);
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                }
            }
        }
    });
}

/// Push the note a local command just saved. A hub conflict writes the hub's copy locally and
/// gives it back to the editor, which shows the same "keep mine / use synced" choice as a local
/// conflict.
pub async fn after_change(app: &AppHandle, command: &str, args: &Value, result: &Value) -> Result<Option<Value>, String> {
    let Some(hub) = state(app).hub.clone() else {
        return Ok(None);
    };
    if command == "write" && result.get("conflict").is_some() {
        return Ok(None);
    }
    let managed = state(app);
    let _run = managed.sync_run.lock().await;
    let mut j = journal(app);
    let id = match command {
        "create" | "restore" => result.as_str().unwrap_or_default().to_string(),
        _ => args["id"].as_str().unwrap_or_default().to_string(),
    };
    match command {
        "write" => {
            let md = args["md"].as_str().unwrap_or_default();
            let base = j.notes.get(&id).map(|s| s.rev).unwrap_or(0);
            let outcome = match hub.put_note(&id, md, base).await {
                Ok(outcome) => outcome,
                Err(error) => {
                    eprintln!("floatnote sync: {error}");
                    return Ok(None);
                }
            };
            match outcome {
                PutOutcome::Saved { rev, hash, .. } => {
                    j.notes.insert(id, NoteState { rev, hash, deleted: false });
                }
                PutOutcome::Conflict(remote) => {
                    if remote["deleted"].as_bool().unwrap_or(false) {
                        return Ok(Some(json!({"conflict": remote})));
                    }
                    let Some((md, rev, h)) = remote_parts(&remote) else {
                        return Err("The hub sent an invalid conflict.".into());
                    };
                    write_local(app, &id, &md)?;
                    j.notes.insert(id, NoteState { rev, hash: h, deleted: false });
                    save(app, &j)?;
                    return Ok(Some(json!({"conflict": remote})));
                }
                PutOutcome::Deleted { rev } => {
                    j.notes.insert(id, NoteState { rev, hash: String::new(), deleted: true });
                }
            }
        }
        "create" | "restore" => {
            let note = floatnote_core::read_in(&dir(app), &id).map_err(|e| e.to_string())?;
            let base = j.notes.get(&id).map(|s| s.rev).unwrap_or(0);
            let outcome = match hub.put_note(&id, &note.md, base).await {
                Ok(outcome) => outcome,
                Err(error) => {
                    eprintln!("floatnote sync: {error}");
                    return Ok(None);
                }
            };
            match outcome {
                PutOutcome::Saved { rev, hash, .. } => {
                    j.notes.insert(id, NoteState { rev, hash, deleted: false });
                }
                PutOutcome::Conflict(remote) => {
                    apply_conflict(app, &id, &note.md, &remote, &mut j)?;
                }
                PutOutcome::Deleted { rev } => {
                    j.notes.insert(id, NoteState { rev, hash: String::new(), deleted: true });
                }
            }
        }
        "delete" => {
            let base = j.notes.get(&id).map(|s| s.rev).unwrap_or(0);
            let outcome = match hub.delete_note(&id, base).await {
                Ok(outcome) => outcome,
                Err(error) => {
                    eprintln!("floatnote sync: {error}");
                    return Ok(None);
                }
            };
            match outcome {
                PutOutcome::Deleted { rev } => {
                    j.notes.insert(id, NoteState { rev, hash: String::new(), deleted: true });
                }
                PutOutcome::Conflict(remote) => {
                    if let Some((md, rev, h)) = remote_parts(&remote) {
                        write_local(app, &id, &md)?;
                        j.notes.insert(id, NoteState { rev, hash: h, deleted: false });
                        save(app, &j)?;
                        return Err("This note changed on another device; its synced copy was kept.".into());
                    }
                }
                PutOutcome::Saved { .. } => {}
            }
        }
        _ => return Ok(None),
    }
    save(app, &j)?;
    Ok(None)
}
