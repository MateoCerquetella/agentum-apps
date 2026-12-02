//! Path + filesystem commands for per-note assets (audio, diagnostics,
//! playback). Pure path resolution + directory listing over the app's
//! data directory, surfaced to the frontend via `commands::*`
//! (re-exported from the parent module).

use super::err;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn app_data_dir(app: AppHandle) -> Result<String, String> {
    let path = app.path().app_data_dir().map_err(err)?;
    path.to_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "non-utf8 path".to_string())
}

/// CPU architecture of the running process (`std::env::consts::ARCH`,
/// e.g. "aarch64" or "x86_64"). The onboarding Transcription step reads
/// this to flip the "recommended" badge from on-device to cloud on Intel
/// Macs, where local Whisper inference is markedly slower.
#[tauri::command]
pub fn system_arch() -> String {
    std::env::consts::ARCH.to_string()
}

/// Whether the window can play a recording. WebKitGTK plays through
/// GStreamer, and when `playbin`, `autoaudiosink` or `wavparse` is missing the
/// web process aborts as soon as an `<audio>` element loads a file, so on
/// Linux the player is only drawn once their plugins are installed.
#[tauri::command]
pub fn playback_supported() -> bool {
    #[cfg(target_os = "linux")]
    return gst_plugins_present(&gst_plugin_dirs(), &["playback", "autodetect", "wavparse"]);
    #[cfg(not(target_os = "linux"))]
    true
}

/// GStreamer's plugin directories: its environment overrides, then the usual
/// distribution paths.
#[cfg(target_os = "linux")]
fn gst_plugin_dirs() -> Vec<std::path::PathBuf> {
    let from_env = ["GST_PLUGIN_SYSTEM_PATH_1_0", "GST_PLUGIN_SYSTEM_PATH", "GST_PLUGIN_PATH_1_0", "GST_PLUGIN_PATH"]
        .into_iter()
        .filter_map(std::env::var_os)
        .flat_map(|v| std::env::split_paths(&v).collect::<Vec<_>>());
    let usual = [
        "/usr/lib/gstreamer-1.0",
        "/usr/lib64/gstreamer-1.0",
        "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
        "/usr/lib/aarch64-linux-gnu/gstreamer-1.0",
        "/usr/local/lib/gstreamer-1.0",
    ]
    .into_iter()
    .map(std::path::PathBuf::from);
    from_env.chain(usual).collect()
}

#[cfg(target_os = "linux")]
fn gst_plugins_present(dirs: &[std::path::PathBuf], plugins: &[&str]) -> bool {
    plugins
        .iter()
        .all(|p| dirs.iter().any(|d| d.join(format!("libgst{p}.so")).exists()))
}

/// Path to the per-note diagnostics directory. Always returns a valid
/// path (whether or not files actually exist there yet); the frontend
/// uses it to open the directory in Finder so the user can inspect the
/// JSON dumps directly.
#[tauri::command]
pub fn note_diagnostics_dir(app: AppHandle, note_id: String) -> Result<String, String> {
    let path = app
        .path()
        .app_data_dir()
        .map_err(err)?
        .join("diagnostics")
        .join(&note_id);
    path.to_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "non-utf8 path".to_string())
}

/// Path to the per-note retained-audio directory. The directory only
/// exists when `keep_audio` was on at recording time; the frontend
/// checks via `note_audio_files` first before offering the open
/// affordance.
#[tauri::command]
pub fn note_audio_dir(app: AppHandle, note_id: String) -> Result<String, String> {
    let path = app
        .path()
        .app_data_dir()
        .map_err(err)?
        .join("recordings")
        .join(&note_id);
    path.to_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "non-utf8 path".to_string())
}

/// Lists which retained audio files exist for a note. Empty vec when
/// keep_audio was off at recording time, or after a manual cleanup.
#[tauri::command]
pub fn note_audio_files(app: AppHandle, note_id: String) -> Result<Vec<String>, String> {
    // Retained audio now lives inside per-session subdirs (or flat for legacy
    // notes), as WAV or compressed (kept_audio.rs). Scan every resolved session
    // dir so the "Audio" Finder affordance and Re-diarize still light up when
    // any take kept its source audio.
    let app_dir = app.path().app_data_dir().map_err(err)?;
    let recordings = crate::sessions::recordings_dir(&app_dir, &note_id);
    let mut out = std::collections::BTreeSet::<String>::new();
    for (_, dir) in crate::sessions::resolve_sessions(&recordings) {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if !crate::kept_audio::is_audio_file(&entry.path()) {
                    continue;
                }
                if let Some(name) = entry.file_name().to_str() {
                    out.insert(name.to_string());
                }
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// Open a local path (file or directory) in Finder via macOS's `open`
/// command. The shell plugin's frontend `open()` is scoped to a few
/// allowed HTTPS URLs by default; opening arbitrary user-data paths
/// from the renderer is rejected silently. We bypass that by invoking
/// the system `open` directly from the backend, matching the pattern
/// used by `permissions_open_settings`.
///
/// Constrained to paths under the app's data directory: a compromised
/// renderer otherwise gets a generic file/URL opener via macOS `open`,
/// which can hand off to arbitrary URL schemes. Both real callers
/// (`note_diagnostics_dir`, `note_audio_dir`) live under app_data_dir,
/// so the constraint costs nothing at the seams.
#[tauri::command]
pub fn open_in_finder(app: AppHandle, path: String) -> Result<(), String> {
    let app_dir = app.path().app_data_dir().map_err(err)?;
    let app_dir_canon = std::fs::canonicalize(&app_dir).map_err(err)?;
    // canonicalize() fails with a cryptic raw io error ("No such file or
    // directory (os error 2)") if the path is gone — which can happen in the
    // TOCTOU window between the frontend listing the folder and the user
    // clicking (e.g. a cleanup removed it). Surface a clear message instead.
    if !std::path::Path::new(&path).exists() {
        return Err("folder no longer exists".into());
    }
    let requested = std::fs::canonicalize(&path).map_err(err)?;
    if !requested.starts_with(&app_dir_canon) {
        return Err("path outside app data dir".into());
    }
    std::process::Command::new("open")
        .arg(&requested)
        .spawn()
        .map_err(|e| format!("open: {e}"))?;
    Ok(())
}

/// Path to the per-note playback mix if it exists. The frontend
/// converts this to a `tauri://` URL via `convertFileSrc` and feeds it
/// to an `<audio>` element. Always present for recordings made on
/// builds that include the playback feature; missing for older notes.
/// A mix stored as Opus comes back as its decoded copy in the cache
/// (`super::playable_path`).
#[tauri::command]
pub async fn note_playback_path(app: AppHandle, note_id: String) -> Result<Option<String>, String> {
    // Back-compat single-file resolver: the latest session's mix
    // (falling back to the flat legacy path for pre-#16 notes). The
    // session-aware player prefers `note_session_playback_path`.
    let app_dir = app.path().app_data_dir().map_err(err)?;
    let recordings = crate::sessions::recordings_dir(&app_dir, &note_id);
    let dir = crate::sessions::latest_session_dir(&recordings);
    super::playable_path(&app, crate::kept_audio::find(&dir, "playback")).await
}

/// What a "delete stored audio for existing notes" sweep would remove (#24):
/// how many notes hold audio, how many files, and the total bytes. Drives the
/// inline confirm in Settings → Recording, which has to be specific — the
/// deletion is irreversible.
#[tauri::command]
pub fn stored_audio_stats(app: AppHandle) -> Result<crate::sessions::StoredAudioTotals, String> {
    let app_dir = app.path().app_data_dir().map_err(err)?;
    Ok(crate::sessions::stored_audio_totals(
        &crate::sessions::recordings_root(&app_dir),
    ))
}

/// Delete every note's stored audio (#24), keeping transcripts, timelines and
/// chunk timings. Returns the number of files removed.
///
/// Turning `keep_audio` off is going-forward only, so this is the explicit
/// action for audio already on disk. Each affected note is pinged to the sync
/// observer: in a workspace the removal has to replicate, or the next open
/// would pull the audio straight back down from the server.
#[tauri::command]
pub fn delete_stored_audio(app: AppHandle) -> Result<usize, String> {
    let app_dir = app.path().app_data_dir().map_err(err)?;
    let root = crate::sessions::recordings_root(&app_dir);
    let totals = crate::sessions::stored_audio_totals(&root);
    let mut removed = 0;
    for note_id in &totals.note_ids {
        let n = crate::sessions::delete_stored_audio(&root.join(note_id));
        if n > 0 {
            removed += n;
            super::note_changed_for_sync(&app, note_id);
        }
    }
    // The player's decoded copies are recordings too.
    if let Ok(cache) = super::playable_cache_dir(&app) {
        crate::kept_audio::clear_playable(&cache);
    }
    Ok(removed)
}

/// Lists which diagnostic dumps exist for a note (e.g. ["community1-mic.json",
/// "nemotron3-sys.json"]). Empty vec when no diarize has run yet.
#[tauri::command]
pub fn note_diagnostics_files(app: AppHandle, note_id: String) -> Result<Vec<String>, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(err)?
        .join("diagnostics")
        .join(&note_id);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.ends_with(".json") {
                    out.push(name.to_string());
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::gst_plugins_present;

    #[test]
    fn playback_needs_every_plugin_in_some_directory() {
        let base = tempfile::tempdir().unwrap();
        let good = tempfile::tempdir().unwrap();
        std::fs::write(base.path().join("libgstplayback.so"), b"").unwrap();
        std::fs::write(good.path().join("libgstautodetect.so"), b"").unwrap();
        let dirs = [base.path().to_path_buf(), good.path().to_path_buf()];
        let needed = ["playback", "autodetect", "wavparse"];
        assert!(!gst_plugins_present(&dirs, &needed), "wavparse is missing");
        std::fs::write(good.path().join("libgstwavparse.so"), b"").unwrap();
        assert!(gst_plugins_present(&dirs, &needed));
    }
}
