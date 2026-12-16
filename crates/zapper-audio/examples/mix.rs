//! Build a test audio mix (one sound effect + one TTS line).
//!
//! Usage: cargo run -p zapper-audio --example mix -- [sound-id] [out.wav]

use zapper_assets::catalog::CatalogCache;
use zapper_assets::store::AssetStore;
use zapper_audio::AudioMixer;
use zapper_core::{Actor, Project, Scene, SoundClip, SpeechCue};

fn main() {
    let mut args = std::env::args().skip(1);
    let sound_id = args
        .next()
        .unwrap_or_else(|| "116_short_turn_back_around_0061.mp3".into());
    let out = args.next().unwrap_or_else(|| "/tmp/opencode/mix.wav".into());
    let store = AssetStore::require_default().expect("store");
    let catalogs = CatalogCache::new(store.clone());
    let catalog = catalogs.get("custom").expect("catalog");
    let mut project = Project::default();
    let mut scene = Scene {
        duration: 6.0,
        ..Default::default()
    };
    scene
        .sounds
        .push(SoundClip::new(sound_id, "Test sound", 2.5));
    let mut actor = Actor {
        id: "actor_test".into(),
        character_id: "nobody".into(),
        name: "Speaker".into(),
        x: 275.0,
        y: 330.0,
        scale: 1.0,
        rotation: 0.0,
        flip: false,
        opacity: 1.0,
        stretch: 1.0,
        layer: 1,
        start: 0.0,
        duration: 0.0,
        cues: Vec::new(),
        speech: Vec::new(),
        hidden: false,
        locked: false,
        anchor: zapper_core::ActorAnchor::Feet,
        motion: None,
        look_at_camera: false,
        held: None,
        worn: None,
        enter: None,
        exit: None,
    };
    actor.speech.push(SpeechCue {
        time: 1.0,
        duration: 4.0,
        text: "Hello from Zapper! This is a test of the offline speech engine.".into(),
        voice: "en-us".into(),
        pitch: 0,
        speed: 0,
        audio_file: None,
        estimate: false,
        show_bubble: true,
        volume: 1.0,
        ..Default::default()
    });
    scene.actors.push(actor);
    project.scenes = vec![scene];

    let mut mixer = AudioMixer::new();
    let pcm = mixer.mix_project(&project, &store, &catalog).expect("mix");
    pcm.write_wav(std::path::Path::new(&out)).expect("wav");
    println!(
        "wrote {out} duration={:.2}s silent={}",
        pcm.duration(),
        pcm.is_silent()
    );
}
