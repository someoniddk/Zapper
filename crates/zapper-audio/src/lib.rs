//! Audio for Zapper: decoding legacy sounds, offline speech synthesis, and
//! timeline mixing.
//!
//! Everything runs without system audio libraries: decoding and preview use
//! FFmpeg/ffplay as subprocesses, and TTS uses espeak-ng, or the websites of
//! the original voices (see [`online`]). The mixer produces a plain 44.1 kHz stereo float buffer shared by live preview and export.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use anyhow::{Context, Result};
use zapper_assets::online_voices::{online_voice, OnlineVoice};
use zapper_assets::store::AssetStore;
use zapper_core::{Project, SpeechCue, ThemeCatalog, VoiceLevels, VOICE_RATE};

pub mod online;

pub const SAMPLE_RATE: u32 = 44_100;
pub const CHANNELS: u16 = 2;

/// Interleaved stereo f32 samples at 44.1 kHz.
#[derive(Clone, Debug, Default)]
pub struct Pcm {
    pub samples: Vec<f32>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / CHANNELS as usize
    }

    pub fn duration(&self) -> f32 {
        self.frames() as f32 / SAMPLE_RATE as f32
    }

    pub fn silent(seconds: f32) -> Self {
        let frames = (seconds.max(0.0) * SAMPLE_RATE as f32) as usize;
        Self {
            samples: vec![0.0; frames * CHANNELS as usize],
        }
    }

    pub fn is_silent(&self) -> bool {
        self.samples.iter().all(|s| *s == 0.0)
    }

    fn ensure_frames(&mut self, frames: usize) {
        let want = frames * CHANNELS as usize;
        if self.samples.len() < want {
            self.samples.resize(want, 0.0);
        }
    }

    /// Mix `src` into this buffer at `at` seconds, leaving out its first `skip`
    /// seconds.
    #[allow(clippy::too_many_arguments)]
    pub fn mix(
        &mut self,
        src: &Pcm,
        at: f32,
        skip: f32,
        gain: f32,
        fade_in: f32,
        fade_out: f32,
        max_seconds: f32,
        looped: bool,
    ) {
        if src.samples.is_empty() || gain <= 0.0 {
            return;
        }
        let start = (at.max(0.0) * SAMPLE_RATE as f32) as usize;
        let src_frames = src.frames();
        let skipped = (skip.max(0.0) * SAMPLE_RATE as f32) as usize;
        if skipped >= src_frames {
            return;
        }
        // `max_seconds` is the clip's length on the timeline, so the cut-off is
        // relative to where the clip starts.
        let length = if max_seconds > 0.0 {
            (max_seconds * SAMPLE_RATE as f32) as usize
        } else {
            src_frames - skipped
        };
        let end = start + if looped { length } else { length.min(src_frames - skipped) };
        self.ensure_frames(end);

        let mut src_pos = skipped;
        for dst in start..end {
            if src_pos >= src_frames {
                src_pos = 0;
            }
            let t = dst as f32 / SAMPLE_RATE as f32;
            let since = t - at;
            let mut g = gain;
            if fade_in > 0.0 && since < fade_in {
                g *= (since / fade_in).clamp(0.0, 1.0);
            }
            if fade_out > 0.0 {
                let total = (end - start) as f32 / SAMPLE_RATE as f32;
                let left = total - since;
                if left < fade_out {
                    g *= (left / fade_out).clamp(0.0, 1.0);
                }
            }
            let di = dst * CHANNELS as usize;
            let si = src_pos * CHANNELS as usize;
            for c in 0..CHANNELS as usize {
                self.samples[di + c] += src.samples[si + c] * g;
            }
            src_pos += 1;
        }
    }

    pub fn limit(&mut self) {
        for s in &mut self.samples {
            *s = s.clamp(-1.0, 1.0);
        }
    }

    /// Encode a 16-bit PCM WAV file.
    pub fn to_wav(&self) -> Vec<u8> {
        let data_len = self.samples.len() * 2;
        let mut out = Vec::with_capacity(44 + data_len);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&CHANNELS.to_le_bytes());
        out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
        out.extend_from_slice(&(SAMPLE_RATE * CHANNELS as u32 * 2).to_le_bytes());
        out.extend_from_slice(&(CHANNELS * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        for s in &self.samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    pub fn write_wav(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        std::fs::write(path, self.to_wav())
            .with_context(|| format!("writing {}", path.display()))
    }
}

fn cache_dir() -> PathBuf {
    AssetStore::cache_dir().join("audio")
}

fn hash_key(s: &str) -> String {
    // FNV-1a, stable across runs and good enough for cache file names.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn run_decode(input: &Path) -> Result<Pcm> {
    decode_with(input, None)
}

/// Decode a file through an FFmpeg filter.
fn decode_with(input: &Path, filter: Option<&str>) -> Result<Pcm> {
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            &input.to_string_lossy(),
        ])
        .args(filter.iter().flat_map(|f| ["-af", f]))
        .args([
            "-f",
            "f32le",
            "-acodec",
            "pcm_f32le",
            "-ac",
            "2",
            "-ar",
            &SAMPLE_RATE.to_string(),
            "-",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .context("running ffmpeg (is FFmpeg installed?)")?;
    if !output.status.success() {
        anyhow::bail!(
            "ffmpeg failed for {}: {}",
            input.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let samples = output
        .stdout
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect::<Vec<_>>();
    Ok(Pcm { samples })
}

const DEFAULT_VOICE: &str = "en-us";
const MAX_SPEECH_SPEED: i32 = 320;

fn run_espeak(text: &str, voice: &str, speed: i32, pitch: i32) -> Result<Pcm> {
    let output = Command::new("espeak-ng")
        .args(["-v", voice, "-s", &speed.to_string(), "-p", &pitch.to_string()])
        // `--` keeps a line that starts with a dash from being read as an option.
        .args(["--stdout", "--", text])
        .stdin(Stdio::null())
        .output()
        .context("running espeak-ng (is it installed?)")?;
    if !output.status.success() || output.stdout.len() <= 44 {
        anyhow::bail!(
            "espeak-ng failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    decode_wav(&output.stdout)
}

/// Decode the 16-bit mono WAV espeak-ng writes, resampling to the mix format.
fn decode_wav(data: &[u8]) -> Result<Pcm> {
    let rate = u32::from_le_bytes(data[24..28].try_into()?).max(1);
    let body = data
        .windows(4)
        .position(|w| w == b"data")
        .map(|i| i + 8)
        .filter(|i| *i < data.len())
        .context("espeak-ng returned no audio")?;
    let mono: Vec<f32> = data[body..]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect();
    let frames = (mono.len() as u64 * SAMPLE_RATE as u64 / rate as u64) as usize;
    let step = rate as f64 / SAMPLE_RATE as f64;
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let pos = i as f64 * step;
        let a = pos as usize;
        let f = (pos - a as f64) as f32;
        let s0 = mono.get(a).copied().unwrap_or(0.0);
        let s1 = mono.get(a + 1).copied().unwrap_or(s0);
        let v = s0 + (s1 - s0) * f;
        samples.extend([v, v]);
    }
    Ok(Pcm { samples })
}

/// How far a mouth opens to each 1/24 s of a voice.
///
/// Measured like the classic player did: twelve times a second it added up 56
/// samples, eight apart, and picked one of 100 drawings by the sum. Quiet
/// recordings are measured as if they were spoken up.
pub fn mouth_levels(voice: &Pcm) -> Vec<f32> {
    const LOUD: f32 = 2600.0;
    let window = (SAMPLE_RATE as f32 / VOICE_RATE) as usize;
    let sums: Vec<f32> = voice
        .samples
        .chunks(window * 2 * CHANNELS as usize)
        .map(|part| {
            let heard = part.chunks_exact(CHANNELS as usize).step_by(8).take(56);
            heard.map(|s| s[0].abs() + s[1].abs()).sum::<f32>() * 128.0
        })
        .collect();
    let mut sorted = sums.clone();
    sorted.sort_by(f32::total_cmp);
    let usual = sorted.get(sorted.len() * 9 / 10).copied().unwrap_or(0.0);
    let boost = (LOUD / usual.max(1.0)).clamp(1.0, 8.0);
    sums.iter()
        .map(|sum| ((sum * boost / 1000.0).clamp(0.1, 5.0) * 20.0).floor() - 1.0)
        // Both frames of a pair show the same drawing.
        .flat_map(|level| [level; 2])
        .collect()
}

/// Cached decoders and mixers.
pub struct AudioMixer {
    decoded: HashMap<String, Arc<Pcm>>,
    speech: HashMap<String, Arc<Pcm>>,
    work_dir: PathBuf,
    /// Problems found by the last [`AudioMixer::mix_project`] call, such as a
    /// missing sound file. The mix continues without the affected clip.
    pub warnings: Vec<String>,
    /// Mouth openings for every voice in the last mix.
    pub levels: VoiceLevels,
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioMixer {
    pub fn new() -> Self {
        let work_dir = cache_dir();
        std::fs::create_dir_all(&work_dir).ok();
        Self {
            decoded: HashMap::new(),
            speech: HashMap::new(),
            work_dir,
            warnings: Vec::new(),
            levels: VoiceLevels::new(),
        }
    }

    pub fn clear(&mut self) {
        self.decoded.clear();
        self.speech.clear();
    }

    /// Decode an MP3/WAV/OGG file, or a legacy sound SWF.
    pub fn decode(&mut self, path: &Path) -> Result<Arc<Pcm>> {
        let key = path.to_string_lossy().to_string();
        if let Some(p) = self.decoded.get(&key) {
            return Ok(p.clone());
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let pcm = if ext == "swf" {
            let data = std::fs::read(path)?;
            let sound = zapper_assets::extract_sound(&data)?
                .context("SWF contains no DefineSound")?;
            std::fs::create_dir_all(&self.work_dir).ok();
            let temp = self
                .work_dir
                .join(format!("{}.{}", hash_key(&key), sound.extension));
            std::fs::write(&temp, &sound.data)?;
            let pcm = run_decode(&temp)?;
            let _ = std::fs::remove_file(&temp);
            pcm
        } else {
            run_decode(path)?
        };
        let pcm = Arc::new(pcm);
        self.decoded.insert(key, pcm.clone());
        Ok(pcm)
    }

    /// Speak a line: with the original voice if it has one that can be reached
    /// or was heard before, and with espeak-ng otherwise.
    ///
    /// A cue imported from a movie has a fixed length, so a line that comes out
    /// longer is spoken faster rather than cut off mid-sentence. If the chosen
    /// voice is not installed the line falls back to American English.
    pub fn synthesize(&mut self, cue: &SpeechCue) -> Result<Arc<Pcm>> {
        let text = cue.text.trim();
        if text.is_empty() {
            return Ok(Arc::new(Pcm::default()));
        }
        let stand_in;
        let voice = match cue.voice.trim() {
            "" => DEFAULT_VOICE,
            v => match online_voice(v) {
                Some(original) => {
                    match self.speak_online(original, text, cue) {
                        Ok(pcm) => return Ok(pcm),
                        Err(e) => {
                            let name = original.name;
                            let problem = format!("{name} was replaced by an offline voice: {e}");
                            if !self.warnings.contains(&problem) {
                                self.warnings.push(problem);
                            }
                        }
                    }
                    stand_in = original.stand_in();
                    &stand_in
                }
                None => v,
            },
        };
        let speed = (150 + cue.speed).clamp(80, MAX_SPEECH_SPEED);
        let pitch = (50 + cue.pitch).clamp(0, 99);
        let pcm = self.speak(text, voice, speed, pitch)?;
        let limit = cue.fitted();
        if !cue.estimate && limit > 0.0 && pcm.duration() > limit + 0.05 {
            let faster = (speed as f32 * pcm.duration() / limit * 1.05).ceil() as i32;
            let faster = faster.min(MAX_SPEECH_SPEED);
            if faster > speed {
                return self.speak(text, voice, faster, pitch);
            }
        }
        Ok(pcm)
    }

    fn speak_online(
        &mut self,
        voice: &OnlineVoice,
        text: &str,
        cue: &SpeechCue,
    ) -> Result<Arc<Pcm>> {
        let file = online::speak(voice, text)?;
        // Pitch first, without changing the length; the websites have no such
        // settings of their own.
        let higher = 2f32.powf(cue.pitch.clamp(-40, 40) as f32 / 80.0);
        let faster = ((150 + cue.speed) as f32 / 150.0).clamp(0.5, 2.0);
        let mut pcm = self.toned(&file, higher, faster)?;
        let limit = cue.fitted();
        if !cue.estimate && limit > 0.0 && pcm.duration() > limit + 0.05 {
            let hurry = (faster * pcm.duration() / limit).min(2.0);
            pcm = self.toned(&file, higher, hurry)?;
        }
        Ok(pcm)
    }

    /// A spoken file, higher or lower and faster or slower.
    fn toned(&mut self, file: &Path, higher: f32, faster: f32) -> Result<Arc<Pcm>> {
        let key = format!("{}|{higher:.3}|{faster:.3}", file.display());
        if let Some(p) = self.speech.get(&key) {
            return Ok(p.clone());
        }
        let same = |v: f32| (v - 1.0).abs() < 0.005;
        let mut filter = Vec::new();
        if !same(higher) {
            let rate = (SAMPLE_RATE as f32 * higher) as u32;
            filter.push(format!("aresample={SAMPLE_RATE},asetrate={rate},aresample={SAMPLE_RATE}"));
        }
        let tempo = faster / higher;
        if !same(tempo) {
            // One step of this filter goes from half to double speed.
            let step = tempo.sqrt();
            filter.push(format!("atempo={step:.4},atempo={step:.4}"));
        }
        let filter = filter.join(",");
        let pcm = decode_with(file, Some(filter.as_str()).filter(|f| !f.is_empty()))?;
        let pcm = Arc::new(pcm);
        self.speech.insert(key, pcm.clone());
        Ok(pcm)
    }

    /// Fetch the lines of original voices that were never heard before, a few
    /// at a time.
    fn fetch_voices(project: &Project) {
        if !online::allowed() {
            return;
        }
        let mut new: Vec<(&OnlineVoice, &str)> = Vec::new();
        for cue in project.scenes.iter().flat_map(|s| &s.actors).flat_map(|a| &a.speech) {
            let text = cue.text.trim();
            let recorded = cue.audio_file.as_deref().is_some_and(|f| Path::new(f).is_file());
            let Some(voice) = online_voice(cue.voice.trim()) else { continue };
            let known = new.iter().any(|(v, t)| v.id() == voice.id() && *t == text);
            if !recorded && !text.is_empty() && !known && !online::is_kept(voice, text) {
                new.push((voice, text));
            }
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..new.len().min(4) {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((voice, text)) = new.get(i) else { break };
                    // Problems are reported when the line is spoken.
                    let _ = online::speak(voice, text);
                });
            }
        });
    }

    fn speak(&mut self, text: &str, voice: &str, speed: i32, pitch: i32) -> Result<Arc<Pcm>> {
        let key = format!("{text}|{voice}|{speed}|{pitch}");
        if let Some(p) = self.speech.get(&key) {
            return Ok(p.clone());
        }
        let first = run_espeak(text, voice, speed, pitch);
        let pcm = match first {
            Ok(pcm) => pcm,
            Err(e) if voice != DEFAULT_VOICE => {
                self.warnings
                    .push(format!("voice '{voice}' is unavailable, using {DEFAULT_VOICE}: {e}"));
                run_espeak(text, DEFAULT_VOICE, speed, pitch)?
            }
            Err(e) => return Err(e),
        };
        let pcm = Arc::new(pcm);
        self.speech.insert(key, pcm.clone());
        Ok(pcm)
    }

    /// The file a timeline sound plays.
    pub fn resolve_sound(
        store: &AssetStore,
        catalog: &ThemeCatalog,
        asset_id: &str,
        explicit: Option<&str>,
    ) -> Option<PathBuf> {
        if let Some(file) = explicit {
            let p = PathBuf::from(file);
            if p.is_file() {
                return Some(p);
            }
        }
        let file = catalog
            .sounds
            .iter()
            .find(|s| s.id == asset_id || s.file == asset_id)
            .map(|s| s.file.as_str())
            .unwrap_or(asset_id);
        store
            .sound_source(&catalog.id, file)
            .map(|(p, _)| p)
            .or_else(|| {
                if file != asset_id {
                    store.sound_source(&catalog.id, asset_id).map(|(p, _)| p)
                } else {
                    None
                }
            })
    }

    /// Mix every timeline sound and speech cue into one project-length track.
    pub fn mix_project(
        &mut self,
        project: &Project,
        store: &AssetStore,
        catalog: &ThemeCatalog,
    ) -> Result<Pcm> {
        self.warnings.clear();
        self.levels.clear();
        Self::fetch_voices(project);
        let mut out = Pcm::silent(project.duration().max(0.2));
        for (scene_idx, scene) in project.scenes.iter().enumerate() {
            let scene_start = project.scene_start(scene_idx);
            for sound in &scene.sounds {
                let Some(path) = Self::resolve_sound(
                    store,
                    catalog,
                    &sound.asset_id,
                    sound.file.as_deref(),
                ) else {
                    self.warnings
                        .push(format!("sound file not found: {}", sound.asset_id));
                    continue;
                };
                let pcm = match self.decode(&path) {
                    Ok(pcm) => pcm,
                    Err(e) => {
                        self.warnings
                            .push(format!("could not play {}: {e}", sound.name));
                        continue;
                    }
                };
                let at = scene_start + sound.start;
                out.mix(
                    &pcm,
                    at,
                    sound.trim,
                    sound.volume.clamp(0.0, 8.0),
                    sound.fade_in.max(0.0),
                    sound.fade_out.max(0.0),
                    sound.duration.max(0.0),
                    sound.looped,
                );
            }
            for actor in &scene.actors {
                for cue in &actor.speech {
                    let at = scene_start + actor.start + cue.time;
                    let recorded = cue
                        .audio_file
                        .as_deref()
                        .map(Path::new)
                        .filter(|p| p.is_file());
                    let result = match recorded {
                        Some(path) => self.decode(path),
                        None => self.synthesize(cue),
                    };
                    let pcm = match result {
                        Ok(pcm) => pcm,
                        Err(e) => {
                            self.warnings.push(format!("could not speak a line: {e}"));
                            continue;
                        }
                    };
                    self.levels
                        .entry(cue.voice_key())
                        .or_insert_with(|| mouth_levels(&pcm));
                    // Estimated lengths are only a guess; play the whole line.
                    let max = if cue.duration > 0.0 && !cue.estimate {
                        cue.duration
                    } else {
                        pcm.duration()
                    };
                    out.mix(&pcm, at, cue.trim, cue.volume.clamp(0.0, 8.0), 0.0, 0.08, max, false);
                }
            }
        }
        out.limit();
        let keep = (project.duration().max(0.2) * SAMPLE_RATE as f32) as usize * CHANNELS as usize;
        if out.samples.len() > keep {
            out.samples.truncate(keep);
        }
        Ok(out)
    }
}

/// Start playing a WAV file from `offset` seconds. Kill the child to stop.
pub fn play_file(path: &Path, offset: f32) -> Result<std::process::Child> {
    Command::new("ffplay")
        .args(["-nodisp", "-autoexit", "-loglevel", "quiet"])
        .args(["-ss", &format!("{:.3}", offset.max(0.0))])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("starting ffplay (is FFmpeg installed?)")
}

/// Cache location for the editor's preview soundtrack.
pub fn preview_path() -> PathBuf {
    cache_dir().join(format!("preview-{}.wav", std::process::id()))
}

/// Speak a line immediately (used by the voice preview button).
pub fn preview_speech(cue: &SpeechCue) -> Result<()> {
    let pcm = AudioMixer::new().synthesize(cue)?;
    let path = cache_dir().join(format!("speech-{}.wav", std::process::id()));
    pcm.write_wav(&path)?;
    play_file(&path, 0.0)?.wait()?;
    let _ = std::fs::remove_file(&path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32) -> Pcm {
        let mut p = Pcm::silent(seconds);
        p.samples.fill(0.5);
        p
    }

    fn level(p: &Pcm, at: f32) -> f32 {
        let i = (at * SAMPLE_RATE as f32) as usize * CHANNELS as usize;
        p.samples.get(i).copied().unwrap_or(0.0)
    }

    #[test]
    fn mouths_open_with_the_voice() {
        let mut voice = Pcm::silent(1.0);
        let second_half = voice.samples.len() / 2;
        voice.samples[second_half..].fill(0.1);
        let levels = mouth_levels(&voice);
        assert!((24..=26).contains(&levels.len()));
        assert!(levels[..12].iter().all(|l| *l == 1.0), "closed in silence: {levels:?}");
        assert!(levels[12..24].iter().all(|l| *l > 25.0 && *l < 100.0), "{levels:?}");
        // A far too quiet microphone still moves the mouth.
        voice.samples.iter_mut().for_each(|s| *s *= 0.1);
        assert!(mouth_levels(&voice)[20] > 20.0);
    }

    #[test]
    fn late_sound_is_audible_and_limited_to_its_length() {
        let mut out = Pcm::silent(20.0);
        out.mix(&tone(5.0), 10.0, 0.0, 1.0, 0.0, 0.0, 2.0, false);
        assert_eq!(level(&out, 9.9), 0.0);
        assert_eq!(level(&out, 10.5), 0.5, "sound starting at 10s must play");
        assert_eq!(level(&out, 12.5), 0.0, "and stop after its 2s length");
    }

    #[test]
    fn a_cropped_sound_starts_in_the_middle_of_its_file() {
        let mut file = tone(2.0);
        let half = file.samples.len() / 2;
        file.samples[..half].fill(0.1);
        let mut out = Pcm::silent(5.0);
        out.mix(&file, 1.0, 1.0, 1.0, 0.0, 0.0, 3.0, false);
        assert_eq!(level(&out, 1.1), 0.5, "the quiet first second is left out");
        assert_eq!(level(&out, 2.5), 0.0, "and nothing is left after the second one");
        out.mix(&file, 0.0, 9.0, 1.0, 0.0, 0.0, 1.0, false);
        assert_eq!(level(&out, 0.5), 0.0, "cut away completely");
    }

    #[test]
    fn looped_sound_fills_its_length() {
        let mut out = Pcm::silent(20.0);
        out.mix(&tone(1.0), 5.0, 0.0, 1.0, 0.0, 0.0, 4.0, true);
        assert_eq!(level(&out, 8.5), 0.5);
        assert_eq!(level(&out, 9.5), 0.0);
    }

    #[test]
    fn unknown_voice_falls_back_instead_of_going_silent() {
        if Command::new("espeak-ng").arg("--version").output().is_err() {
            return;
        }
        let cue = SpeechCue {
            text: "hello there".into(),
            voice: "gl+f2".into(),
            ..Default::default()
        };
        let pcm = AudioMixer::new().synthesize(&cue).unwrap();
        assert!(!pcm.is_silent());
    }
}
