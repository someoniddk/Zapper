//! Voices and the user's own sounds: text to speech, the microphone, uploaded
//! files and the library they end up in.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Align2, Color32, RichText, Vec2};
use zapper_assets::online_voices::{online_voice, OnlineVoice, Service, ONLINE_VOICES};
use zapper_assets::store::AssetStore;
use zapper_audio::{online, AudioMixer};
use zapper_core::{new_id, SoundClip, SpeechCue};

use crate::app::{Selection, ZapperApp};
use crate::browser::FileBrowser;
use crate::icons::{self, Icon};
use crate::theme::{self, slider, DANGER, MUTED};

const LANGUAGES: &[(&str, &str)] = &[
    ("en-us", "English (US)"),
    ("en-gb", "English (UK)"),
    ("en-gb-scotland", "English (Scottish)"),
    ("en-029", "English (Caribbean)"),
    ("ar", "Arabic"),
    ("cmn", "Chinese"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("hi", "Hindi"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("nb", "Norwegian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("pt-br", "Portuguese (Brazil)"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("es", "Spanish"),
    ("es-419", "Spanish (Latin America)"),
    ("sv", "Swedish"),
    ("tr", "Turkish"),
];

/// Voice groups with espeak-ng's variants. An empty variant is the plain voice.
const VOICES: &[(&str, &[(&str, &str)])] = &[
    (
        "Male",
        &[
            ("", "Standard"),
            ("m1", "Male 1"),
            ("m2", "Male 2"),
            ("m3", "Male 3"),
            ("m4", "Male 4"),
            ("m5", "Male 5"),
            ("m6", "Male 6"),
            ("m7", "Male 7"),
        ],
    ),
    (
        "Female",
        &[
            ("f2", "Female 1"),
            ("f1", "Female 2"),
            ("f3", "Female 3"),
            ("f4", "Female 4"),
            ("f5", "Female 5"),
        ],
    ),
    (
        "Characters",
        &[
            ("grandpa", "Grandpa"),
            ("grandma", "Grandma"),
            ("croak", "Croaky"),
            ("whisper", "Whisper"),
            ("robosoft", "Robot"),
            ("Demonic", "Demon"),
        ],
    ),
];

/// The classic limit for one line.
const LONGEST_LINE: usize = 180;

/// The voice of a character's first line.
const FIRST_VOICE: &str = "joey@readloud.net";

const AUDIO_TYPES: &[&str] = &["mp3", "wav", "ogg", "m4a", "flac", "aac", "opus", "wma"];

fn split_voice(voice: &str) -> (&str, &str) {
    voice.split_once('+').unwrap_or((voice, ""))
}

/// Index of the group and name of a variant.
fn variant(id: &str) -> (usize, &str) {
    VOICES
        .iter()
        .enumerate()
        .find_map(|(g, (_, all))| Some((g, all.iter().find(|(v, _)| *v == id)?.1)))
        .unwrap_or((2, id))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickFor {
    Voice,
    Sound,
}

/// A line being written.
struct Line {
    actor: String,
    /// The line being changed, or `None` for a new one.
    index: Option<usize>,
    cue: SpeechCue,
}

/// A line whose voice is being made by a website.
struct Waiting {
    line: Line,
    result: mpsc::Receiver<Spoken>,
}

/// Length of the line, and what went wrong.
type Spoken = (Option<f32>, Vec<String>);

/// How long a line takes to say.
fn measure(cue: &SpeechCue) -> Spoken {
    let mut mixer = AudioMixer::new();
    match mixer.synthesize(cue) {
        Ok(pcm) => (Some(pcm.duration()), mixer.warnings),
        Err(e) => (None, vec![format!("The line could not be spoken: {e}")]),
    }
}

struct Recording {
    child: Child,
    path: PathBuf,
    since: Instant,
}

pub struct VoiceUi {
    line: Option<Line>,
    waiting: Option<Waiting>,
    recording: Option<Recording>,
    picking: Option<PickFor>,
    accounts: Accounts,
    browser: FileBrowser,
    pub show_library: bool,
    /// Files and lengths of each library folder.
    files: HashMap<&'static str, Vec<(PathBuf, Option<f32>)>>,
}

impl Default for VoiceUi {
    fn default() -> Self {
        Self {
            line: None,
            waiting: None,
            recording: None,
            picking: None,
            accounts: Accounts::default(),
            browser: FileBrowser::new(AUDIO_TYPES),
            show_library: false,
            files: HashMap::new(),
        }
    }
}

fn folder(name: &str) -> PathBuf {
    AssetStore::app_data_dir().join(name)
}

/// A file's name as a title.
pub fn file_title(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().replace('_', " "))
        .unwrap_or_default()
}

pub fn seconds_of(path: &Path) -> anyhow::Result<f32> {
    Ok(AudioMixer::new().decode(path)?.duration())
}

/// Copy a file into a library folder without replacing another one.
fn keep_file(from: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let dir = folder(name);
    std::fs::create_dir_all(&dir)?;
    if from.parent() == Some(dir.as_path()) {
        return Ok(from.to_path_buf());
    }
    let stem = from.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let ext = from.extension().unwrap_or_default().to_string_lossy().to_string();
    let to = (1..)
        .map(|n| match n {
            1 => dir.join(format!("{stem}.{ext}")),
            n => dir.join(format!("{stem} {n}.{ext}")),
        })
        .find(|p| !p.exists())
        .expect("an unused file name exists");
    std::fs::copy(from, &to)?;
    Ok(to)
}

impl VoiceUi {
    pub fn pick_file(&mut self, purpose: PickFor) {
        self.picking = Some(purpose);
        self.browser.open(None);
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// The user's own files, newest first.
    pub fn library(&mut self, name: &'static str) -> Vec<(PathBuf, Option<f32>)> {
        self.files
            .entry(name)
            .or_insert_with(|| {
                let mut found: Vec<_> = std::fs::read_dir(folder(name))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| {
                        e.path().extension().is_some_and(|x| {
                            AUDIO_TYPES.iter().any(|t| x.eq_ignore_ascii_case(t))
                        })
                    })
                    .map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.path()))
                    .collect();
                found.sort_by(|a, b| b.0.cmp(&a.0));
                found.into_iter().map(|(_, p)| (p, None)).collect()
            })
            .clone()
    }

    fn start_recording(&mut self) -> Result<(), String> {
        let dir = folder("voices");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = (1..)
            .map(|n| dir.join(format!("Recording {n}.wav")))
            .find(|p| !p.exists())
            .expect("an unused file name exists");
        // Whichever recorder the system has.
        let tools: [(&str, &[&str]); 3] = [
            ("pw-record", &["--rate", "44100", "--channels", "1"]),
            ("parecord", &["--file-format=wav", "--rate=44100", "--channels=1"]),
            ("arecord", &["-q", "-f", "S16_LE", "-r", "44100", "-c", "1"]),
        ];
        for (tool, args) in tools {
            let started = Command::new(tool)
                .args(args)
                .arg(&path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(child) = started {
                self.recording = Some(Recording {
                    child,
                    path,
                    since: Instant::now(),
                });
                return Ok(());
            }
        }
        Err("No recorder found. Install pipewire-utils or alsa-utils.".into())
    }

    /// Stop the microphone and return the file.
    pub fn stop_recording(&mut self) -> Option<PathBuf> {
        let mut r = self.recording.take()?;
        // An interrupt lets the recorder finish the file properly.
        let _ = Command::new("kill")
            .args(["-INT", &r.child.id().to_string()])
            .status();
        let asked = Instant::now();
        while asked.elapsed().as_millis() < 1500 {
            if matches!(r.child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = r.child.kill();
        let _ = r.child.wait();
        self.files.remove("voices");
        // A recorder without a microphone leaves only an empty file.
        if std::fs::metadata(&r.path).map_or(0, |m| m.len()) < 1000 {
            let _ = std::fs::remove_file(&r.path);
        }
        Some(r.path)
    }
}

impl Drop for VoiceUi {
    fn drop(&mut self) {
        let _ = self.stop_recording();
    }
}

/// Plays one sound at a time for listening to it. Everything slow happens on
/// its own thread.
#[derive(Default)]
pub struct Audition {
    key: String,
    /// Shared with the thread that plays the current sound.
    now: Arc<Mutex<Option<Child>>>,
    done: Option<mpsc::Receiver<()>>,
}

impl Audition {
    pub fn is_playing(&mut self, key: &str) -> bool {
        if let Some(done) = &self.done {
            if !matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                self.done = None;
            }
        }
        self.done.is_some() && self.key == key
    }

    pub fn stop(&mut self) {
        self.done = None;
        // The old thread keeps its own slot, so it can never touch a new sound.
        let old = std::mem::take(&mut self.now);
        if let Ok(mut slot) = old.lock() {
            if let Some(child) = slot.as_mut() {
                let _ = child.kill();
            }
        };
    }

    fn play(
        &mut self,
        key: &str,
        ctx: &egui::Context,
        volume: f32,
        make: impl FnOnce(&mut AudioMixer) -> anyhow::Result<Arc<zapper_audio::Pcm>> + Send + 'static,
    ) {
        self.stop();
        self.key = key.to_string();
        let (tx, rx) = mpsc::channel::<()>();
        self.done = Some(rx);
        let (slot, ctx) = (self.now.clone(), ctx.clone());
        let path = zapper_audio::preview_path().with_file_name(format!("listen-{}.wav", new_id("")));
        std::thread::spawn(move || {
            let made = make(&mut AudioMixer::new()).and_then(|pcm| {
                let mut pcm = (*pcm).clone();
                pcm.samples.iter_mut().for_each(|s| *s *= volume);
                pcm.limit();
                pcm.write_wav(&path)
            });
            // Stopped again before it was ready: only this thread holds the slot.
            if made.is_ok() && Arc::strong_count(&slot) > 1 {
                if let (Ok(child), Ok(mut s)) = (zapper_audio::play_file(&path, 0.0), slot.lock()) {
                    *s = Some(child);
                }
                loop {
                    let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
                    match s.as_mut().map(Child::try_wait) {
                        Some(Ok(None)) if Arc::strong_count(&slot) > 1 => {}
                        _ => {
                            if let Some(mut child) = s.take() {
                                let _ = child.kill();
                                let _ = child.wait();
                            }
                            break;
                        }
                    }
                    drop(s);
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
            }
            let _ = std::fs::remove_file(&path);
            drop(tx);
            ctx.request_repaint();
        });
    }

    pub fn play_file(&mut self, key: &str, path: PathBuf, volume: f32, ctx: &egui::Context) {
        self.play(key, ctx, volume, move |m| m.decode(&path));
    }

    pub fn play_line(&mut self, key: &str, cue: &SpeechCue, ctx: &egui::Context) {
        let cue = cue.clone();
        self.play(key, ctx, cue.volume, move |m| match &cue.audio_file {
            Some(file) => m.decode(Path::new(file)),
            None => m.synthesize(&cue),
        }
        .map(|whole| {
            let mut part = zapper_audio::Pcm::default();
            let length = if cue.estimate { 0.0 } else { cue.duration };
            part.mix(&whole, 0.0, cue.trim, 1.0, 0.0, 0.0, length, false);
            Arc::new(part)
        }));
    }

    /// A timeline sound, cropped and faded, from some way into it.
    pub fn play_clip(&mut self, key: &str, path: PathBuf, clip: &SoundClip, from: f32, ctx: &egui::Context) {
        let clip = clip.clone();
        self.play(key, ctx, clip.volume, move |m| {
            let whole = m.decode(&path)?;
            let mut part = zapper_audio::Pcm::default();
            let (fade_in, fade_out) = (clip.fade_in, clip.fade_out);
            part.mix(&whole, 0.0, clip.trim, 1.0, fade_in, fade_out, clip.duration, clip.looped);
            let skip = (from.max(0.0) * zapper_audio::SAMPLE_RATE as f32) as usize * 2;
            part.samples.drain(..skip.min(part.samples.len()));
            Ok(Arc::new(part))
        });
    }
}

impl Drop for Audition {
    fn drop(&mut self) {
        self.stop();
    }
}

impl ZapperApp {
    /// The VOICE tab of a character.
    pub(crate) fn voice_tab(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(actor) = self.scene().actor(id) else {
            return;
        };
        let lines = actor.speech.clone();
        crate::tray::scroll(ui, "voice", |ui| {
            let mut remove = None;
            let mut edit = None;
            for (i, cue) in lines.iter().enumerate() {
                egui::Frame::default()
                    .fill(theme::CARD)
                    .corner_radius(4)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let text = match (&cue.audio_file, cue.text.is_empty()) {
                            (Some(f), true) => file_title(Path::new(f)),
                            (None, true) => "(silent)".into(),
                            _ => cue.text.clone(),
                        };
                        ui.label(RichText::new(text).size(13.0));
                        ui.horizontal(|ui| {
                            let key = format!("line:{id}:{i}");
                            let on = self.audition.is_playing(&key);
                            let icon = if on { Icon::Pause } else { Icon::Play };
                            if icons::button(ui, icon, true, "Listen").clicked() {
                                if on {
                                    self.audition.stop();
                                } else {
                                    self.audition.play_line(&key, cue, ui.ctx());
                                }
                            }
                            if icons::button(ui, Icon::Pencil, true, "Change this line").clicked() {
                                edit = Some(i);
                            }
                            if icons::button(ui, Icon::Trash, true, "Remove this line").clicked() {
                                remove = Some(i);
                            }
                            theme::muted(ui, format!("at {:.1} s", cue.time));
                        });
                        let line = self
                            .scene_mut()
                            .actor_mut(id)
                            .and_then(|a| a.speech.get_mut(i));
                        let Some(line) = line else { return };
                        let mut changed = false;
                        egui::Grid::new(("line", i)).num_columns(2).show(ui, |ui| {
                            changed |= seconds(ui, "Starts at", &mut line.time, 0.0);
                            changed |= seconds(ui, "Length", &mut line.duration, 0.1);
                            ui.label("Volume");
                            changed |= ui.add(slider(&mut line.volume, 0.0..=2.0)).changed();
                            ui.end_row();
                        });
                        let bubble = "Show the words in a speech bubble";
                        changed |= ui.checkbox(&mut line.show_bubble, bubble).changed();
                        if changed {
                            self.mark_dirty();
                        }
                    });
            }
            if let Some(i) = remove {
                if let Some(a) = self.scene_mut().actor_mut(id) {
                    a.speech.remove(i);
                }
                self.audition.stop();
                self.mark_dirty();
            }
            if let Some(i) = edit {
                let cue = lines[i].clone();
                self.voice.line = Some(Line {
                    actor: id.into(),
                    index: Some(i),
                    cue,
                });
            }
            ui.add_space(4.0);
            ui.vertical_centered(|ui| {
                let hint = if lines.is_empty() {
                    "Choose an option below to add a voice"
                } else {
                    "Add another line"
                };
                ui.label(RichText::new(hint).color(MUTED));
            });
            if let Some(r) = &self.voice.recording {
                let time = r.since.elapsed().as_secs_f32();
                ui.label(RichText::new(format!("● Recording  {time:.1} s")).color(DANGER).size(15.0));
                if ui.add(theme::accent_button("STOP RECORDING")).clicked() {
                    if let Some(path) = self.voice.stop_recording() {
                        self.add_recorded_line(id, &path);
                    }
                }
                let soon = std::time::Duration::from_millis(100);
                ui.ctx().request_repaint_after(soon);
                return;
            }
            let wide = |ui: &mut egui::Ui, icon: Icon, name: &str| {
                let size = Vec2::new(ui.available_width(), 36.0);
                let r = ui.add_sized(size, theme::teal_button(name));
                let spot = r.rect.left_center() + Vec2::new(20.0, 0.0);
                let spot = egui::Rect::from_center_size(spot, Vec2::splat(18.0));
                icons::paint(ui.painter(), icon, spot, Color32::WHITE);
                r.clicked()
            };
            if wide(ui, Icon::Mic, "MIC RECORDING") {
                self.audition.stop();
                if let Err(e) = self.voice.start_recording() {
                    self.set_status(e);
                }
            }
            if wide(ui, Icon::Upload, "UPLOAD FILE") {
                self.voice.pick_file(PickFor::Voice);
            }
            if wide(ui, Icon::Library, "YOUR LIBRARY") {
                self.voice.show_library = true;
            }
            if wide(ui, Icon::Speak, "TEXT-TO-SPEECH") {
                self.new_line(id);
            }
        });
    }

    /// Open the text to speech window for a new line at the playhead.
    pub(crate) fn new_line(&mut self, id: &str) {
        let local = self.local_time();
        let Some(actor) = self.scene().actor(id) else {
            return;
        };
        let last = actor.speech.last().cloned().unwrap_or_else(|| {
            let mut first = SpeechCue::default();
            if online::allowed() {
                first.voice = FIRST_VOICE.into();
            }
            first
        });
        // Follow on after what is already being said.
        let mut time = (local - actor.start).max(0.0);
        for s in &actor.speech {
            if time >= s.time - 0.05 && time < s.time + s.duration {
                time = s.time + s.duration;
            }
        }
        self.voice.line = Some(Line {
            actor: id.into(),
            index: None,
            cue: SpeechCue {
                time,
                voice: last.voice,
                pitch: last.pitch,
                speed: last.speed,
                volume: last.volume,
                show_bubble: last.show_bubble && !actor.speech.is_empty(),
                ..Default::default()
            },
        });
    }

    fn add_recorded_line(&mut self, id: &str, path: &Path) {
        let seconds = match seconds_of(path) {
            Ok(s) if s > 0.05 => s,
            _ => {
                self.set_status("There is no sound in that. Is the microphone connected?");
                return;
            }
        };
        let cue = SpeechCue {
            duration: seconds,
            audio_file: Some(path.display().to_string()),
            estimate: false,
            show_bubble: false,
            ..Default::default()
        };
        self.new_line(id);
        if let Some(line) = self.voice.line.take() {
            let time = line.cue.time;
            self.finish_line(Line {
                cue: SpeechCue { time, ..cue },
                ..line
            });
        }
    }

    /// Put a finished line into the scene, making room for it.
    fn finish_line(&mut self, line: Line) {
        let Some(actor) = self.scene_mut().actor_mut(&line.actor) else {
            return;
        };
        match line.index {
            Some(i) if i < actor.speech.len() => actor.speech[i] = line.cue,
            _ => actor.speech.push(line.cue),
        }
        self.make_room(self.scene_index, crate::edit::speech_end(self.scene()));
        self.mark_dirty();
    }

    #[cfg(test)]
    pub(crate) fn say(&mut self, id: &str, text: &str) {
        self.new_line(id);
        let mut line = self.voice.line.take().expect("the window is open");
        line.cue.text = text.into();
        self.speak(line);
    }

    pub(crate) fn voice_windows(&mut self, ctx: &egui::Context) {
        self.waiting_window(ctx);
        self.line_window(ctx);
        self.upload_window(ctx);
        self.library_window(ctx);
    }

    fn line_window(&mut self, ctx: &egui::Context) {
        let Some(mut line) = self.voice.line.take() else {
            return;
        };
        let (mut open, mut add, mut cancel) = (true, false, false);
        let new = line.index.is_none();
        egui::Window::new(if new { "Add Text-to-Speech Voice" } else { "Change this line" })
            .id(egui::Id::new("tts"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size([440.0, 300.0])
            .show(ctx, |ui| {
                let cue = &mut line.cue;
                if cue.audio_file.is_some() {
                    theme::muted(ui, "A recorded voice. The words below only show in its bubble.");
                }
                let count = cue.text.chars().count();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Line").strong());
                    // Their websites refuse longer lines.
                    let voice = online_voice(&cue.voice).filter(|_| cue.audio_file.is_none());
                    let most = voice.map_or(LONGEST_LINE, |v| v.service.limit().min(LONGEST_LINE));
                    let left = most as i32 - count as i32;
                    ui.label(
                        RichText::new(format!("{left} characters left"))
                            .size(12.0)
                            .color(if left < 0 { DANGER } else { MUTED }),
                    );
                });
                let field = ui.add(
                    egui::TextEdit::multiline(&mut cue.text)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .hint_text("What does this character say?"),
                );
                if new && count == 0 && ctx.memory(|m| m.focused().is_none()) {
                    field.request_focus();
                }
                if cue.audio_file.is_none() {
                    voice_choice(ui, cue);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let can = !cue.text.trim().is_empty() || cue.audio_file.is_some();
                    let on = self.audition.is_playing("tts");
                    let icon = if on { Icon::Pause } else { Icon::Play };
                    if icons::round_button(ui, icon, can, "Listen").clicked() {
                        if on {
                            self.audition.stop();
                        } else {
                            let trial = SpeechCue { estimate: true, ..cue.clone() };
                            self.audition.play_line("tts", &trial, ctx);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let name = if new { "ADD VOICE" } else { "DONE" };
                        add = ui.add_enabled(can, theme::accent_button(name)).clicked();
                        cancel = ui.button("CANCEL").clicked();
                    });
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if cancel || !open {
            self.audition.stop();
            return;
        }
        if !add {
            self.voice.line = Some(line);
            return;
        }
        self.audition.stop();
        self.speak(line);
    }

    /// Put a line of text to speech into the scene.
    fn speak(&mut self, mut line: Line) {
        if line.cue.audio_file.is_none() {
            // As long as it takes to say, so it is never rushed or cut off.
            line.cue.estimate = true;
            (line.cue.trim, line.cue.whole) = (0.0, None);
            let original = online_voice(&line.cue.voice);
            if original.is_some_and(|v| (online::allowed() || v.service.is_local()) && online::has_voice(v) && !online::is_kept(v, &line.cue.text)) {
                let (tx, result) = mpsc::channel();
                let cue = line.cue.clone();
                std::thread::spawn(move || tx.send(measure(&cue)));
                self.voice.waiting = Some(Waiting { line, result });
                return;
            }
            let spoken = measure(&line.cue);
            self.spoken(line, spoken);
            return;
        }
        self.finish_line(line);
    }

    fn spoken(&mut self, mut line: Line, (seconds, problems): Spoken) {
        if let Some(seconds) = seconds {
            line.cue.duration = seconds;
        }
        line.cue.estimate = false;
        for problem in problems {
            self.set_status(problem);
        }
        self.finish_line(line);
    }

    /// Wait for a website without holding up the rest of the window.
    fn waiting_window(&mut self, ctx: &egui::Context) {
        let Some(waiting) = self.voice.waiting.take() else {
            return;
        };
        match waiting.result.try_recv() {
            Ok(spoken) => return self.spoken(waiting.line, spoken),
            Err(mpsc::TryRecvError::Disconnected) => {
                return self.spoken(waiting.line, (None, vec!["The line could not be spoken.".into()]));
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        egui::Window::new("Making the voice…")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    let voice = online_voice(&waiting.line.cue.voice);
                    let site = voice.map_or("the website", |v| v.service.name());
                    ui.label(format!("Waiting for {site}"));
                });
                cancel |= ui.button("CANCEL").clicked();
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        if cancel {
            // Back to the words, so nothing typed is lost.
            self.voice.line = Some(waiting.line);
        } else {
            self.voice.waiting = Some(waiting);
        }
    }

    fn upload_window(&mut self, ctx: &egui::Context) {
        let Some(purpose) = self.voice.picking else {
            return;
        };
        let mut open = true;
        let mut chosen = None;
        egui::Window::new("Upload a sound file")
            .open(&mut open)
            .collapsible(false)
            .default_size([520.0, 420.0])
            .show(ctx, |ui| chosen = self.voice.browser.ui(ui));
        if !open {
            self.voice.picking = None;
        }
        let Some(path) = chosen else { return };
        self.voice.picking = None;
        let name = match purpose {
            PickFor::Voice => "voices",
            PickFor::Sound => "sounds",
        };
        let kept = seconds_of(&path).and_then(|_| keep_file(&path, name));
        self.voice.files.remove(name);
        match (kept, purpose, self.selected.clone()) {
            (Err(e), ..) => self.set_status(format!("That file cannot be used: {e}")),
            (Ok(p), PickFor::Voice, Selection::Actor(id)) => self.add_recorded_line(&id, &p),
            (Ok(p), PickFor::Sound, _) => {
                self.add_item(crate::tray::TrayItem::OwnSound(p), None);
            }
            (Ok(p), ..) => self.set_status(format!("Added {} to your library.", file_title(&p))),
        }
    }

    fn library_window(&mut self, ctx: &egui::Context) {
        let Selection::Actor(id) = self.selected.clone() else {
            self.voice.show_library = false;
            return;
        };
        if !self.voice.show_library {
            return;
        }
        let mut open = true;
        let mut chosen = None;
        egui::Window::new("Your library")
            .open(&mut open)
            .collapsible(false)
            .default_size([380.0, 360.0])
            .show(ctx, |ui| {
                let files = self.voice.library("voices");
                if files.is_empty() {
                    theme::muted(ui, "Voices you record or upload are kept here.");
                }
                crate::tray::scroll(ui, "voice_files", |ui| {
                    for (path, seconds) in files {
                        let key = path.display().to_string();
                        let title = file_title(&path);
                        let row = self.sound_row(ui, &key, &title, seconds, |_| Some(path.clone()));
                        if row.clicked() {
                            chosen = Some(path);
                        }
                    }
                });
            });
        self.voice.show_library = open && chosen.is_none();
        if let Some(path) = chosen {
            self.add_recorded_line(&id, &path);
        }
    }
}

fn seconds(ui: &mut egui::Ui, name: &str, value: &mut f32, least: f32) -> bool {
    ui.label(name);
    let field = egui::DragValue::new(value)
        .speed(0.05)
        .range(least..=600.0)
        .clamp_existing_to_range(false)
        .suffix(" s");
    let changed = ui.add(field).changed();
    ui.end_row();
    changed
}

/// Voice, pitch and speed of a spoken line.
fn voice_choice(ui: &mut egui::Ui, cue: &mut SpeechCue) {
    let original = online_voice(&cue.voice);
    ui.horizontal(|ui| {
        for (title, online) in [("Original voices", true), ("Offline voices", false)] {
            let on = original.is_some() == online;
            if ui.selectable_label(on, title).clicked() && !on {
                cue.voice = match original {
                    Some(voice) => voice.stand_in(),
                    None => FIRST_VOICE.into(),
                };
            }
        }
    });
    match online_voice(&cue.voice) {
        Some(voice) => original_choice(ui, voice, &mut cue.voice),
        None => offline_choice(ui, cue),
    }
    egui::Grid::new("tts_tone").num_columns(2).show(ui, |ui| {
        ui.label("Pitch");
        ui.add(slider(&mut cue.pitch, -40..=40));
        ui.end_row();
        ui.label("Speed");
        ui.add(slider(&mut cue.speed, -60..=60));
        ui.end_row();
        ui.label("Volume");
        ui.add(slider(&mut cue.volume, 0.0..=2.0));
        ui.end_row();
    });
}

/// Voices that can be spoken here, and the one that is chosen.
fn offered(chosen: &'static OnlineVoice) -> impl Iterator<Item = &'static OnlineVoice> {
    ONLINE_VOICES.iter().filter(move |v| online::has_voice(v) || v.id() == chosen.id())
}

/// Language and name of a voice from the classic studio.
fn original_choice(ui: &mut egui::Ui, voice: &'static OnlineVoice, id: &mut String) {
    let language = voice.language_name();
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("tts_original_language")
            .selected_text(language)
            .width(170.0)
            .height(300.0)
            .show_ui(ui, |ui| {
                let mut names: Vec<&str> = Vec::new();
                for v in offered(voice) {
                    let name = v.language_name();
                    if !names.contains(&name) {
                        names.push(name);
                        if ui.selectable_label(name == language, name).clicked() && name != language {
                            *id = v.id();
                        }
                    }
                }
            });
        egui::ComboBox::from_id_salt("tts_original")
            .selected_text(voice.name)
            .width(170.0)
            .height(300.0)
            .show_ui(ui, |ui| {
                for (gender, title) in [("F", "Female"), ("M", "Male")] {
                    let mut any = false;
                    for v in offered(voice) {
                        if v.gender != gender || v.language_name() != language {
                            continue;
                        }
                        if !any {
                            theme::muted(ui, title);
                            any = true;
                        }
                        // Two companies can have a voice of the same name.
                        let label = format!("{}  ·  {}", v.name, v.service.name());
                        if ui.selectable_label(v.id() == voice.id(), label).clicked() {
                            *id = v.id();
                        }
                    }
                }
            });
    });
    let site = voice.service.name();
    theme::muted(
        ui,
        if voice.service.is_local() && online::has_voice(voice) {
            "Spoken by Cepstral on this computer. Nothing is sent.".into()
        } else if voice.service.is_local() {
            "This voice of Cepstral is not installed, so espeak-ng speaks instead.".into()
        } else if !online::usable(voice.service) {
            format!("{site} needs your own account (see Settings). Until then espeak-ng speaks instead.")
        } else if voice.service == Service::Polly && !online::signed_in(Service::Polly) && online::allowed() {
            "One of Amazon's voices through NextUp's free demo: your words are sent there. \
             Offline, espeak-ng speaks instead."
                .into()
        } else if online::allowed() {
            format!("Spoken by {site}: your words are sent there. Offline, espeak-ng speaks instead.")
        } else {
            "Original voices are switched off in the settings, so espeak-ng speaks instead.".into()
        },
    );
}

/// Language and voice of espeak-ng.
fn offline_choice(ui: &mut egui::Ui, cue: &mut SpeechCue) {
    let voice = cue.voice.clone();
    let (language, id) = split_voice(&voice);
    let (group, name) = variant(id);
    let mut pick: Option<String> = None;
    let join = |language: &str, id: &str| match id {
        "" => language.to_string(),
        id => format!("{language}+{id}"),
    };
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("tts_group")
            .selected_text(VOICES[group].0)
            .width(90.0)
            .show_ui(ui, |ui| {
                for (i, (title, all)) in VOICES.iter().enumerate() {
                    if ui.selectable_label(i == group, *title).clicked() && i != group {
                        pick = Some(join(language, all[0].0));
                    }
                }
            });
        let shown = LANGUAGES
            .iter()
            .find(|(l, _)| *l == language)
            .map_or(language, |(_, n)| n);
        egui::ComboBox::from_id_salt("tts_language")
            .selected_text(shown)
            .width(160.0)
            .height(300.0)
            .show_ui(ui, |ui| {
                for (l, title) in LANGUAGES {
                    if ui.selectable_label(*l == language, *title).clicked() {
                        pick = Some(join(l, id));
                    }
                }
            });
        egui::ComboBox::from_id_salt("tts_voice")
            .selected_text(name)
            .width(110.0)
            .show_ui(ui, |ui| {
                for (v, title) in VOICES[group].1 {
                    if ui.selectable_label(*v == id, *title).clicked() {
                        pick = Some(join(language, v));
                    }
                }
            });
    });
    if let Some(voice) = pick {
        cue.voice = voice;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_on_offer_exists() {
        let Ok(out) = Command::new("espeak-ng").arg("--version").output() else {
            return;
        };
        assert!(out.status.success());
        let speaks = |voice: &str| {
            let out = Command::new("espeak-ng")
                .args(["-q", "-v", voice, "--stdout", "a"])
                .output()
                .unwrap();
            out.status.success() && out.stderr.is_empty()
        };
        for (language, _) in LANGUAGES {
            assert!(speaks(language), "{language}");
        }
        for (v, _) in VOICES.iter().flat_map(|(_, all)| *all) {
            assert!(v.is_empty() || speaks(&format!("en-us+{v}")), "{v}");
        }
    }

    #[test]
    fn imported_voices_are_recognised() {
        assert_eq!(split_voice("en-us+f2"), ("en-us", "f2"));
        assert_eq!(variant("f2"), (1, "Female 1"));
        assert_eq!(variant(""), (0, "Standard"));
    }
}

/// How to connect a service: its name, what to type in (and whether that is a
/// secret), and where to get it.
type Connection = (Service, &'static str, &'static [(&'static str, bool)], &'static str);
const CONNECTIONS: [Connection; 4] = [
    (Service::Acapela, "Acapela Cloud", &[("E-mail", false), ("Password", true)], "https://www.acapela-cloud.com/"),
    (
        Service::Vocalware,
        "Vocalware (Oddcast)",
        &[("Account ID", false), ("API ID", false), ("Secret phrase", true)],
        "https://www.vocalware.com/",
    ),
    (
        Service::Polly,
        "Amazon Polly (Ivona)",
        &[("Access key ID", false), ("Secret access key", true)],
        "https://aws.amazon.com/polly/",
    ),
    (Service::ISpeech, "iSpeech", &[("API key", true)], "https://www.ispeech.org/developers"),
];

/// What is typed into the settings for voices that need an account.
#[derive(Default)]
pub(crate) struct Accounts {
    typed: HashMap<Service, Vec<String>>,
    signing_in: Option<mpsc::Receiver<Result<(), String>>>,
    note: Option<(Service, String)>,
}

impl ZapperApp {
    /// The part of the settings for the user's own voice accounts.
    pub(crate) fn voice_accounts(&mut self, ui: &mut egui::Ui) {
        if let Some(answer) = self.voice.accounts.signing_in.as_ref().map(|r| r.try_recv()) {
            let done = match answer {
                Ok(Ok(())) => Some(None),
                Ok(Err(e)) => Some(Some(e)),
                Err(mpsc::TryRecvError::Disconnected) => Some(Some("Signing in failed.".into())),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(problem) = done {
                self.voice.accounts.signing_in = None;
                self.voice.accounts.note = problem.map(|e| (Service::Acapela, e));
                self.soundtrack.remix();
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        let count = |service| ONLINE_VOICES.iter().filter(|v| v.service == service).count();
        theme::muted(ui, "More original voices, with your own account at the company. The key stays on this computer.");
        for (service, title, fields, website) in CONNECTIONS {
            let form = &mut self.voice.accounts;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong());
                theme::muted(ui, format!("{} voices", count(service)));
                ui.hyperlink_to("Website", website);
            });
            if service == Service::Polly && !online::signed_in(service) {
                theme::muted(
                    ui,
                    "These voices already work for free through NextUp's demo. An account is optional, \
                     for Amazon's own neural voices.",
                );
            }
            let mut result = None;
            if online::signed_in(service) {
                ui.horizontal(|ui| {
                    ui.label("Connected");
                    if ui.button("Disconnect").clicked() {
                        result = Some(online::set_key(service, None));
                    }
                });
            } else {
                let typed = form.typed.entry(service).or_insert_with(|| vec![String::new(); fields.len()]);
                let width = (ui.available_width() - 16.0) / fields.len() as f32 - 6.0;
                ui.horizontal(|ui| {
                    for ((hint, secret), text) in fields.iter().zip(typed.iter_mut()) {
                        ui.add(egui::TextEdit::singleline(text).hint_text(*hint).password(*secret).desired_width(width));
                    }
                });
                let ready = typed.iter().all(|t| !t.trim().is_empty());
                if service == Service::Acapela && form.signing_in.is_some() {
                    ui.spinner();
                } else if ui.add_enabled(ready, egui::Button::new("Connect")).clicked() {
                    let parts = std::mem::take(typed);
                    form.typed.remove(&service);
                    form.note = None;
                    if service == Service::Acapela {
                        let (tx, rx) = mpsc::channel();
                        std::thread::spawn(move || {
                            tx.send(online::sign_in_to_acapela(&parts[0], &parts[1]).map_err(|e| format!("{e:#}")))
                        });
                        form.signing_in = Some(rx);
                    } else {
                        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                        result = Some(online::set_key(service, Some(&parts)));
                    }
                }
            }
            if let Some(result) = result {
                form.note = result.err().map(|e| (service, format!("{e:#}")));
                self.soundtrack.remix();
            }
            let note = self.voice.accounts.note.as_ref().filter(|n| n.0 == service);
            if let Some((_, text)) = note {
                ui.label(RichText::new(text).color(DANGER).size(12.0));
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Cepstral").strong());
            let installed = ONLINE_VOICES.iter().filter(|v| v.service == Service::Cepstral && online::has_voice(v)).count();
            theme::muted(ui, if installed > 0 { format!("{installed} voices installed") } else { "not installed".into() });
            ui.hyperlink_to("Website", "https://www.cepstral.com/en/personal/linux");
        });
        theme::muted(
            ui,
            "Its website no longer gives out sounds, so Zapper uses Cepstral's own program for Linux, \
             also offline. Voices installed in /opt/swift show up by themselves. Sharing videos with them \
             needs Cepstral's licence for that.",
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("VoiceForge").strong());
            ui.hyperlink_to("Website", "https://www.voiceforge.com/plans.html");
        });
        theme::muted(
            ui,
            "Other programs cannot use it. With a plan that has downloads, save a line there and add it \
             to a character with UPLOAD FILE.",
        );
    }
}
