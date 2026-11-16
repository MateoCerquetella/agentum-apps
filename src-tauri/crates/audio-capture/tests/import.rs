//! `audio-capture --import`, end to end: the events the app reads when it
//! transcribes a kept take again or imports a file.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Two 1.5 s stretches of tone between pauses, as `(seconds, amplitude)`.
const TALK: [(f32, f32); 5] = [(0.5, 0.0), (1.5, 0.3), (1.0, 0.0), (1.5, 0.3), (0.5, 0.0)];

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eardrop-import-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_wav(path: &Path, rate: u32, channels: u16) {
    let spec = hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut wav = hound::WavWriter::create(path, spec).unwrap();
    let mut n = 0u64;
    for (seconds, amplitude) in TALK {
        for _ in 0..(seconds * rate as f32) as u64 {
            let t = n as f32 / rate as f32;
            let sample = (amplitude * (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 32767.0) as i16;
            for _ in 0..channels {
                wav.write_sample(sample).unwrap();
            }
            n += 1;
        }
    }
    wav.finalize().unwrap();
}

/// Runs the sidecar and returns its exit code and the events it printed.
fn import(file: &Path, out: &Path) -> (i32, Vec<serde_json::Value>) {
    let run = Command::new(env!("CARGO_BIN_EXE_audio-capture"))
        .arg("--import")
        .arg(file)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap();
    let events = String::from_utf8(run.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (run.status.code().unwrap_or(-1), events)
}

fn of<'a>(events: &'a [serde_json::Value], kind: &str) -> Vec<&'a serde_json::Value> {
    events.iter().filter(|e| e["event"] == kind).collect()
}

#[test]
fn a_kept_take_comes_back_as_chunks_at_their_own_times() {
    let dir = scratch("native");
    let file = dir.join("sys.wav");
    write_wav(&file, 16_000, 1);
    let (code, events) = import(&file, &dir.join("out"));

    assert_eq!(code, 0, "{events:?}");
    let chunks = of(&events, "chunk");
    let starts: Vec<_> = chunks.iter().map(|c| c["start_ms"].as_u64().unwrap()).collect();
    assert_eq!(starts, vec![0, 2500], "one chunk per stretch of talk, cut in the pause");
    assert!(chunks.iter().all(|c| c["source"] == "mic" && Path::new(c["path"].as_str().unwrap()).exists()));
    let full = of(&events, "full_recording");
    assert_eq!(full.len(), 1);
    assert_eq!(full[0]["duration_ms"], 5000);
    assert_eq!(events.last().unwrap()["event"], "stopped");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_format_is_decoded_by_ffmpeg() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipped: no ffmpeg on PATH");
        return;
    }
    let dir = scratch("ffmpeg");
    let file = dir.join("call.wav");
    write_wav(&file, 44_100, 2);
    let (code, events) = import(&file, &dir.join("out"));

    assert_eq!(code, 0, "{events:?}");
    let starts: Vec<_> = of(&events, "chunk").iter().map(|c| c["start_ms"].as_u64().unwrap()).collect();
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert!((2400..=2600).contains(&starts[1]), "{starts:?}");
    let duration = of(&events, "full_recording")[0]["duration_ms"].as_u64().unwrap();
    assert!((4990..=5010).contains(&duration), "{duration}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_that_cannot_be_read_says_so_and_stops() {
    let dir = scratch("missing");
    let (code, events) = import(&dir.join("gone.m4a"), &dir.join("out"));

    assert_eq!(code, 1);
    assert_eq!(of(&events, "error").len(), 1, "{events:?}");
    assert!(of(&events, "chunk").is_empty());
    assert_eq!(events.last().unwrap()["event"], "stopped");
    let _ = std::fs::remove_dir_all(dir);
}
