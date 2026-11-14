//! Linux capture sidecar for Humla.
//!
//! Speaks the same JSON-lines protocol as the macOS Swift sidecar: `chunk`,
//! `full_recording`, `heartbeat`, `paused`, `resumed`, `error`, `stopped` on
//! stdout, plus `status` / `request-microphone` / `request-screen` one-shots.
//! Two sources are captured with `parec`: the default input (mic) and the
//! default sink's monitor (sys).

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
    eprintln!("humla-error: {message}");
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
        if peak < VAD_FRAME_PEAK {
            self.silent_run += samples.len() as u64;
        } else {
            self.silent_run = 0;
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
        if self.peak >= CHUNK_SILENCE_PEAK {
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
        Some("--import") => {
            emit_error("audio import is not implemented on Linux yet");
            emit(serde_json::json!({"event": "stopped"}));
            std::process::exit(1);
        }
        _ => {}
    }

    let out = args
        .iter()
        .position(|arg| arg == "--out")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    if let Err(e) = std::fs::create_dir_all(&out) {
        emit_error(format!("create {}: {e}", out.display()));
        return;
    }

    install_signals();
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
            if unsafe { libc::getppid() } == 1 {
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
