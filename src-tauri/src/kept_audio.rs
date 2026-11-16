//! Kept recordings are stored compressed. The mic and the call audio, which
//! speakers, echo removal, voice prints and re-transcribe read back, are FLAC:
//! lossless, so each of those gets exactly the samples the WAV held. The mix
//! the player plays is Opus. An hour of a call keeps about 115 MB where WAV
//! kept 346.
//!
//! Measured on the user's 66-minute call before choosing (minutes 10–30 of the
//! mic and the call audio compressed, decoded back and run through the
//! diarizer, the echo pass and a voice print, against the WAVs). All Opus
//! would keep an hour in 29 MB at 24 kbit/s, but it moved 7–8% of the
//! speech/silence boundaries on both streams, and at 24 and 32 kbit/s the call
//! audio's two voices came back as one. 16 kbit/s kept both, which says how
//! close that call sits to the clustering's edge, not that fewer bits are
//! safer. Voice prints held (0.99 against the WAV's) and the echo lag didn't
//! move. The mix is only ever listened to, so it is Opus at 24 kbit/s.
//!
//! Everything that reads kept audio still gets a WAV: a decoded copy in the
//! temp dir that goes when the reader is done ([`take_wav`]), or for the
//! player one in the cache dir ([`playable`]). Takes recorded before this keep
//! their WAVs, and audio synced from another device arrives as WAV, so every
//! reader takes any of the forms.
//!
//! A take is compressed at the end of its post-stop chain ([`compress_take`]):
//! each WAV is encoded beside itself and decoded again, the FLAC checked to
//! give back every sample exactly and the Opus to give back as many, and only
//! then is the WAV removed. A stream that fails any of that stays a WAV.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Result};
use ogg::PacketWriteEndInfo;

/// The streams a take keeps: the mix the player plays, and the two sources.
pub const STREAMS: [&str; 3] = ["playback", "mic", "sys"];

/// The forms a kept stream is found in, the original first: a WAV beside its
/// compressed copy is a compress that stopped before it removed the WAV.
const FORMS: [&str; 3] = ["wav", "flac", "opus"];

/// Kept audio is 16 kHz mono 16-bit throughout.
const RATE: u32 = 16_000;
/// 20 ms, Opus's usual frame.
const FRAME: usize = 320;
/// Ogg Opus counts every position in 48 kHz samples, whatever the audio's rate.
const TO_48K: u64 = 3;
/// The mix's rate: see the module docs.
const BITRATE: i32 = 24_000;
/// The one logical stream in an Opus file.
const SERIAL: u32 = 0x4b45_5054;
/// A page a second.
const FRAMES_PER_PAGE: u64 = 50;
/// Decoded copies of a reader's audio in the temp dir start with this.
const TEMP_PREFIX: &str = "eardrop-kept-";
/// The player's decoded copies the cache keeps.
const KEEP_PLAYABLE: usize = 3;
/// One decode into the player's cache at a time: the note view asks for the
/// latest take's mix and the active take's at once, often the same mix, and
/// the second ask should find the first one's copy rather than write over it.
static PLAYABLE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The kept file for stream `name` in a take's dir, in whichever form it's
/// stored.
pub fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    FORMS
        .into_iter()
        .map(|ext| dir.join(format!("{name}.{ext}")))
        .find(|path| path.is_file())
}

/// Whether `path` is kept audio, by its extension.
pub fn is_audio_file(path: &Path) -> bool {
    extension(path).is_some_and(|ext| FORMS.contains(&ext.as_str()))
}

fn extension(path: &Path) -> Option<String> {
    path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase)
}

/// The samples of a kept file in any of its forms. Blocks.
pub fn read_samples(path: &Path) -> Result<Vec<i16>> {
    match extension(path).as_deref() {
        Some("opus") => read_opus(path),
        Some("flac") => read_flac(path),
        _ => crate::wav::read_pcm16_mono_16k_blocking(path),
    }
}

/// How long a kept file plays, without decoding it.
pub fn duration_ms(path: &Path) -> Option<u64> {
    match extension(path).as_deref() {
        Some("opus") => opus_duration_ms(path).ok(),
        Some("flac") => claxon::FlacReader::open(path).ok()?.streaminfo().samples.map(|n| n / 16),
        _ => crate::wav::pcm16_mono_16k_data(path).ok().map(|(_, bytes)| bytes / 32),
    }
}

/// Write `out` by way of a `.part` file beside it, so `out` only
/// ever appears whole.
fn write_whole(out: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let written = write(&part).and_then(|()| Ok(std::fs::rename(&part, out)?));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

// ---------------------------------------------------------------------------
// FLAC, for the sources
// ---------------------------------------------------------------------------

/// Write 16 kHz mono samples to `out` as FLAC.
pub fn write_flac(samples: &[i16], out: &Path) -> Result<()> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let ints: Vec<i32> = samples.iter().map(|&s| s as i32).collect();
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, e)| anyhow!("FLAC settings: {e:?}"))?;
    let source = flacenc::source::MemSource::from_samples(&ints, 1, 16, RATE as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| anyhow!("FLAC: {e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| anyhow!("FLAC: {e:?}"))?;
    write_whole(out, |part| {
        let mut file = File::create(part)?;
        file.write_all(sink.as_slice())?;
        file.sync_all()?;
        Ok(())
    })
}

/// The samples of a 16 kHz mono 16-bit FLAC file.
pub fn read_flac(path: &Path) -> Result<Vec<i16>> {
    let mut reader = claxon::FlacReader::open(path)?;
    let info = reader.streaminfo();
    if info.channels != 1 || info.bits_per_sample != 16 || info.sample_rate != RATE {
        bail!(
            "FLAC of {} channels, {} bits at {} Hz isn't kept audio",
            info.channels,
            info.bits_per_sample,
            info.sample_rate
        );
    }
    let mut out = Vec::with_capacity(info.samples.unwrap_or(0) as usize);
    for sample in reader.samples() {
        out.push(sample? as i16);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Ogg Opus, for the mix
// ---------------------------------------------------------------------------

/// Write 16 kHz mono samples to `out` as Ogg Opus.
pub fn write_opus(samples: &[i16], out: &Path) -> Result<()> {
    write_whole(out, |part| encode_opus(samples, part))
}

fn encode_opus(samples: &[i16], path: &Path) -> Result<()> {
    let mut encoder = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Audio)?;
    encoder.set_bitrate(opus::Bitrate::Bits(BITRATE))?;
    // The encoder holds this much back, so the input is padded with silence
    // until all of it is out; the last page's position cuts the padding off.
    let lookahead = encoder.get_lookahead()?.max(0) as u64;
    let pre_skip = lookahead * TO_48K;
    let total = samples.len() as u64;
    let frames = (total + lookahead).div_ceil(FRAME as u64).max(1);

    let mut ogg = ogg::PacketWriter::new(BufWriter::new(File::create(path)?));
    ogg.write_packet(opus_head(pre_skip)?, SERIAL, PacketWriteEndInfo::EndPage, 0)?;
    ogg.write_packet(opus_tags(), SERIAL, PacketWriteEndInfo::EndPage, 0)?;
    let mut frame = [0i16; FRAME];
    let mut packet = [0u8; 1500];
    for i in 0..frames {
        let start = (i as usize * FRAME).min(samples.len());
        let end = (start + FRAME).min(samples.len());
        frame.fill(0);
        frame[..end - start].copy_from_slice(&samples[start..end]);
        let len = encoder.encode(&frame, &mut packet)?;
        let (position, info) = if i + 1 == frames {
            (pre_skip + total * TO_48K, PacketWriteEndInfo::EndStream)
        } else if (i + 1) % FRAMES_PER_PAGE == 0 {
            ((i + 1) * FRAME as u64 * TO_48K, PacketWriteEndInfo::EndPage)
        } else {
            ((i + 1) * FRAME as u64 * TO_48K, PacketWriteEndInfo::NormalPacket)
        };
        ogg.write_packet(packet[..len].to_vec(), SERIAL, info, position)?;
    }
    ogg.into_inner().into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(())
}

fn opus_head(pre_skip: u64) -> Result<Vec<u8>> {
    let pre_skip = u16::try_from(pre_skip).map_err(|_| anyhow!("encoder delay {pre_skip} too long"))?;
    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1); // version
    head.push(1); // channels
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&RATE.to_le_bytes()); // the input's rate, for information
    head.extend_from_slice(&0i16.to_le_bytes()); // output gain
    head.push(0); // channel mapping family 0: mono or stereo
    Ok(head)
}

fn opus_tags() -> Vec<u8> {
    let vendor = b"eardrop";
    let mut tags = Vec::with_capacity(8 + 4 + vendor.len() + 4);
    tags.extend_from_slice(b"OpusTags");
    tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    tags.extend_from_slice(vendor);
    tags.extend_from_slice(&0u32.to_le_bytes()); // no comments
    tags
}

/// The encoder delay an `OpusHead` asks a reader to skip, in 48 kHz samples.
fn parse_head(head: &[u8]) -> Result<u64> {
    if head.len() < 19 || &head[..8] != b"OpusHead" {
        bail!("not an Opus file");
    }
    let (channels, mapping) = (head[9], head[18]);
    if mapping != 0 || !(1..=2).contains(&channels) {
        bail!("Opus with {channels} channels in mapping {mapping} isn't supported");
    }
    Ok(u16::from_le_bytes([head[10], head[11]]) as u64)
}

/// The 16 kHz mono samples of an Ogg Opus file: what was encoded, without the
/// encoder's delay at the start or the padding at the end.
pub fn read_opus(path: &Path) -> Result<Vec<i16>> {
    let mut ogg = ogg::PacketReader::new(BufReader::new(File::open(path)?));
    let head = ogg.read_packet()?.ok_or_else(|| anyhow!("{} is empty", path.display()))?;
    let pre_skip = parse_head(&head.data)?;
    let serial = head.stream_serial();
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Mono)?;
    // 120 ms, the longest an Opus packet plays, at 48 kHz: room to spare.
    let mut buf = vec![0i16; 5760];
    let mut out: Vec<i16> = Vec::new();
    let mut tags = true;
    let mut end: Option<u64> = None;
    while let Some(packet) = ogg.read_packet()? {
        if packet.stream_serial() != serial {
            continue;
        }
        if std::mem::take(&mut tags) {
            continue; // OpusTags
        }
        let n = decoder.decode(&packet.data, &mut buf, false)?;
        out.extend_from_slice(&buf[..n]);
        if packet.last_in_page() && packet.absgp_page() != u64::MAX {
            end = Some(packet.absgp_page());
        }
        if packet.last_in_stream() {
            break;
        }
    }
    let skip = (pre_skip / TO_48K) as usize;
    let stop = end.map_or(out.len(), |g| ((g / TO_48K) as usize).min(out.len()));
    Ok(out.get(skip..stop.max(skip)).map(<[i16]>::to_vec).unwrap_or_default())
}

/// The last page's position less the encoder delay, both read straight off
/// the pages: the first page holds only the head, and a page is at most
/// 65,307 bytes, so the last one starts within that much of the end.
fn opus_duration_ms(path: &Path) -> Result<u64> {
    let mut file = File::open(path)?;
    let mut first = [0u8; 27 + 255 + 19];
    let got = read_up_to(&mut file, &mut first)?;
    let first = &first[..got];
    if got < 27 || &first[..4] != b"OggS" {
        bail!("not an Ogg file");
    }
    let head_at = 27 + first[26] as usize;
    let pre_skip = parse_head(first.get(head_at..).unwrap_or_default())?;

    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(65_307 + 27)))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let last = (0..tail.len().saturating_sub(27))
        .rev()
        .find(|&i| &tail[i..i + 4] == b"OggS" && tail[i + 4] == 0)
        .ok_or_else(|| anyhow!("no Ogg page at the end"))?;
    let position = u64::from_le_bytes(tail[last + 6..last + 14].try_into()?);
    Ok(position.saturating_sub(pre_skip) / 48)
}

fn read_up_to(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match file.read(&mut buf[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}

// ---------------------------------------------------------------------------
// Compressing a take
// ---------------------------------------------------------------------------

/// Replace one kept WAV with its compressed form beside it: FLAC for a source,
/// checked to decode to every sample exactly, or Opus for the mix, checked to
/// decode to as many. Only then is the WAV removed. Returns the sizes before
/// and after.
pub fn compress(wav: &Path) -> Result<(u64, u64)> {
    let samples = crate::wav::read_pcm16_mono_16k_blocking(wav)?;
    let mix = wav.file_stem().is_some_and(|stem| stem == "playback");
    let out = wav.with_extension(if mix { "opus" } else { "flac" });
    let checked = if mix {
        write_opus(&samples, &out).and_then(|()| {
            let back = read_opus(&out)?;
            if back.len() != samples.len() {
                bail!("decoded {} samples of {}", back.len(), samples.len());
            }
            Ok(())
        })
    } else {
        write_flac(&samples, &out).and_then(|()| {
            if read_flac(&out)? != samples {
                bail!("the FLAC didn't decode to the same samples");
            }
            Ok(())
        })
    };
    if let Err(e) = checked {
        let _ = std::fs::remove_file(&out);
        return Err(e);
    }
    let before = std::fs::metadata(wav)?.len();
    let after = std::fs::metadata(&out)?.len();
    std::fs::remove_file(wav)?;
    Ok((before, after))
}

/// Compress every WAV a take keeps, each stream on a thread of its own, and
/// say what happened for the log.
pub async fn compress_take(dir: &Path) -> Vec<String> {
    let jobs: Vec<_> = STREAMS
        .iter()
        .map(|name| dir.join(format!("{name}.wav")))
        .filter(|wav| wav.is_file())
        .map(|wav| {
            tokio::task::spawn_blocking(move || {
                let result = compress(&wav);
                (wav, result)
            })
        })
        .collect();
    let mut log = Vec::with_capacity(jobs.len());
    for job in jobs {
        log.push(match job.await {
            Ok((wav, Ok((before, after)))) => {
                format!("{}: {} KB as WAV, {} KB compressed", file_name(&wav), before / 1024, after / 1024)
            }
            Ok((wav, Err(e))) => format!("{} stays a WAV: {e}", file_name(&wav)),
            Err(e) => format!("a stream stays a WAV: {e}"),
        });
    }
    log
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// WAVs for readers
// ---------------------------------------------------------------------------

/// A kept file as a WAV, for a reader that opens it by path: the file itself
/// when it is a WAV, or a decoded copy in the temp dir that is removed when
/// this is dropped.
pub struct WavFile {
    path: PathBuf,
    decoded: bool,
}

impl WavFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for WavFile {
    fn drop(&mut self) {
        if self.decoded {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// `stored` as a WAV, decoding it if it is compressed. Blocks.
pub fn wav_file_blocking(stored: &Path) -> Result<WavFile> {
    if extension(stored).as_deref() == Some("wav") {
        return Ok(WavFile { path: stored.to_path_buf(), decoded: false });
    }
    // Made before it is written, so a failed write is cleaned up too.
    let copy = WavFile {
        path: std::env::temp_dir().join(format!("{TEMP_PREFIX}{}.wav", uuid::Uuid::new_v4())),
        decoded: true,
    };
    let samples = read_samples(stored)?;
    crate::wav::write_pcm16_mono_16k_blocking(&copy.path, &samples)?;
    Ok(copy)
}

/// `stored` as a WAV, decoding it off the async runtime if it is compressed.
pub async fn wav_file(stored: &Path) -> Result<WavFile> {
    let stored = stored.to_path_buf();
    tokio::task::spawn_blocking(move || wav_file_blocking(&stored)).await?
}

/// Stream `name` of the take in `dir` as a WAV, when the take kept it.
pub async fn take_wav(dir: &Path, name: &str) -> Result<Option<WavFile>> {
    match find(dir, name) {
        Some(stored) => wav_file(&stored).await.map(Some),
        None => Ok(None),
    }
}

/// A kept file's bytes as a WAV, for a receiver that only takes WAV (sync).
pub fn wav_bytes(stored: &Path) -> Result<Vec<u8>> {
    let copy = wav_file_blocking(stored)?;
    Ok(std::fs::read(copy.path())?)
}

/// A file the player can open for a kept mix: the mix itself when it is a
/// WAV, or a decoded copy in `cache`, made once and reused while the mix is
/// unchanged. Only the newest few copies stay, so the cache never holds more
/// than a few recordings. Blocks.
pub fn playable(stored: &Path, cache: &Path) -> Result<PathBuf> {
    if extension(stored).as_deref() == Some("wav") {
        return Ok(stored.to_path_buf());
    }
    let _one_at_a_time = PLAYABLE.lock().unwrap_or_else(|e| e.into_inner());
    let meta = std::fs::metadata(stored)?;
    let modified = meta.modified()?.duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let key = format!("{}|{}|{modified}", stored.display(), meta.len());
    let out = cache.join(format!("{}.wav", uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, key.as_bytes())));
    if out.is_file() {
        // Newest again, so pruning keeps it.
        let _ = File::options().append(true).open(&out).and_then(|f| f.set_modified(SystemTime::now()));
        return Ok(out);
    }
    std::fs::create_dir_all(cache)?;
    let samples = read_samples(stored)?;
    write_whole(&out, |part| crate::wav::write_pcm16_mono_16k_blocking(part, &samples))?;
    prune(cache, KEEP_PLAYABLE);
    Ok(out)
}

/// Keep the `keep` most recently used copies in `cache`.
fn prune(cache: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(cache) else { return };
    let mut copies: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| extension(path).as_deref() == Some("wav"))
        .filter_map(|path| Some((std::fs::metadata(&path).ok()?.modified().ok()?, path)))
        .collect();
    copies.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in copies.into_iter().skip(keep) {
        let _ = std::fs::remove_file(path);
    }
}

/// Remove the player's decoded copies: with the audio they were made from
/// ("Delete stored audio", a note purged), since they are recordings too.
pub fn clear_playable(cache: &Path) {
    let _ = std::fs::remove_dir_all(cache);
}

/// Remove the decoded copies readers left in the temp dir when the app stopped
/// before they finished. At launch only, when no reader can still be using
/// one. The player's cache stays: it holds a few copies at most, and keeping
/// them saves decoding a long mix again on the first open after a restart.
pub fn remove_stale_copies() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_some_and(|name| name.starts_with(TEMP_PREFIX)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like sound: a 140 Hz buzz with harmonics, swelling and fading
    /// like syllables, a little noise under it, and never a whole frame long.
    fn voice(seconds: f64) -> Vec<i16> {
        let n = (seconds * RATE as f64) as usize;
        let mut noise = 0x2545_f491_u32;
        (0..n)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                let envelope = (0.5 - 0.5 * (2.0 * std::f64::consts::PI * 3.0 * t).cos()).powf(0.5);
                let tone: f64 = (1..=8)
                    .map(|h| (2.0 * std::f64::consts::PI * 140.0 * h as f64 * t).sin() / h as f64)
                    .sum();
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                (envelope * tone * 6000.0) as i16 + (noise % 64) as i16 - 32
            })
            .collect()
    }

    fn correlation(a: &[i16], b: &[i16], lag: isize) -> f64 {
        let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
        for (i, &x) in a.iter().enumerate() {
            let Some(&y) = b.get((i as isize + lag) as usize) else { continue };
            let (x, y) = (x as f64, y as f64);
            ab += x * y;
            aa += x * x;
            bb += y * y;
        }
        ab / (aa.sqrt() * bb.sqrt()).max(1.0)
    }

    fn write_takes_wavs(dir: &Path, samples: &[i16]) {
        for name in STREAMS {
            crate::wav::write_pcm16_mono_16k_blocking(&dir.join(format!("{name}.wav")), samples).unwrap();
        }
    }

    #[test]
    fn opus_gives_back_every_sample_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playback.opus");
        let samples = voice(3.37);
        write_opus(&samples, &path).unwrap();
        let back = read_opus(&path).unwrap();
        assert_eq!(back.len(), samples.len(), "the delay and the padding are both cut off");
        let in_place = correlation(&samples, &back, 0);
        assert!(in_place > 0.9, "decoded audio lines up with the original: {in_place:.3}");
        for lag in [-2isize, -1, 1, 2] {
            assert!(correlation(&samples, &back, lag) < in_place, "best at lag 0, not {lag}");
        }
        assert!(!dir.path().join("playback.opus.part").exists());
        let opus_bytes = std::fs::metadata(&path).unwrap().len();
        assert!(opus_bytes * 8 < samples.len() as u64 * 2, "{opus_bytes} bytes");
    }

    #[test]
    fn flac_gives_back_every_sample_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mic.flac");
        let samples = voice(3.37);
        write_flac(&samples, &path).unwrap();
        assert!(read_flac(&path).unwrap() == samples);
        assert!(std::fs::metadata(&path).unwrap().len() < samples.len() as u64 * 2);
        assert!(!dir.path().join("mic.flac.part").exists());
    }

    #[test]
    fn nothing_round_trips_to_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let opus = dir.path().join("playback.opus");
        write_opus(&[], &opus).unwrap();
        assert!(read_opus(&opus).unwrap().is_empty());
        assert_eq!(duration_ms(&opus), Some(0));
        let flac = dir.path().join("mic.flac");
        if write_flac(&[], &flac).is_ok() {
            assert!(read_flac(&flac).unwrap().is_empty());
        }
    }

    #[test]
    fn compressing_a_take_keeps_the_sources_exact_and_readers_still_get_a_wav() {
        let dir = tempfile::tempdir().unwrap();
        let samples = voice(2.5);
        write_takes_wavs(dir.path(), &samples);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let log = runtime.block_on(compress_take(dir.path()));
        assert_eq!(log.len(), 3, "{log:?}");
        for (name, form) in [("playback", "opus"), ("mic", "flac"), ("sys", "flac")] {
            assert!(!dir.path().join(format!("{name}.wav")).exists(), "{name}.wav removed");
            assert_eq!(find(dir.path(), name), Some(dir.path().join(format!("{name}.{form}"))));
        }
        let copy = runtime.block_on(take_wav(dir.path(), "mic")).unwrap().expect("mic kept");
        let copied = copy.path().to_path_buf();
        assert!(copied.starts_with(std::env::temp_dir()), "decoded outside the take's dir");
        assert!(crate::wav::read_pcm16_mono_16k_blocking(&copied).unwrap() == samples, "lossless");
        drop(copy);
        assert!(!copied.exists(), "the copy goes with its reader");
        let mix = runtime.block_on(take_wav(dir.path(), "playback")).unwrap().expect("mix kept");
        assert_eq!(crate::wav::read_pcm16_mono_16k_blocking(mix.path()).unwrap().len(), samples.len());
        assert!(runtime.block_on(take_wav(dir.path(), "nothing")).unwrap().is_none());
    }

    #[test]
    fn a_wav_it_cannot_read_stays_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["mic", "playback"] {
            let wav = dir.path().join(format!("{name}.wav"));
            std::fs::write(&wav, b"RIFF\0\0\0\0WAVEnot really").unwrap();
            assert!(compress(&wav).is_err());
            assert!(wav.exists());
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), if name == "mic" { 1 } else { 2 });
        }
    }

    #[test]
    fn the_original_is_read_before_a_compressed_copy() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sys.flac"), b"x").unwrap();
        assert_eq!(find(dir.path(), "sys"), Some(dir.path().join("sys.flac")));
        std::fs::write(dir.path().join("sys.wav"), b"x").unwrap();
        assert_eq!(find(dir.path(), "sys"), Some(dir.path().join("sys.wav")));
        for name in ["a.wav", "b.FLAC", "c.opus"] {
            assert!(is_audio_file(&dir.path().join(name)), "{name}");
        }
        assert!(!is_audio_file(&dir.path().join("timeline.jsonl")));
        assert!(!is_audio_file(&dir.path().join("mic.flac.part")));
    }

    #[test]
    fn duration_is_read_from_every_form() {
        let dir = tempfile::tempdir().unwrap();
        let samples = voice(2.5);
        let wav = dir.path().join("playback.wav");
        crate::wav::write_pcm16_mono_16k_blocking(&wav, &samples).unwrap();
        let opus = dir.path().join("playback.opus");
        write_opus(&samples, &opus).unwrap();
        let flac = dir.path().join("mic.flac");
        write_flac(&samples, &flac).unwrap();
        for path in [wav, opus, flac] {
            assert_eq!(duration_ms(&path), Some(2500), "{}", path.display());
        }
    }

    #[test]
    fn the_player_reuses_its_copy_and_the_cache_keeps_only_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let samples = voice(0.5);
        let mixes: Vec<PathBuf> = (0..4)
            .map(|i| {
                let take = dir.path().join(format!("take{i}"));
                std::fs::create_dir_all(&take).unwrap();
                let path = take.join("playback.opus");
                write_opus(&samples, &path).unwrap();
                path
            })
            .collect();
        let first = playable(&mixes[0], &cache).unwrap();
        assert_eq!(playable(&mixes[0], &cache).unwrap(), first, "reused, not decoded again");
        assert_eq!(crate::wav::read_pcm16_mono_16k_blocking(&first).unwrap().len(), samples.len());
        for mix in &mixes[1..] {
            std::thread::sleep(std::time::Duration::from_millis(20));
            playable(mix, &cache).unwrap();
        }
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), KEEP_PLAYABLE);
        assert!(!first.exists(), "the oldest copy went");

        let wav = dir.path().join("playback.wav");
        crate::wav::write_pcm16_mono_16k_blocking(&wav, &samples).unwrap();
        assert_eq!(playable(&wav, &cache).unwrap(), wav, "a WAV plays as it is");

        clear_playable(&cache);
        assert!(!cache.exists());
    }

    /// `EARDROP_KEPT_AUDIO_DIR=<a copy of a take's dir> cargo test --release
    /// --lib kept_audio -- --ignored --nocapture`: compresses a real take, as
    /// the post-stop chain does, and checks every stream reads back, with the
    /// sizes and times. It replaces the WAVs, so it refuses the app's own data.
    #[test]
    #[ignore]
    fn compress_a_copy_of_a_real_take() {
        let Some(dir) = std::env::var_os("EARDROP_KEPT_AUDIO_DIR").map(PathBuf::from) else { return };
        assert!(!dir.to_string_lossy().contains("so.eardrop.app"), "a copy, never the app's own take");
        let originals: Vec<(&str, Vec<i16>)> = STREAMS
            .iter()
            .filter_map(|&name| {
                let wav = dir.join(format!("{name}.wav"));
                wav.exists().then(|| (name, crate::wav::read_pcm16_mono_16k_blocking(&wav).unwrap()))
            })
            .collect();
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let started = std::time::Instant::now();
        for line in runtime.block_on(compress_take(&dir)) {
            println!("{line}");
        }
        println!("compressed in {:.1} s", started.elapsed().as_secs_f64());
        for (name, samples) in &originals {
            let stored = find(&dir, name).unwrap();
            let started = std::time::Instant::now();
            let back = read_samples(&stored).unwrap();
            let hours = samples.len() as f64 / RATE as f64 / 3600.0;
            let mb = std::fs::metadata(&stored).unwrap().len() as f64 / 1e6;
            println!(
                "{}: decoded in {:.2} s; {:.1} MB, {:.1} MB an hour; {:?} ms long",
                file_name(&stored),
                started.elapsed().as_secs_f64(),
                mb,
                mb / hours,
                duration_ms(&stored)
            );
            assert_eq!(back.len(), samples.len(), "{name}");
            if *name != "playback" {
                assert!(back == *samples, "{name} is exact");
            }
        }
    }
}
