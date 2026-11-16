//! Linux speaker-diarize sidecar for Eardrop.
//!
//! Same CLI and JSON contract as the macOS Swift sidecar: one WAV in, one
//! array of {start_ms, end_ms, speaker_id} on stdout, plus status / download /
//! delete. Linux only so far: `--voices-out <file>` also writes each voice's
//! fingerprint keyed by its speaker_id, and `embed <wav> --spans <file>`
//! fingerprints chosen stretches of a recording, for the voice memory. The ONNX inference itself is sherpa-onnx through a private Python
//! environment, because the crate's C++ build is far heavier than this phase
//! needs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SCRIPT: &str = include_str!("diarize.py");
const SEG_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2";
// WeSpeaker ResNet34, the embedding pyannote's community-1 uses. TitaNet-small
// told voices apart too poorly on real calls (hundreds of speakers an hour).
const EMB_FILE: &str = "wespeaker_en_voxceleb_resnet34_LM.onnx";
const EMB_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/wespeaker_en_voxceleb_resnet34_LM.onnx";

fn base_dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
        })
        .unwrap_or_else(std::env::temp_dir);
    data.join("so.eardrop.app").join("diarization")
}

fn fail(message: impl AsRef<str>) -> ! {
    eprintln!("eardrop-error: {}", message.as_ref());
    std::process::exit(1);
}

fn python(base: &Path) -> PathBuf {
    base.join("venv/bin/python")
}

fn models_ready(base: &Path) -> bool {
    python(base).exists()
        && base
            .join("sherpa-onnx-pyannote-segmentation-3-0/model.onnx")
            .exists()
        && base.join("models").join(EMB_FILE).exists()
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let i = args.iter().position(|arg| arg == name)?;
    args.get(i + 1).map(String::as_str)
}

fn write_script(base: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(base).map_err(|e| format!("create {}: {e}", base.display()))?;
    let path = base.join("diarize.py");
    std::fs::write(&path, SCRIPT).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(path)
}

fn run_status(base: &Path) {
    let ready = models_ready(base);
    let size: u64 = if ready {
        walk_size(base).unwrap_or(0)
    } else {
        0
    };
    let payload = serde_json::json!({
        "downloaded": ready,
        "needsWarmUp": false,
        "sizeBytes": size,
        "path": base,
    });
    println!("{payload}");
}

fn walk_size(path: &Path) -> std::io::Result<u64> {
    let mut total = 0;
    if path.is_file() {
        return Ok(path.metadata()?.len());
    }
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        total += walk_size(&entry.path())?;
    }
    Ok(total)
}

fn download(base: &Path) -> Result<(), String> {
    std::fs::create_dir_all(base.join("models"))
        .map_err(|e| format!("create models dir: {e}"))?;
    if !python(base).exists() {
        let status = Command::new("uv")
            .args(["venv", "--python", "3.12"])
            .arg(base.join("venv"))
            .status()
            .map_err(|e| format!("run uv: {e}"))?;
        if !status.success() {
            return Err("uv venv failed".into());
        }
    }
    let status = Command::new("uv")
        .args(["pip", "install", "--python"])
        .arg(python(base))
        .args(["sherpa-onnx", "numpy"])
        .status()
        .map_err(|e| format!("run uv pip: {e}"))?;
    if !status.success() {
        return Err("installing sherpa-onnx failed".into());
    }

    if !base
        .join("sherpa-onnx-pyannote-segmentation-3-0/model.onnx")
        .exists()
    {
        let tar = base.join("seg.tar.bz2");
        curl(SEG_URL, &tar)?;
        let status = Command::new("tar")
            .args(["xjf"])
            .arg(&tar)
            .arg("-C")
            .arg(base)
            .status()
            .map_err(|e| format!("run tar: {e}"))?;
        let _ = std::fs::remove_file(&tar);
        if !status.success() {
            return Err("extracting the segmentation model failed".into());
        }
    }
    let embedding = base.join("models").join(EMB_FILE);
    if !embedding.exists() {
        curl(EMB_URL, &embedding)?;
    }
    Ok(())
}

fn curl(url: &str, dest: &Path) -> Result<(), String> {
    let status = Command::new("curl")
        .args(["-sSL", "--fail", "-o"])
        .arg(dest)
        .arg(url)
        .status()
        .map_err(|e| format!("run curl: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(dest);
        return Err(format!("download failed: {url}"));
    }
    Ok(())
}

fn diarize(wav: &Path, base: &Path, args: &[String]) -> Result<(), String> {
    if !models_ready(base) {
        return Err("diarization model is not downloaded".into());
    }
    let script = write_script(base)?;
    let mut cmd = Command::new(python(base));
    cmd.arg(script)
        .arg("--wav")
        .arg(wav)
        .arg("--base")
        .arg(base);
    if let Some(n) = flag(args, "--num-speakers") {
        cmd.arg("--num-speakers").arg(n);
    }
    if let Some(t) = flag(args, "--threshold") {
        cmd.arg("--threshold").arg(t);
    }
    let voices_out = flag(args, "--voices-out");
    if let Some(path) = voices_out {
        cmd.arg("--voices-out").arg(path);
    }
    let output = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("spawn diarize: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("diarization failed");
        return Err(detail.to_string());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let turns: Vec<Turn> = serde_json::from_str(stdout.trim())
        .map_err(|e| format!("parse diarization output: {e}"))?;

    let mut ids: BTreeSet<u32> = turns.iter().map(|turn| turn.speaker).collect();
    let names: std::collections::HashMap<u32, String> = std::mem::take(&mut ids)
        .into_iter()
        .enumerate()
        .map(|(index, id)| (id, format!("Speaker {}", index + 1)))
        .collect();
    let segments: Vec<serde_json::Value> = turns
        .iter()
        .map(|turn| {
            serde_json::json!({
                "start_ms": (turn.start * 1000.0).round() as u64,
                "end_ms": (turn.end * 1000.0).round() as u64,
                "speaker_id": names.get(&turn.speaker).cloned().unwrap_or_else(|| "Speaker 1".into()),
            })
        })
        .collect();
    if let Some(path) = voices_out {
        rekey_voices(Path::new(path), &names)?;
    }
    println!("{}", serde_json::Value::Array(segments));
    Ok(())
}

/// The script keys each fingerprint by its own speaker number; the app knows
/// voices by the speaker_id the segments carry.
fn rekey_voices(path: &Path, names: &std::collections::HashMap<u32, String>) -> Result<(), String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("read voices: {e}"))?;
    let by_number: std::collections::HashMap<String, serde_json::Value> =
        serde_json::from_str(&raw).map_err(|e| format!("parse voices: {e}"))?;
    let by_id: serde_json::Map<String, serde_json::Value> = by_number
        .into_iter()
        .filter_map(|(n, voice)| Some((names.get(&n.parse::<u32>().ok()?)?.clone(), voice)))
        .collect();
    std::fs::write(path, serde_json::Value::Object(by_id).to_string()).map_err(|e| format!("write voices: {e}"))
}

/// `embed <wav> --spans <file>`: one fingerprint for the stretches listed in
/// the file ([[start_s, end_s], ...]), printed as {embedding, seconds}, or
/// null when none is long enough to hear.
fn embed(wav: &Path, base: &Path, args: &[String]) -> Result<(), String> {
    if !models_ready(base) {
        return Err("diarization model is not downloaded".into());
    }
    let spans = flag(args, "--spans").ok_or("embed needs --spans <file>")?;
    let script = write_script(base)?;
    let output = Command::new(python(base))
        .arg(script)
        .arg("--wav")
        .arg(wav)
        .arg("--base")
        .arg(base)
        .arg("--embed-spans")
        .arg(spans)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("spawn embed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("embed failed").to_string());
    }
    print!("{}", String::from_utf8_lossy(&output.stdout));
    Ok(())
}

#[derive(serde::Deserialize)]
struct Turn {
    start: f64,
    end: f64,
    speaker: u32,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(command) = args.get(1).map(String::as_str) else {
        eprintln!("usage: speaker-diarize (<wav>|status|download|delete|embed <wav> --spans <file>) [--engine community1|nemotron3] [--num-speakers N] [--threshold T] [--voices-out <file>]");
        std::process::exit(2);
    };
    let base = base_dir();
    let result = match command {
        "status" => {
            run_status(&base);
            Ok(())
        }
        "download" => download(&base),
        "delete" => std::fs::remove_dir_all(&base).map_err(|e| format!("delete: {e}")),
        "embed" => match args.get(2) {
            Some(wav) => embed(Path::new(wav), &base, &args),
            None => Err("embed needs a WAV".into()),
        },
        path => diarize(Path::new(path), &base, &args),
    };
    if let Err(message) = result {
        fail(message);
    }
}
