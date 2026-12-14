//! The preview soundtrack: mixed in the background, played in step with the
//! stage.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::process::Child;
use std::sync::{mpsc, Arc, Mutex};

use zapper_assets::store::AssetStore;
use zapper_audio::AudioMixer;
use zapper_core::{Project, ThemeCatalog, VoiceLevels};

struct Mixed {
    /// `None` when the movie has no sound.
    path: Option<PathBuf>,
    warnings: Vec<String>,
    voices: VoiceLevels,
}

type MixResult = Result<Mixed, String>;

enum State {
    Empty,
    Mixing(mpsc::Receiver<MixResult>),
    Ready(Option<PathBuf>),
}

pub struct Soundtrack {
    /// Shared so decoded sounds and spoken lines are reused between mixes.
    mixer: Arc<Mutex<AudioMixer>>,
    key: u64,
    state: State,
    player: Option<Child>,
    /// How mouths move to the voices of the last mix.
    pub voices: Arc<VoiceLevels>,
}

/// Fingerprint of everything that can be heard in a project.
fn audio_key(project: &Project) -> u64 {
    let mut h = DefaultHasher::new();
    project.theme_id.hash(&mut h);
    project.assets_root.hash(&mut h);
    for scene in &project.scenes {
        scene.duration.to_bits().hash(&mut h);
        serde_json::to_string(&scene.sounds)
            .unwrap_or_default()
            .hash(&mut h);
        for actor in &scene.actors {
            if !actor.speech.is_empty() {
                actor.start.to_bits().hash(&mut h);
                serde_json::to_string(&actor.speech)
                    .unwrap_or_default()
                    .hash(&mut h);
            }
        }
    }
    h.finish()
}

impl Soundtrack {
    pub fn new() -> Self {
        Self {
            mixer: Arc::new(Mutex::new(AudioMixer::new())),
            key: 0,
            state: State::Empty,
            player: None,
            voices: Arc::default(),
        }
    }

    /// Start mixing unless the current mix still matches the project.
    pub fn prepare(&mut self, project: &Project, store: &AssetStore, catalog: &Arc<ThemeCatalog>) {
        let key = audio_key(project);
        if key == self.key && !matches!(self.state, State::Empty) {
            return;
        }
        self.stop();
        self.discard();
        self.key = key;
        let (tx, rx) = mpsc::channel();
        self.state = State::Mixing(rx);
        let path = zapper_audio::preview_path()
            .with_file_name(format!("preview-{}-{key:016x}.wav", std::process::id()));
        let (project, store, catalog) = (project.clone(), store.clone(), catalog.clone());
        let mixer = self.mixer.clone();
        std::thread::spawn(move || {
            // A previous mix that panicked must not disable sound for good.
            let mut mixer = mixer.lock().unwrap_or_else(|e| e.into_inner());
            let result = mixer
                .mix_project(&project, &store, &catalog)
                .and_then(|pcm| {
                    if pcm.is_silent() {
                        return Ok(None);
                    }
                    pcm.write_wav(&path)?;
                    Ok(Some(path.clone()))
                })
                .map(|path| Mixed {
                    path,
                    warnings: mixer.warnings.clone(),
                    voices: mixer.levels.clone(),
                })
                .map_err(|e| e.to_string());
            if tx.send(result).is_err() {
                // Superseded by a newer mix.
                let _ = std::fs::remove_file(&path);
            }
        });
    }

    /// Collect a finished mix. Returns any problems worth telling the user.
    pub fn poll(&mut self) -> Vec<String> {
        let State::Mixing(rx) = &self.state else {
            return Vec::new();
        };
        match rx.try_recv() {
            Ok(Ok(mixed)) => {
                self.state = State::Ready(mixed.path);
                self.voices = Arc::new(mixed.voices);
                mixed.warnings
            }
            Ok(Err(e)) => {
                self.state = State::Ready(None);
                vec![format!("The soundtrack could not be mixed: {e}")]
            }
            Err(mpsc::TryRecvError::Empty) => Vec::new(),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.state = State::Ready(None);
                vec!["The soundtrack could not be mixed.".into()]
            }
        }
    }

    /// Mix again the next time it is needed.
    pub fn remix(&mut self) {
        self.stop();
        self.discard();
    }

    pub fn is_mixing(&self) -> bool {
        matches!(self.state, State::Mixing(_))
    }

    pub fn play(&mut self, offset: f32) -> Result<(), String> {
        self.stop();
        if let State::Ready(Some(path)) = &self.state {
            self.player = Some(zapper_audio::play_file(path, offset).map_err(|e| e.to_string())?);
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.player.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn discard(&mut self) {
        if let State::Ready(Some(path)) = std::mem::replace(&mut self.state, State::Empty) {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for Soundtrack {
    fn drop(&mut self) {
        self.stop();
        self.discard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zapper_core::{Scene, SoundClip};

    #[test]
    fn only_audible_edits_need_a_new_mix() {
        let mut p = Project {
            scenes: vec![Scene::default()],
            ..Default::default()
        };
        p.scenes[0].sounds.push(SoundClip::new("a.mp3", "A", 2.0));
        let key = audio_key(&p);
        p.title = "Renamed".into();
        p.scenes[0].camera.zoom = 2.0;
        assert_eq!(audio_key(&p), key);
        p.scenes[0].sounds[0].start = 1.0;
        assert_ne!(audio_key(&p), key);
    }
}
