//! Waveforms for the timeline, measured on a background thread.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};

use eframe::egui;
use zapper_audio::AudioMixer;
use zapper_core::SpeechCue;

/// Loudness samples per second of sound.
pub const RATE: f32 = 40.0;

pub enum WaveSource {
    File(PathBuf),
    Speech(Box<SpeechCue>),
}

/// Loudness from 0 to 1, or `None` for a sound that cannot be read.
type Wave = Option<Arc<Vec<f32>>>;

pub struct Waves {
    ready: HashMap<String, Wave>,
    pending: HashSet<String>,
    jobs: mpsc::Sender<(String, WaveSource)>,
    done: mpsc::Receiver<(String, Wave)>,
}

impl Waves {
    pub fn new(ctx: &egui::Context) -> Self {
        let (jobs, job_rx) = mpsc::channel::<(String, WaveSource)>();
        let (done_tx, done) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (key, source) in job_rx {
                let wave = std::panic::catch_unwind(|| measure(source)).unwrap_or(None);
                if done_tx.send((key, wave)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self {
            ready: HashMap::new(),
            pending: HashSet::new(),
            jobs,
            done,
        }
    }

    /// A waveform that was asked for before.
    pub fn ready(&self, key: &str) -> Wave {
        self.ready.get(key).cloned().flatten()
    }

    /// The waveform if it is ready. `source` is only called on first use.
    pub fn get(&mut self, key: &str, source: impl FnOnce() -> Option<WaveSource>) -> Wave {
        while let Ok((key, wave)) = self.done.try_recv() {
            self.pending.remove(&key);
            self.ready.insert(key, wave);
        }
        if let Some(wave) = self.ready.get(key) {
            return wave.clone();
        }
        if !self.pending.contains(key) {
            match source() {
                Some(source) => {
                    self.pending.insert(key.to_string());
                    let _ = self.jobs.send((key.to_string(), source));
                }
                None => {
                    self.ready.insert(key.to_string(), None);
                }
            }
        }
        None
    }
}

fn measure(source: WaveSource) -> Wave {
    // A mixer of its own, so long songs are not kept in memory twice.
    let mut mixer = AudioMixer::new();
    let pcm = match source {
        WaveSource::File(path) => mixer.decode(&path),
        WaveSource::Speech(cue) => mixer.synthesize(&cue),
    }
    .ok()?;
    let seconds = pcm.duration();
    let bars = (seconds * RATE).ceil().max(1.0) as usize;
    let step = (pcm.samples.len() / bars).max(1);
    let mut wave: Vec<f32> = pcm
        .samples
        .chunks(step)
        .map(|c| c.iter().fold(0.0_f32, |m, s| m.max(s.abs())))
        .collect();
    let peak = wave.iter().fold(0.0_f32, |m, s| m.max(*s));
    if peak > 0.001 {
        wave.iter_mut().for_each(|v| *v /= peak);
    }
    Some(Arc::new(wave))
}
