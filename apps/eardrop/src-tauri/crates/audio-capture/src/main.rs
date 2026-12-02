//! Linux capture sidecar for Eardrop.
//!
//! Speaks the same JSON-lines protocol as the macOS Swift sidecar: `chunk`,
//! `full_recording`, `heartbeat`, `paused`, `resumed`, `error`, `stopped` on
//! stdout, plus `status` / `request-microphone` / `request-screen` one-shots.
//! Two sources are captured with `parec`: the default input (mic) and the
//! default sink's monitor (sys). `--import <file>` replays a recording instead.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const RATE: u32 = 16_000;
const CHUNK_MIN_FRAMES: u64 = RATE as u64; // 1 s
const CHUNK_MAX_FRAMES: u64 = 15 * RATE as u64;
const VAD_SILENCE_FRAMES: u64 = (RATE as u64) / 2; // 500 ms
const CHUNK_SILENCE_PEAK: f32 = 0.005;
const VAD_FRAME_PEAK: f32 = 0.008;
/// A buffer is voice when its peak also clears the background by ~10 dB. A
/// desktop mic's noise floor often sits above `VAD_FRAME_PEAK`, and then no
/// pause was ever seen: every chunk ran to the 15 s max before the live
/// transcript got a word.
const VAD_FLOOR_MARGIN: f32 = 3.0;
/// The background is the quietest buffer of this window. Speech dips between
/// words many times inside it, so a talker can't raise the floor.
const VAD_FLOOR_WINDOW_FRAMES: u64 = 3 * RATE as u64;
/// A chunk with less voice than this holds only background noise and clicks:
/// not worth a Whisper call, which can hallucinate words into it.
const CHUNK_MIN_VOICE_FRAMES: u64 = RATE as u64 / 25; // 40 ms

static STOP: AtomicBool = AtomicBool::new(false);
static PAUSE: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

extern "C" fn on_pause(_: libc::c_int) {
    PAUSE.store(true, Ordering::SeqCst);
}

extern "C" fn on_resume(_: libc::c_int) {
    PAUSE.store(false, Ordering::SeqCst);
}

fn install_signals() {
    unsafe {
        libc::signal(libc::SIGTERM, on_stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGUSR1, on_pause as *const () as libc::sighandler_t);
        libc::signal(libc::SIGUSR2, on_resume as *const () as libc::sighandler_t);
    }
}

fn emit(value: serde_json::Value) {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let lock = LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

fn emit_error(message: impl AsRef<str>) {
    let message = message.as_ref();
    eprintln!("eardrop-error: {message}");
    emit(serde_json::json!({"event": "error", "message": message}));
}

#[derive(Default)]
struct Stats {
    mic_frames: AtomicU64,
    sys_frames: AtomicU64,
    chunks: AtomicU64,
    mic_peak: AtomicU32,
    sys_peak: AtomicU32,
}

impl Stats {
    fn frames(&self, source: &str) -> &AtomicU64 {
        match source {
            "mic" => &self.mic_frames,
            _ => &self.sys_frames,
        }
    }

    fn peak(&self, source: &str) -> &AtomicU32 {
        match source {
            "mic" => &self.mic_peak,
            _ => &self.sys_peak,
        }
    }
}

struct ChunkWriter {
    source: &'static str,
    dir: PathBuf,
    index: u32,
    file: Option<hound::WavWriter<BufWriter<File>>>,
    path: Option<PathBuf>,
    written: u64,
    peak: f32,
    silent_run: u64,
    voiced: u64,
    floor: NoiseFloor,
    total_frames: u64,
    chunk_start: u64,
    stats: Arc<Stats>,
}

impl ChunkWriter {
    fn new(source: &'static str, dir: &Path, stats: Arc<Stats>) -> Self {
        Self {
            source,
            dir: dir.to_path_buf(),
            index: 0,
            file: None,
            path: None,
            written: 0,
            peak: 0.0,
            silent_run: 0,
            voiced: 0,
            floor: NoiseFloor::default(),
            total_frames: 0,
            chunk_start: 0,
            stats,
        }
    }

    fn open_next(&mut self) -> Result<(), String> {
        self.index += 1;
        let path = self
            .dir
            .join(format!("{}-chunk-{:04}.wav", self.source, self.index));
        let writer = hound::WavWriter::create(&path, spec())
            .map_err(|e| format!("create {}: {e}", path.display()))?;
        self.file = Some(writer);
        self.path = Some(path);
        self.written = 0;
        self.chunk_start = self.total_frames;
        Ok(())
    }

    fn write(&mut self, samples: &[i16]) -> Result<(), String> {
        if self.file.is_none() {
            self.open_next()?;
        }
        let peak = samples
            .iter()
            .map(|s| s.unsigned_abs() as f32 / 32768.0)
            .fold(0.0, f32::max);
        if let Some(file) = self.file.as_mut() {
            for sample in samples {
                file.write_sample(*sample)
                    .map_err(|e| format!("write chunk: {e}"))?;
            }
        }
        self.written += samples.len() as u64;
        self.total_frames += samples.len() as u64;
        self.stats
            .frames(self.source)
            .store(self.total_frames, Ordering::Relaxed);
        self.stats
            .peak(self.source)
            .fetch_max(peak.to_bits(), Ordering::Relaxed);
        if peak > self.peak {
            self.peak = peak;
        }
        let floor = self.floor.push(peak, samples.len() as u64);
        if is_voice(peak, floor) {
            self.silent_run = 0;
            self.voiced += samples.len() as u64;
        } else {
            self.silent_run += samples.len() as u64;
        }
        let vad_rotate = self.written >= CHUNK_MIN_FRAMES && self.silent_run >= VAD_SILENCE_FRAMES;
        if self.written >= CHUNK_MAX_FRAMES || vad_rotate {
            self.rotate()?;
        }
        Ok(())
    }

    fn rotate(&mut self) -> Result<(), String> {
        let Some(path) = self.path.take() else {
            return Ok(());
        };
        if let Some(file) = self.file.take() {
            file.finalize().map_err(|e| format!("close chunk: {e}"))?;
        }
        if self.peak >= CHUNK_SILENCE_PEAK && self.voiced >= CHUNK_MIN_VOICE_FRAMES {
            self.stats.chunks.fetch_add(1, Ordering::Relaxed);
            emit(serde_json::json!({
                "event": "chunk",
                "source": self.source,
                "path": path,
                "start_ms": self.chunk_start * 1000 / RATE as u64,
            }));
        } else {
            let _ = std::fs::remove_file(&path);
        }
        self.peak = 0.0;
        self.silent_run = 0;
        self.voiced = 0;
        self.open_next()
    }

    fn close(&mut self) {
        let _ = self.rotate();
        if let Some(file) = self.file.take() {
            let _ = file.finalize();
        }
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[derive(Default)]
struct NoiseFloor {
    recent: VecDeque<(f32, u64)>,
    frames: u64,
}

impl NoiseFloor {
    /// Adds one buffer's peak and returns the floor over the window.
    fn push(&mut self, peak: f32, frames: u64) -> f32 {
        self.recent.push_back((peak, frames));
        self.frames += frames;
        while let Some(&(_, oldest)) = self.recent.front() {
            if self.frames - oldest < VAD_FLOOR_WINDOW_FRAMES {
                break;
            }
            self.recent.pop_front();
            self.frames -= oldest;
        }
        self.recent.iter().map(|(p, _)| *p).fold(f32::MAX, f32::min)
    }
}

fn is_voice(peak: f32, floor: f32) -> bool {
    peak >= VAD_FRAME_PEAK.max(floor * VAD_FLOOR_MARGIN)
}

struct FullWriter {
    source: &'static str,
    dir: PathBuf,
    file: Option<hound::WavWriter<BufWriter<File>>>,
    path: Option<PathBuf>,
    written: u64,
}

impl FullWriter {
    fn new(source: &'static str, dir: &Path) -> Self {
        Self {
            source,
            dir: dir.to_path_buf(),
            file: None,
            path: None,
            written: 0,
        }
    }

    fn write(&mut self, samples: &[i16]) -> Result<(), String> {
        if self.file.is_none() {
            let path = self.dir.join(format!("{}-full.wav", self.source));
            let writer = hound::WavWriter::create(&path, spec())
                .map_err(|e| format!("create {}: {e}", path.display()))?;
            self.file = Some(writer);
            self.path = Some(path);
        }
        if let Some(file) = self.file.as_mut() {
            for sample in samples {
                file.write_sample(*sample)
                    .map_err(|e| format!("write full: {e}"))?;
            }
        }
        self.written += samples.len() as u64;
        Ok(())
    }

    fn close(&mut self) {
        let Some(path) = self.path.take() else {
            return;
        };
        if let Some(file) = self.file.take() {
            let _ = file.finalize();
        }
        if self.written == 0 {
            let _ = std::fs::remove_file(path);
            return;
        }
        emit(serde_json::json!({
            "event": "full_recording",
            "source": self.source,
            "path": path,
            "duration_ms": self.written * 1000 / RATE as u64,
        }));
    }
}

/// The client name this sidecar's `parec` streams carry.
const CLIENT_NAME: &str = "Eardrop";

/// Captures that are never a meeting, by application name or binary: our own
/// streams, plain recorders (`parec` is `pacat` on disk), and mixers that
/// meter the microphone.
const NOT_A_MEETING: &[&str] = &[CLIENT_NAME, "parec", "pacat", "pw-record", "pw-cat", "pavucontrol", "pwvucontrol"];

/// The apps recording from a microphone now, as `[{"id", "name"}]`, for
/// meeting detection. A capture of a sink's monitor (a visualizer, our own
/// system stream) is not a microphone, and PipeWire's own streams (loopbacks,
/// noise-suppression filters) carry no application.
fn mic_apps() -> Vec<serde_json::Value> {
    let list = |what: &str| -> Vec<serde_json::Value> {
        std::process::Command::new("pactl")
            .args(["-f", "json", "list", what])
            .output()
            .ok()
            .and_then(|out| serde_json::from_slice::<serde_json::Value>(&out.stdout).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    };
    let monitors: Vec<u64> = list("sources")
        .iter()
        .filter(|s| s["properties"]["device.class"] == "monitor")
        .filter_map(|s| s["index"].as_u64())
        .collect();
    mic_captures(&list("source-outputs"), &monitors)
}

fn mic_captures(outputs: &[serde_json::Value], monitors: &[u64]) -> Vec<serde_json::Value> {
    outputs
        .iter()
        .filter(|o| !o["source"].as_u64().is_some_and(|i| monitors.contains(&i)))
        .filter_map(|o| {
            let p = &o["properties"];
            let id = p["application.process.binary"].as_str().unwrap_or_default();
            let name = p["application.name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
            (!name.is_empty() && !NOT_A_MEETING.contains(&id) && !NOT_A_MEETING.contains(&name))
                .then(|| serde_json::json!({ "id": id, "name": name }))
        })
        .collect()
}

fn spec() -> hound::WavSpec {
    hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    }
}

fn default_sink_monitor() -> String {
    let sink = std::process::Command::new("pactl")
        .arg("get-default-sink")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|name| !name.is_empty());
    match sink {
        Some(sink) => format!("{sink}.monitor"),
        None => "@DEFAULT_MONITOR@".to_string(),
    }
}

fn spawn_parec(device: &str) -> std::io::Result<std::process::Child> {
    std::process::Command::new("parec")
        .args([
            "--raw",
            "--format=s16le",
            "--rate=16000",
            "--channels=1",
            "--latency-msec=20",
            &format!("--client-name={CLIENT_NAME}"),
            "--device",
            device,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
}

struct Capture {
    source: &'static str,
    device: String,
    dir: PathBuf,
    stats: Arc<Stats>,
}

impl Capture {
    fn run(self) {
        let mut chunk = ChunkWriter::new(self.source, &self.dir, self.stats.clone());
        let mut full = FullWriter::new(self.source, &self.dir);
        let mut buf = vec![0u8; 3200]; // 100 ms of s16 mono
        let mut announced_failure = false;

        'outer: loop {
            if STOP.load(Ordering::SeqCst) {
                break;
            }
            while PAUSE.load(Ordering::SeqCst) && !STOP.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(50));
            }
            if STOP.load(Ordering::SeqCst) {
                break;
            }
            let mut child = match spawn_parec(&self.device) {
                Ok(child) => child,
                Err(e) => {
                    if !announced_failure {
                        emit_error(format!("{} capture: {e}", self.source));
                        announced_failure = true;
                    }
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }
            };
            announced_failure = false;
            let mut stdout = child.stdout.take().expect("piped stdout");
            if let Some(mut stderr) = child.stderr.take() {
                thread::spawn(move || {
                    let mut sink = [0u8; 1024];
                    while stderr.read(&mut sink).unwrap_or(0) > 0 {}
                });
            }
            loop {
                if STOP.load(Ordering::SeqCst) || PAUSE.load(Ordering::SeqCst) {
                    break;
                }
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let samples: Vec<i16> = buf[..n]
                            .chunks_exact(2)
                            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                            .collect();
                        if samples.is_empty() {
                            continue;
                        }
                        if let Err(e) = chunk.write(&samples) {
                            emit_error(format!("{} chunk: {e}", self.source));
                        }
                        if let Err(e) = full.write(&samples) {
                            emit_error(format!("{} full: {e}", self.source));
                        }
                    }
                    Err(e) => {
                        emit_error(format!("{} read: {e}", self.source));
                        break 'outer;
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            if !STOP.load(Ordering::SeqCst) && !PAUSE.load(Ordering::SeqCst) {
                // parec died on its own (device change, server restart): try again.
                thread::sleep(Duration::from_millis(500));
            }
        }

        chunk.close();
        full.close();
    }
}

/// What an import feeds the writers at a time: 20 ms, the reads `parec`
/// delivers, so an imported file's pauses are found as a live capture's are.
const IMPORT_BLOCK: usize = RATE as usize / 50;

/// `--import <file> --out <dir>`: replays a recording through the mic stream's
/// writers, emitting the same `chunk` and `full_recording` events a capture
/// does. The app uses it to transcribe a kept take again and to import a file.
struct Import {
    chunk: ChunkWriter,
    full: FullWriter,
    pending: Vec<i16>,
}

impl Import {
    fn new(out: &Path) -> Self {
        Self {
            chunk: ChunkWriter::new("mic", out, Arc::new(Stats::default())),
            full: FullWriter::new("mic", out),
            pending: Vec::with_capacity(IMPORT_BLOCK),
        }
    }

    fn push(&mut self, sample: i16) -> Result<(), String> {
        self.pending.push(sample);
        if self.pending.len() == IMPORT_BLOCK {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        if !self.pending.is_empty() {
            self.chunk.write(&self.pending)?;
            self.full.write(&self.pending)?;
            self.pending.clear();
        }
        Ok(())
    }

    /// Eardrop's own 16 kHz mono WAVs are read as they are; anything else is
    /// decoded to that by ffmpeg. What was read before an error is kept, as the
    /// macOS sidecar keeps it.
    fn run(mut self, file: &Path) -> Result<(), String> {
        let read = match hound::WavReader::open(file) {
            Ok(wav) if wav.spec() == spec() => self.read_wav(wav),
            _ => self.decode_with_ffmpeg(file),
        };
        let flushed = self.flush();
        self.chunk.close();
        self.full.close();
        read.and(flushed)
    }

    fn read_wav(&mut self, mut wav: hound::WavReader<std::io::BufReader<File>>) -> Result<(), String> {
        for sample in wav.samples::<i16>() {
            self.push(sample.map_err(|e| format!("import read: {e}"))?)?;
        }
        Ok(())
    }

    fn decode_with_ffmpeg(&mut self, file: &Path) -> Result<(), String> {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut child = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(file)
            .args(["-f", "s16le", "-ac", "1", "-ar", "16000", "-"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => format!("importing {name} needs ffmpeg, which isn't installed"),
                _ => format!("ffmpeg: {e}"),
            })?;
        let mut stderr = child.stderr.take().expect("piped stderr");
        let complaint = thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        let mut stdout = child.stdout.take().expect("piped stdout");
        let mut bytes = vec![0u8; 64 * 1024];
        let mut odd: Option<u8> = None;
        let mut read = Ok(());
        loop {
            let n = match stdout.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    read = Err(format!("ffmpeg read: {e}"));
                    break;
                }
            };
            let mut rest = &bytes[..n];
            if let Some(low) = odd.take() {
                self.push(i16::from_le_bytes([low, rest[0]]))?;
                rest = &rest[1..];
            }
            let mut pairs = rest.chunks_exact(2);
            for pair in &mut pairs {
                self.push(i16::from_le_bytes([pair[0], pair[1]]))?;
            }
            odd = pairs.remainder().first().copied();
        }
        let status = child.wait().map_err(|e| format!("ffmpeg: {e}"))?;
        let complaint = complaint.join().unwrap_or_default();
        if !status.success() {
            return Err(format!("ffmpeg could not decode {name}: {}", complaint.trim()));
        }
        read
    }
}

fn out_dir(args: &[String]) -> Result<PathBuf, String> {
    let out = args
        .iter()
        .position(|arg| arg == "--out")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&out).map_err(|e| format!("create {}: {e}", out.display()))?;
    Ok(out)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("status") => {
            emit(serde_json::json!({"microphone": "granted", "screen": "granted"}));
            return;
        }
        Some("request-microphone") => {
            emit(serde_json::json!({"microphone": "granted"}));
            return;
        }
        Some("request-screen") => {
            emit(serde_json::json!({"screen": "granted"}));
            return;
        }
        Some("mic-apps") => {
            emit(serde_json::json!({ "apps": mic_apps() }));
            return;
        }
        Some("--import") => {
            let imported = match args.get(2) {
                Some(file) => out_dir(&args).and_then(|out| Import::new(&out).run(Path::new(file))),
                None => Err("--import needs a file".into()),
            };
            if let Err(e) = &imported {
                emit_error(e);
            }
            emit(serde_json::json!({"event": "stopped"}));
            std::process::exit(if imported.is_ok() { 0 } else { 1 });
        }
        _ => {}
    }

    let out = match out_dir(&args) {
        Ok(out) => out,
        Err(e) => {
            emit_error(e);
            return;
        }
    };

    install_signals();
    // An orphan is adopted by the nearest subreaper (systemd --user), not
    // always PID 1, so watch for any change of parent.
    let parent = unsafe { libc::getppid() };
    let stats = Arc::new(Stats::default());
    let mic_device = std::env::var("HUM_AUDIO_MIC").unwrap_or_else(|_| "@DEFAULT_SOURCE@".into());
    let sys_device = std::env::var("HUM_AUDIO_SYS").unwrap_or_else(|_| default_sink_monitor());

    let mic = Capture {
        source: "mic",
        device: mic_device,
        dir: out.clone(),
        stats: stats.clone(),
    };
    let sys = Capture {
        source: "sys",
        device: sys_device,
        dir: out.clone(),
        stats: stats.clone(),
    };
    let mic_handle = thread::spawn(move || mic.run());
    let sys_handle = thread::spawn(move || sys.run());

    let mut was_paused = false;
    let mut last_heartbeat = Instant::now();
    let mut last_parent_check = Instant::now();
    let start = Instant::now();
    while !STOP.load(Ordering::SeqCst) {
        let paused = PAUSE.load(Ordering::SeqCst);
        if paused != was_paused {
            was_paused = paused;
            emit(serde_json::json!({"event": if paused { "paused" } else { "resumed" }}));
        }
        if last_heartbeat.elapsed() >= Duration::from_secs(2) {
            last_heartbeat = Instant::now();
            let mic_peak = f32::from_bits(stats.mic_peak.swap(0, Ordering::Relaxed));
            let sys_peak = f32::from_bits(stats.sys_peak.swap(0, Ordering::Relaxed));
            emit(serde_json::json!({
                "event": "heartbeat",
                "mic_frames": stats.mic_frames.load(Ordering::Relaxed),
                "sys_frames": stats.sys_frames.load(Ordering::Relaxed),
                "chunks": stats.chunks.load(Ordering::Relaxed),
                "mic_peak": mic_peak,
                "sys_peak": sys_peak,
            }));
        }
        if last_parent_check.elapsed() >= Duration::from_secs(2) {
            last_parent_check = Instant::now();
            if unsafe { libc::getppid() } != parent {
                STOP.store(true, Ordering::SeqCst);
            }
        }
        if start.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(20));
        } else {
            thread::sleep(Duration::from_millis(100));
        }
    }

    let _ = mic_handle.join();
    let _ = sys_handle.join();
    emit(serde_json::json!({"event": "stopped"}));
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUF: u64 = RATE as u64 / 50; // 20 ms, what parec delivers

    /// Feeds 20 ms buffers and returns the longest run of silence, in ms.
    fn longest_silence(floor: &mut NoiseFloor, peaks: impl IntoIterator<Item = f32>) -> u64 {
        let (mut run, mut longest) = (0, 0);
        for peak in peaks {
            let f = floor.push(peak, BUF);
            run = if is_voice(peak, f) { 0 } else { run + 20 };
            longest = longest.max(run);
        }
        longest
    }

    fn steady(peak: f32, ms: usize) -> Vec<f32> {
        vec![peak; ms / 20]
    }

    /// Five seconds of talk: 180 ms syllables at 0.3 with 20 ms dips between them.
    fn talk() -> Vec<f32> {
        (0..250).map(|i| if i % 10 == 9 { 0.03 } else { 0.3 }).collect()
    }

    #[test]
    fn pauses_over_a_hissing_mic_are_found() {
        let mut floor = NoiseFloor::default();
        // Hiss at 0.02 peak sits above the fixed 0.008 threshold, which used
        // to read every pause as voice.
        assert_eq!(longest_silence(&mut floor, steady(0.02, 2000)), 2000, "steady hiss is silence");
        assert_eq!(longest_silence(&mut floor, talk()), 20, "talk never pauses 500 ms");
        assert_eq!(longest_silence(&mut floor, steady(0.02, 600)), 600, "the pause after it is found");
    }

    #[test]
    fn a_call_on_the_mic_is_a_meeting_but_monitors_filters_and_our_parec_are_not() {
        let capture = |source: u64, props: serde_json::Value| serde_json::json!({ "source": source, "properties": props });
        let outputs = [
            capture(48, serde_json::json!({ "application.name": "cava", "application.process.binary": "cava" })),
            capture(49, serde_json::json!({ "node.name": "input.filter-chain-noise-suppression", "node.virtual": "true" })),
            capture(49, serde_json::json!({ "application.name": "Eardrop", "application.process.binary": "pacat" })),
            capture(49, serde_json::json!({ "application.name": "parec", "application.process.binary": "pacat" })),
            capture(49, serde_json::json!({ "application.name": "Google Chrome", "application.process.binary": "chrome" })),
        ];
        assert_eq!(
            mic_captures(&outputs, &[48]),
            vec![serde_json::json!({ "id": "chrome", "name": "Google Chrome" })]
        );
    }

    #[test]
    fn a_clean_stream_keeps_the_fixed_threshold() {
        let mut floor = NoiseFloor::default();
        assert_eq!(longest_silence(&mut floor, steady(0.0, 1000)), 1000, "digital silence");
        assert_eq!(longest_silence(&mut floor, steady(0.01, 200)), 0, "a quiet voice over it");
    }
}
