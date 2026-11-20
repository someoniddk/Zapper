//! Audio for Zapper: decoding legacy sounds, offline speech synthesis, and
//! timeline mixing.
//!
//! Everything runs without system audio libraries: decoding and preview use
//! FFmpeg/ffplay as subprocesses, and TTS uses espeak-ng. The mixer produces a
//! plain 44.1 kHz stereo float buffer shared by live preview and export.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use anyhow::{Context, Result};
use zapper_assets::store::AssetStore;
use zapper_core::{Project, SpeechCue, ThemeCatalog};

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

    /// Mix `src` into this buffer at `at` seconds.
    #[allow(clippy::too_many_arguments)]
    pub fn mix(
        &mut self,
        src: &Pcm,
        at: f32,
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
        let mut needed = start.saturating_add(src_frames);
        let limit = if max_seconds > 0.0 {
            (max_seconds * SAMPLE_RATE as f32) as usize
        } else {
            usize::MAX
        };
        if looped && limit != usize::MAX && limit > start {
            needed = limit.min(start + src_frames.max(1) * 1024);
        }
        self.ensure_frames(needed.min(limit.max(needed)));

        let out_frames = self.frames();
        let mut dst = start;
        let mut src_pos = 0usize;
        while dst < out_frames && (max_seconds <= 0.0 || dst < limit) {
            if src_pos >= src_frames {
                if !looped {
                    break;
                }
                src_pos = 0;
            }
            let t = dst as f32 / SAMPLE_RATE as f32;
            let since = t - at;
            let mut g = gain;
            if fade_in > 0.0 && since < fade_in {
                g *= (since / fade_in).clamp(0.0, 1.0);
            }
            if fade_out > 0.0 {
                let total = if max_seconds > 0.0 {
                    max_seconds
                } else {
                    src.duration()
                };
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
            dst += 1;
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
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            &input.to_string_lossy(),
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

/// Cached decoders and mixers.
pub struct AudioMixer {
    decoded: HashMap<String, Arc<Pcm>>,
    speech: HashMap<String, Arc<Pcm>>,
    work_dir: PathBuf,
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

    /// Synthesise speech with espeak-ng.
    pub fn synthesize(&mut self, cue: &SpeechCue) -> Result<Arc<Pcm>> {
        let text = cue.text.trim();
        if text.is_empty() {
            return Ok(Arc::new(Pcm::default()));
        }
        let voice = if cue.voice.trim().is_empty() {
            "en-us".to_string()
        } else {
            cue.voice.clone()
        };
        let speed = (150 + cue.speed).clamp(80, 320);
        let pitch = (50 + cue.pitch).clamp(0, 99);
        let key = format!(
            "{}|{}|{}|{}",
            text, voice, speed, pitch
        );
        if let Some(p) = self.speech.get(&key) {
            return Ok(p.clone());
        }
        std::fs::create_dir_all(&self.work_dir).ok();
        let temp = self.work_dir.join(format!("tts_{}.wav", hash_key(&key)));
        let status = Command::new("espeak-ng")
            .args([
                "-v",
                &voice,
                "-s",
                &speed.to_string(),
                "-p",
                &pitch.to_string(),
                "-w",
                &temp.to_string_lossy(),
                text,
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .context("running espeak-ng (is it installed?)")?;
        if !status.status.success() {
            anyhow::bail!(
                "espeak-ng failed: {}",
                String::from_utf8_lossy(&status.stderr).trim()
            );
        }
        let pcm = Arc::new(run_decode(&temp)?);
        let _ = std::fs::remove_file(&temp);
        self.speech.insert(key, pcm.clone());
        Ok(pcm)
    }

    fn resolve_sound(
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
                    continue;
                };
                let Ok(pcm) = self.decode(&path) else {
                    continue;
                };
                let at = scene_start + sound.start;
                out.mix(
                    &pcm,
                    at,
                    sound.volume.clamp(0.0, 4.0),
                    sound.fade_in.max(0.0),
                    sound.fade_out.max(0.0),
                    sound.duration.max(0.0),
                    sound.looped,
                );
            }
            for actor in &scene.actors {
                for cue in &actor.speech {
                    let at = scene_start + actor.start + cue.time;
                    let pcm = if let Some(file) = cue.audio_file.as_deref() {
                        let path = PathBuf::from(file);
                        if path.is_file() {
                            self.decode(&path).ok()
                        } else {
                            self.synthesize(cue).ok()
                        }
                    } else {
                        self.synthesize(cue).ok()
                    };
                    let Some(pcm) = pcm else {
                        continue;
                    };
                    let max = if cue.duration > 0.0 {
                        cue.duration
                    } else {
                        pcm.duration()
                    };
                    out.mix(&pcm, at, 1.0, 0.0, 0.08, max, false);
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

/// Write a mix to the cache and play it with ffplay.
pub fn preview(mixer: &mut AudioMixer, pcm: &Pcm) -> Result<()> {
    std::fs::create_dir_all(cache_dir()).ok();
    let path = cache_dir().join("preview.wav");
    let _ = mixer;
    pcm.write_wav(&path)?;
    Command::new("ffplay")
        .args([
            "-nodisp",
            "-autoexit",
            "-loglevel",
            "error",
            &path.to_string_lossy(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("starting ffplay (is it installed?)")?;
    Ok(())
}

/// Speak a line immediately (used by the voice preview button).
pub fn preview_speech(cue: &SpeechCue) -> Result<()> {
    let mut mixer = AudioMixer::new();
    let pcm = mixer.synthesize(cue)?;
    preview(&mut mixer, &pcm)
}
