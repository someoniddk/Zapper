//! Render a small test project to MP4.
//!
//! Usage: cargo run -p zapper-export --example export -- [theme] [out.mp4]

use std::sync::Arc;

use zapper_assets::catalog::{default_character, CatalogCache};
use zapper_assets::store::AssetStore;
use zapper_core::{Actor, Bubble, Project, Scene, SceneBackground, SoundClip, SpeechCue};
use zapper_export::{export_project, ExportOptions};
use zapper_render::StageRenderer;

fn main() {
    let mut args = std::env::args().skip(1);
    let theme = args.next().unwrap_or_else(|| "custom".into());
    let out = args
        .next()
        .unwrap_or_else(|| "/tmp/opencode/zapper_test.mp4".into());
    let store = AssetStore::require_default().expect("store");
    let mut catalogs = CatalogCache::new(store.clone());
    let catalog = catalogs.get(&theme).expect("catalog");
    let character = default_character(&catalog).expect("character");

    let mut project = Project {
        theme_id: catalog.id.clone(),
        title: "Zapper export test".into(),
        ..Default::default()
    };
    project.ensure_cast(character.clone());
    let mut scene = Scene {
        duration: 4.0,
        ..Default::default()
    };
    scene.background = Some(SceneBackground {
        asset_id: catalog
            .backgrounds
            .iter()
            .find(|b| b.id.contains("living_room"))
            .or_else(|| catalog.backgrounds.first())
            .map(|b| b.id.clone())
            .unwrap_or_default(),
        ..Default::default()
    });
    let mut actor = Actor::new(&character, 2);
    actor.x = 275.0;
    actor.y = 325.0;
    actor.speech.push(SpeechCue {
        time: 0.5,
        duration: 3.0,
        text: "Hi! I'm Adam, and this is Zapper running without Flash!".into(),
        voice: "en-us".into(),
        pitch: 10,
        speed: 0,
        audio_file: None,
        estimate: false,
        show_bubble: true,
        volume: 1.0,
        ..Default::default()
    });
    scene.actors.push(actor);
    scene.bubbles.push(Bubble {
        text: "Welcome to Zapper!".into(),
        x: 160.0,
        y: 40.0,
        ..Default::default()
    });
    for sound in &catalog.sounds {
        if sound.id.contains("short") {
            let mut clip = SoundClip::new(sound.id.clone(), sound.name.clone(), 2.0);
            clip.start = 0.2;
            clip.volume = 0.6;
            scene.sounds.push(clip);
            break;
        }
    }
    project.scenes = vec![scene];

    let mut renderer = StageRenderer::new(store, Arc::clone(&catalog));
    let opts = ExportOptions::default();
    let mut last = -1;
    export_project(&project, &mut renderer, std::path::Path::new(&out), &opts, &mut |p| {
        let pct = (p * 100.0) as i32;
        if pct != last {
            last = pct;
            eprintln!("progress {pct}%");
        }
    })
    .expect("export");
    println!("wrote {out}");
}
