//! The voice memory. Rename a voice in a note (say Speaker 2 to Ana) and
//! Eardrop keeps a fingerprint of Ana's voice; after later calls, a voice close
//! enough to it is called Ana instead of Speaker N.
//!
//! A fingerprint is the WeSpeaker ResNet34 embedding the diarizer already
//! computes, averaged over a voice's turns. The diarizer writes one for every
//! voice it finds (`--voices-out`), and learning fingerprints the turns the
//! user named, cut from the note's kept audio (`embed`), so a note recorded
//! before this existed teaches as well as a new one. Linux only so far: the
//! macOS diarizer gives no fingerprints, so there nothing is learned or named.
//! Fingerprints stay in the local database and are never synced.
//!
//! A person is remembered per channel, the mic or the call audio, and a voice
//! is only compared with voices learned on its own side: a call's codec
//! changes a voice, and a mic that hears the call through the speakers sounds
//! like the people on it (0.80 to 0.88 against them in the calibration).

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::diarize::{Segment, Voiceprints};
use crate::recording::ChunkSource;
use crate::{db, sessions, AppState};

/// A speaker id that names a remembered person instead of a voice to number.
/// Diarizers number their voices (`Speaker 2`, `S1`); none starts like this.
pub const MARK: &str = "voice:";

/// The remembered name a speaker id carries, if it carries one.
pub fn named(speaker_id: &str) -> Option<&str> {
    speaker_id.strip_prefix(MARK)
}

/// How close a voice must be to a remembered one to take its name: the cosine
/// similarity of their fingerprints. Calibrated on the user's recordings on
/// 2026-11-16: their own mic voice on other days scored 0.86 to 0.98 with a
/// minute or more of speech (0.74 from 9 s). Over call audio people sound more
/// alike: on a 4-person call on 2026-11-17, Berni's voice scored 0.90 against
/// his remembered one and 0.86 on another call, while the two other people on
/// the call scored 0.79 and 0.76, which 0.75 named Berni too. 0.82 sits
/// between, and a name goes to one voice per stream at most (`match_voices`).
pub const MATCH_THRESHOLD: f32 = 0.82;

/// A single microphone is usually one person, but a diarizer can split that
/// one voice in two when a call changes its tone, language, or distance from
/// the mic. On a 68-minute call the mic's two clusters scored 0.90, 0.80 and
/// 0.72 against each other while the remote side's two voices scored 0.80 —
/// different people over a call sit lower than that. When every kept mic
/// voice is at least this close, the stream is one person and takes `You`.
/// A room with two people stays separate: their centroids sit well below this.
pub const MIC_ONE_VOICE_SIMILARITY: f32 = 0.70;

/// The lowest pairwise similarity between the mic's kept voices, when there is
/// more than one, and only if every voice has a fingerprint. `None` means the
/// stream is already one voice or the sidecar gave nothing to compare.
pub fn mic_voice_similarity(segments: &[crate::diarize::Segment], prints: &crate::diarize::Voiceprints) -> Option<f32> {
    let ids: std::collections::BTreeSet<&str> = segments.iter().map(|s| s.speaker_id.as_str()).collect();
    if ids.len() < 2 {
        return None;
    }
    let ids: Vec<&str> = ids.into_iter().collect();
    let mut lowest = 1.0_f32;
    for (i, a) in ids.iter().enumerate() {
        for b in &ids[i + 1..] {
            let pa = prints.get(*a)?;
            let pb = prints.get(*b)?;
            lowest = lowest.min(cosine(&pa.embedding, &pb.embedding));
        }
    }
    Some(lowest)
}

/// A voice with less speech than this is too thin a sample to name anyone by.
pub const MIN_MATCH_SECONDS: f64 = 8.0;

/// One line of a call is a thinner sample than a whole voice, so its score
/// spreads wider. Measured line by line on two calls (Berni's lines against
/// three other people's): at 0.6, 68% of the other people's lines were named
/// Berni; at 0.80, 2% were, and 38% of Berni's own lines were named. A wrong
/// name is worse than "Call", so the box names only lines that close.
pub const LIVE_MATCH_THRESHOLD: f32 = 0.80;

/// Less speech than this in the turns a user named teaches nothing: from nine
/// seconds a voice scored 0.74 against itself, below the threshold.
const MIN_LEARN_SECONDS: f64 = 8.0;

/// Set once the people named in notes from before the voice memory are learned.
const BACKFILL_FLAG: &str = "voices_backfilled_v1";

/// When a new sample is folded in, each side weighs at most this much speech,
/// so a voice learned from hours of calls still moves when a call adds to it.
const BLEND_CAP_SECONDS: f64 = 600.0;

/// The channel a stream's voices are remembered under.
pub fn channel(source: ChunkSource) -> &'static str {
    match source {
        ChunkSource::Mic => "mic",
        ChunkSource::Sys => "sys",
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return -1.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let (na, nb) = (norm(a), norm(b));
    if na == 0.0 || nb == 0.0 {
        -1.0
    } else {
        dot / (na * nb)
    }
}

fn unit(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm == 0.0 {
        v.to_vec()
    } else {
        v.iter().map(|x| x / norm).collect()
    }
}

/// The remembered name for each found voice close enough to one learned on the
/// same channel, with how close. Two voices may take one name: a diarizer that
/// split a person in two is put back together.
pub fn match_voices(found: &Voiceprints, known: &[db::Voice], channel: &str) -> HashMap<String, (String, f32)> {
    // Every close-enough pairing, best first; then each voice takes at most
    // one name and each name goes to at most one voice. One person is one
    // voice in a stream, so a second voice close to Berni is someone else.
    let mut pairs: Vec<(f32, &String, &db::Voice)> = found
        .iter()
        .filter(|(_, voice)| voice.seconds >= MIN_MATCH_SECONDS)
        .flat_map(|(id, voice)| {
            known
                .iter()
                .filter(|k| k.channel == channel)
                .map(move |k| (cosine(&voice.embedding, &k.embedding), id, k))
        })
        .filter(|(similarity, _, _)| *similarity >= MATCH_THRESHOLD)
        .collect();
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut named: HashMap<String, (String, f32)> = HashMap::new();
    for (similarity, id, k) in pairs {
        if named.contains_key(id) || named.values().any(|(name, _)| name == &k.name) {
            continue;
        }
        named.insert(id.clone(), (k.name.clone(), similarity));
    }
    named
}

/// The segments, with each matched voice's id swapped for its name.
pub fn apply_names(segments: Vec<Segment>, names: &HashMap<String, (String, f32)>) -> Vec<Segment> {
    segments
        .into_iter()
        .map(|mut segment| {
            if let Some((name, _)) = names.get(&segment.speaker_id) {
                segment.speaker_id = format!("{MARK}{name}");
            }
            segment
        })
        .collect()
}

/// The remembered person a live line's fingerprint is close enough to.
fn live_match(print: &[f32], known: &[db::Voice], channel: &str) -> Option<String> {
    known
        .iter()
        .filter(|k| k.channel == channel)
        .map(|k| (k, cosine(print, &k.embedding)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, similarity)| *similarity >= LIVE_MATCH_THRESHOLD)
        .map(|(k, _)| k.name.clone())
}

/// Fingerprinting a line starts a Python process; two at a time is plenty.
static LIVE_PERMITS: std::sync::LazyLock<tokio::sync::Semaphore> =
    std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(2));

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LiveSpeaker {
    note_id: String,
    source: ChunkSource,
    start_ms: u64,
    name: String,
}

/// Names one line of the live transcript after a remembered person when its
/// voice is close enough, and tells the floating box. Does nothing while the
/// memory knows nobody on that side of the call.
pub async fn name_live_line(app: AppHandle, note_id: String, source: ChunkSource, start_ms: u64, wav: std::path::PathBuf) {
    let side = channel(source);
    let known: Vec<db::Voice> = {
        let state: State<AppState> = app.state();
        let conn = state.db.lock();
        db::voices_all(&conn).unwrap_or_default().into_iter().filter(|v| v.channel == side).collect()
    };
    if known.is_empty() {
        return;
    }
    let Ok(_permit) = LIVE_PERMITS.acquire().await else { return };
    let Ok(Some(print)) = crate::diarize::embed_spans(&app, &wav, &[(0, 3_600_000)]).await else { return };
    if let Some(name) = live_match(&print.embedding, &known, side) {
        let _ = app.emit("live_speaker", LiveSpeaker { note_id, source, start_ms, name });
    }
}

/// Names the voices of one diarize pass that the user has taught Eardrop.
/// The fingerprints are renamed alongside the segments, so a caller that
/// compares voices after naming (the mic one-person check) still finds them.
pub fn name_known_voices(app: &AppHandle, segments: Vec<Segment>, found: &mut Voiceprints, source: ChunkSource) -> Vec<Segment> {
    if found.is_empty() {
        return segments;
    }
    let known = {
        let state: State<AppState> = app.state();
        let conn = state.db.lock();
        db::voices_all(&conn).unwrap_or_default()
    };
    if known.is_empty() {
        return segments;
    }
    let names = match_voices(found, &known, channel(source));
    for (id, (name, similarity)) in &names {
        eprintln!("voices: {id} is {name} ({similarity:.2})");
        if let Some(print) = found.remove(id) {
            found.insert(format!("{MARK}{name}"), print);
        }
    }
    apply_names(segments, &names)
}

/// Whether naming a voice this teaches Eardrop who it is: a person's name,
/// not one of the labels Eardrop hands out itself.
pub fn learnable(label: &str) -> bool {
    let label = label.trim();
    let numbered = label
        .strip_prefix("Speaker ")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    // First-person labels are the user, not a contact. Learning "Me" or "Yo"
    // stores the user's own voice twice and makes the next call split them
    // into two "people"; the microphone already carries that identity.
    let first_person = matches!(
        label.to_lowercase().as_str(),
        "you" | "me" | "yo" | "i" | "myself" | "self" | "call"
    );
    !label.is_empty() && label.chars().count() <= 60 && !numbered && !first_person
}

/// Remove self-labels older builds learned as voices. One-shot; the flag makes
/// it a no-op after the first run. `db::voices_all` still shows real people.
pub fn prune_self_voices(conn: &rusqlite::Connection) {
    const FLAG: &str = "voices_pruned_self_v1";
    if db::get_setting(conn, FLAG).ok().flatten().is_some() {
        return;
    }
    let _ = conn.execute(
        "delete from voices where lower(name) in ('you','me','yo','i','myself','self')",
        [],
    );
    let _ = db::set_setting(conn, FLAG, "1");
}

/// A new sample folded into what is remembered, weighted by speech on each
/// side (capped), and the speech behind the result.
pub fn blend(old: Option<(&[f32], f64)>, new: &[f32], new_seconds: f64) -> (Vec<f32>, f64) {
    match old.filter(|(embedding, _)| embedding.len() == new.len()) {
        None => (unit(new), new_seconds),
        Some((old, old_seconds)) => {
            let (wo, wn) = (old_seconds.min(BLEND_CAP_SECONDS) as f32, new_seconds.min(BLEND_CAP_SECONDS) as f32);
            let mixed: Vec<f32> = old.iter().zip(new).map(|(a, b)| a * wo + b * wn).collect();
            (unit(&mixed), old_seconds + new_seconds)
        }
    }
}

/// The [start, end] of each turn labelled `name` in a session's timeline, by
/// the stream it was heard on (`mic`, `sys`).
fn spans_by_source(timeline: &str, name: &str) -> BTreeMap<String, Vec<(u64, u64)>> {
    let mut out: BTreeMap<String, Vec<(u64, u64)>> = BTreeMap::new();
    for line in timeline.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if v.get("label").and_then(|l| l.as_str()) != Some(name) {
            continue;
        }
        let (Some(start), Some(end), Some(source)) = (
            v.get("start_ms").and_then(|x| x.as_u64()),
            v.get("end_ms").and_then(|x| x.as_u64()),
            v.get("source").and_then(|x| x.as_str()),
        ) else {
            continue;
        };
        if end > start && (source == "mic" || source == "sys") {
            out.entry(source.to_string()).or_default().push((start, end));
        }
    }
    out
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VoiceLearned {
    name: String,
    seconds: f64,
}

/// Learns `name`'s voice from the turns labelled `name` in this note's kept
/// audio, folds it into the memory and tells the window. Does nothing when the
/// note kept no audio or there is too little speech to hear.
pub async fn learn(app: AppHandle, note_id: String, name: String) {
    match learn_from_note(&app, &note_id, &name).await {
        Ok(Some(seconds)) => {
            eprintln!("voices: learned {name} from {seconds:.0} s in {note_id}");
            let _ = app.emit("voice_learned", VoiceLearned { name, seconds });
        }
        Ok(None) => eprintln!("voices: too little of {name} to learn in {note_id}"),
        Err(e) => eprintln!("voices: learning {name} from {note_id} failed: {e}"),
    }
}

/// The stream a person spoke on most in a note. A few turns of theirs on the
/// other stream are leftovers of echo and of duplicate removal (the user's own
/// voice labelled with a caller's name, say), and must not teach anything.
fn dominant_source(takes: &[(std::path::PathBuf, BTreeMap<String, Vec<(u64, u64)>>)]) -> Option<String> {
    let mut ms: BTreeMap<&str, u64> = BTreeMap::new();
    for (_, by_source) in takes {
        for (source, spans) in by_source {
            *ms.entry(source.as_str()).or_default() += spans.iter().map(|(a, b)| b - a).sum::<u64>();
        }
    }
    ms.into_iter().max_by_key(|(_, total)| *total).map(|(source, _)| source.to_string())
}

async fn learn_from_note(app: &AppHandle, note_id: &str, name: &str) -> anyhow::Result<Option<f64>> {
    let app_dir = app.path().app_data_dir()?;
    let recordings = sessions::recordings_dir(&app_dir, note_id);
    let takes: Vec<(std::path::PathBuf, BTreeMap<String, Vec<(u64, u64)>>)> = sessions::resolve_sessions(&recordings)
        .into_iter()
        .filter_map(|(_, dir)| {
            let timeline = std::fs::read_to_string(dir.join("timeline.jsonl")).ok()?;
            Some((dir, spans_by_source(&timeline, name)))
        })
        .collect();
    let Some(channel) = dominant_source(&takes) else { return Ok(None) };
    // The speech-weighted mean over every take, on that stream only.
    let mut sum: Vec<f32> = Vec::new();
    let mut seconds = 0.0;
    for (dir, by_source) in &takes {
        let Some(spans) = by_source.get(&channel) else { continue };
        // A decoded copy when the take is stored as Opus, gone after this take.
        let Some(wav) = crate::kept_audio::take_wav(dir, &channel).await? else { continue };
        let Some(print) = crate::diarize::embed_spans(app, wav.path(), spans).await? else { continue };
        if sum.is_empty() {
            sum = vec![0.0; print.embedding.len()];
        }
        if print.embedding.len() == sum.len() {
            for (s, x) in sum.iter_mut().zip(&print.embedding) {
                *s += x * print.seconds as f32;
            }
            seconds += print.seconds;
        }
    }
    if seconds < MIN_LEARN_SECONDS {
        return Ok(None);
    }
    let state: State<AppState> = app.state();
    let conn = state.db.lock();
    let known = db::voices_all(&conn)?;
    let old = known.iter().find(|v| v.name == name && v.channel == channel);
    let (embedding, total) = blend(old.map(|v| (v.embedding.as_slice(), v.seconds)), &unit(&sum), seconds);
    db::voice_put(&conn, name, &channel, &embedding, total)?;
    Ok(Some(seconds))
}

/// Once, half a minute after launch: learns the people the user had already
/// named in notes from before the voice memory, as if just renamed there.
pub async fn backfill(app: AppHandle) {
    if !cfg!(target_os = "linux") {
        return; // only the Linux sidecar fingerprints
    }
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    let (done, app_dir) = {
        let state: State<AppState> = app.state();
        let conn = state.db.lock();
        (db::get_setting(&conn, BACKFILL_FLAG).ok().flatten().is_some(), app.path().app_data_dir())
    };
    let Ok(app_dir) = app_dir else { return };
    if done {
        return;
    }
    let Ok(entries) = std::fs::read_dir(app_dir.join("recordings")) else { return };
    for entry in entries.flatten() {
        let note_id = entry.file_name().to_string_lossy().into_owned();
        let live = {
            let state: State<AppState> = app.state();
            let conn = state.db.lock();
            db::get_note(&conn, &note_id).map(|n| n.deleted_at.is_none()).unwrap_or(false)
        };
        if !live {
            continue;
        }
        let mut names: Vec<String> = Vec::new();
        for (_, dir) in sessions::resolve_sessions(&entry.path()) {
            let Ok(timeline) = std::fs::read_to_string(dir.join("timeline.jsonl")) else { continue };
            for line in timeline.lines() {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
                if let Some(label) = v.get("label").and_then(|l| l.as_str()) {
                    if learnable(label) && !names.iter().any(|n| n == label) {
                        names.push(label.to_string());
                    }
                }
            }
        }
        for name in names {
            learn(app.clone(), note_id.clone(), name).await;
        }
    }
    let state: State<AppState> = app.state();
    let conn = state.db.lock();
    let _ = db::set_setting(&conn, BACKFILL_FLAG, "1");
}

/// A remembered voice, as Settings lists it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceInfo {
    name: String,
    seconds: f64,
    updated_at: i64,
}

/// One row per person, whatever channels they were learned on.
#[tauri::command]
pub fn voices_list(state: State<'_, AppState>) -> Result<Vec<VoiceInfo>, String> {
    let conn = state.db.lock();
    let voices = db::voices_all(&conn).map_err(|e| e.to_string())?;
    let mut people: Vec<VoiceInfo> = Vec::new();
    for v in voices {
        match people.last_mut() {
            Some(last) if last.name == v.name => {
                last.seconds += v.seconds;
                last.updated_at = last.updated_at.max(v.updated_at);
            }
            _ => people.push(VoiceInfo { name: v.name, seconds: v.seconds, updated_at: v.updated_at }),
        }
    }
    Ok(people)
}

#[tauri::command]
pub fn voices_forget(state: State<'_, AppState>, name: String) -> Result<(), String> {
    let conn = state.db.lock();
    db::voice_delete(&conn, &name).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diarize::Voiceprint;

    fn known(name: &str, embedding: &[f32]) -> db::Voice {
        db::Voice { name: name.into(), channel: "sys".into(), embedding: embedding.to_vec(), seconds: 60.0, updated_at: 0 }
    }

    fn found(entries: &[(&str, &[f32], f64)]) -> Voiceprints {
        entries
            .iter()
            .map(|(id, e, s)| (id.to_string(), Voiceprint { embedding: e.to_vec(), seconds: *s }))
            .collect()
    }

    #[test]
    fn a_voice_takes_the_closest_name_only_when_close_enough_and_long_enough() {
        let memory = [known("Ana", &[1.0, 0.0, 0.0]), known("Bo", &[0.0, 1.0, 0.0])];
        let voices = found(&[
            ("Speaker 1", &[0.9, 0.3, 0.1], 40.0),  // Ana at 0.94
            ("Speaker 2", &[0.6, 0.6, 0.5], 40.0),  // nobody: 0.61 at best
            ("Speaker 3", &[0.1, 0.95, 0.0], 4.0),  // Bo, but four seconds
            ("Speaker 4", &[0.95, 0.0, 0.2], 30.0), // closer to Ana still, at 0.98
        ]);
        let names = match_voices(&voices, &memory, "sys");
        let mut got: Vec<(&str, &str)> = names.iter().map(|(id, (n, _))| (id.as_str(), n.as_str())).collect();
        got.sort();
        // Ana is one voice: the closest one. Over call audio a second person
        // scored 0.79 against a remembered voice, so a runner-up is someone else.
        assert_eq!(got, [("Speaker 4", "Ana")]);
    }

    #[test]
    fn a_voice_is_only_compared_with_voices_from_its_own_side_of_the_call() {
        let memory = [known("Ana", &[1.0, 0.0, 0.0])];
        let voices = found(&[("Speaker 1", &[1.0, 0.0, 0.0], 40.0)]);
        assert!(match_voices(&voices, &memory, "mic").is_empty());
        assert_eq!(match_voices(&voices, &memory, "sys").len(), 1);
    }

    #[test]
    fn a_live_line_takes_a_name_only_from_its_own_side_and_close_enough() {
        let memory = [known("Ana", &[1.0, 0.0, 0.0])];
        assert_eq!(live_match(&[0.9, 0.43, 0.0], &memory, "sys").as_deref(), Some("Ana"), "0.9");
        assert_eq!(live_match(&[0.75, 0.66, 0.0], &memory, "sys"), None, "0.75: another caller can score that");
        assert_eq!(live_match(&[0.5, 0.86, 0.0], &memory, "sys"), None, "0.5");
        assert_eq!(live_match(&[1.0, 0.0, 0.0], &memory, "mic"), None, "learned on the call side");
    }

    #[test]
    fn named_voices_are_marked_and_the_rest_left_alone() {
        let seg = |id: &str| Segment { start_ms: 0, end_ms: 1000, speaker_id: id.into() };
        let names: HashMap<String, (String, f32)> = [("Speaker 2".to_string(), ("Ana".to_string(), 0.8))].into();
        let out = apply_names(vec![seg("Speaker 1"), seg("Speaker 2")], &names);
        assert_eq!(out[0].speaker_id, "Speaker 1");
        assert_eq!(out[1].speaker_id, "voice:Ana");
        assert_eq!(named(&out[1].speaker_id), Some("Ana"));
        assert_eq!(named("Speaker 2"), None);
    }

    #[test]
    fn only_a_persons_name_teaches() {
        assert!(learnable("Ana"));
        assert!(learnable("Speaker of the house"));
        assert!(!learnable("Speaker 12"));
        assert!(!learnable("You"));
        assert!(!learnable("Me"));
        assert!(!learnable("yo"));
        assert!(!learnable("  "));
    }

    #[test]
    fn a_new_sample_moves_the_memory_by_its_share_of_speech() {
        let (first, s) = blend(None, &[3.0, 4.0], 30.0);
        assert_eq!((first.clone(), s), (vec![0.6, 0.8], 30.0));
        let (mixed, total) = blend(Some((&first, 30.0)), &[1.0, 0.0], 30.0);
        assert_eq!(total, 60.0);
        assert!((mixed[0] - 0.8944).abs() < 1e-3 && (mixed[1] - 0.4472).abs() < 1e-3, "{mixed:?}");
        // Hours behind the memory still let a call move it.
        let (moved, _) = blend(Some((&[1.0, 0.0], 36_000.0)), &[0.0, 1.0], 600.0);
        assert!((moved[0] - moved[1]).abs() < 1e-6, "{moved:?}");
    }

    #[test]
    fn a_person_is_learned_on_the_stream_they_spoke_on_most() {
        let take = |sys: &[(u64, u64)], mic: &[(u64, u64)]| {
            let mut m = BTreeMap::new();
            m.insert("sys".to_string(), sys.to_vec());
            m.insert("mic".to_string(), mic.to_vec());
            (std::path::PathBuf::new(), m)
        };
        // A caller with 22 s of leftovers on the mic over two takes of the call audio.
        let takes = [take(&[(0, 200_000)], &[(0, 12_000)]), take(&[(0, 60_000)], &[(0, 10_000)])];
        assert_eq!(dominant_source(&takes).as_deref(), Some("sys"));
        assert_eq!(dominant_source(&[]), None);
    }

    #[test]
    fn one_mic_split_into_two_close_voices_reads_as_one_person() {
        use crate::diarize::Voiceprint;
        let seg = |id: &str, start: u64, end: u64| Segment { start_ms: start, end_ms: end, speaker_id: id.to_string() };
        let print = |embedding: [f32; 2], seconds: f64| Voiceprint { embedding: embedding.to_vec(), seconds };
        let segments = vec![seg("Speaker 1", 0, 60_000), seg("Speaker 2", 60_000, 80_000)];
        // 0.9 and 0.435 is a cosine of about 0.9 — the same person, split.
        let prints: Voiceprints = [
            ("Speaker 1".to_string(), print([1.0, 0.0], 60.0)),
            ("Speaker 2".to_string(), print([0.9, 0.435], 20.0)),
        ]
        .into_iter()
        .collect();
        let similarity = mic_voice_similarity(&segments, &prints).expect("two voices");
        assert!(similarity > MIC_ONE_VOICE_SIMILARITY, "{similarity}");
    }

    #[test]
    fn two_people_on_one_mic_stay_apart() {
        use crate::diarize::Voiceprint;
        let segments = vec![
            Segment { start_ms: 0, end_ms: 60_000, speaker_id: "Speaker 1".to_string() },
            Segment { start_ms: 60_000, end_ms: 80_000, speaker_id: "Speaker 2".to_string() },
        ];
        let prints: Voiceprints = [
            ("Speaker 1".to_string(), Voiceprint { embedding: vec![1.0, 0.0], seconds: 60.0 }),
            ("Speaker 2".to_string(), Voiceprint { embedding: vec![0.0, 1.0], seconds: 20.0 }),
        ]
        .into_iter()
        .collect();
        let similarity = mic_voice_similarity(&segments, &prints).expect("two voices");
        assert!(similarity < MIC_ONE_VOICE_SIMILARITY, "{similarity}");
    }

    #[test]
    fn a_missing_fingerprint_never_collapses_the_mic() {
        use crate::diarize::Voiceprint;
        let segments = vec![
            Segment { start_ms: 0, end_ms: 60_000, speaker_id: "Speaker 1".to_string() },
            Segment { start_ms: 60_000, end_ms: 80_000, speaker_id: "Speaker 2".to_string() },
        ];
        let prints: Voiceprints = [(
            "Speaker 1".to_string(),
            Voiceprint { embedding: vec![1.0, 0.0], seconds: 60.0 },
        )]
        .into_iter()
        .collect();
        assert_eq!(mic_voice_similarity(&segments, &prints), None);
    }

    #[test]
    fn the_turns_to_learn_from_are_read_per_stream() {
        let timeline = r#"{"start_ms":0,"end_ms":4000,"label":"Ana","source":"sys","text":"a"}
{"start_ms":4000,"end_ms":6000,"label":"You","source":"mic","text":"b"}
{"start_ms":6000,"end_ms":9000,"label":"Ana","source":"sys","text":"c"}
{"start_ms":9000,"end_ms":9000,"label":"Ana","source":"mic","text":"d"}
not json"#;
        let spans = spans_by_source(timeline, "Ana");
        assert_eq!(spans.get("sys"), Some(&vec![(0, 4000), (6000, 9000)]));
        assert_eq!(spans.get("mic"), None, "an empty turn has nothing to hear");
    }
}
