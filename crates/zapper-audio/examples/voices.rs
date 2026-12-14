//! Which original voices still speak? Asks every website, slowly.
//!
//! `cargo run -p zapper-audio --example voices -- [part of a voice id]`

use zapper_assets::online_voices::ONLINE_VOICES;
use zapper_audio::{online, AudioMixer};
use zapper_core::SpeechCue;

fn main() {
    online::allow(true);
    let wanted = std::env::args().nth(1).unwrap_or_default();
    for voice in ONLINE_VOICES.iter().filter(|v| v.id().contains(&wanted)) {
        let cue = SpeechCue { text: "Hello, one two three.".into(), voice: voice.id(), ..Default::default() };
        let mut mixer = AudioMixer::new();
        let seconds = mixer.synthesize(&cue).map_or(0.0, |p| p.duration());
        let problem = mixer.warnings.join("; ");
        println!("{:<36} {seconds:4.1} s  {}", voice.id(), if problem.is_empty() { "ok" } else { &problem });
        std::thread::sleep(std::time::Duration::from_millis(700));
    }
}
