//! Render a composed test scene to PNG for visual calibration.
//!
//! Usage: cargo run -p zapper-render --example stage -- [theme] [background-id] [out.png]

use std::sync::Arc;

use zapper_assets::catalog::{default_character, CatalogCache};
use zapper_assets::store::AssetStore;
use zapper_core::{Actor, Bubble, BubbleKind, Project, Scene, SceneBackground};
use zapper_render::StageRenderer;

fn main() {
    let mut args = std::env::args().skip(1);
    let theme = args.next().unwrap_or_else(|| "custom".into());
    let bg = args.next();
    let out = args
        .next()
        .unwrap_or_else(|| "/tmp/opencode/stage.png".into());
    let use_prebuilt = args.next().as_deref() == Some("prebuilt");
    let no_bubble = std::env::args().any(|a| a == "nobubble");

    let store = AssetStore::require_default().expect("asset store");
    let mut catalogs = CatalogCache::new(store.clone());
    let catalog = catalogs.get(&theme).expect("theme catalog");
    let character = if use_prebuilt {
        let p = catalog.prebuilt.first().expect("prebuilt character");
        zapper_core::Character::from_prebuilt(
            &catalog,
            p,
            zapper_core::new_id("char"),
            p.name.clone(),
        )
    } else {
        default_character(&catalog).expect("default character")
    };
    let mut project = Project {
        theme_id: catalog.id.clone(),
        title: "Stage test".into(),
        ..Default::default()
    };
    project.ensure_cast(character.clone());
    let mut scene = Scene {
        duration: 8.0,
        ..Default::default()
    };
    scene.background = Some(SceneBackground {
        asset_id: bg
            .clone()
            .or_else(|| {
                catalog
                    .composites
                    .iter()
                    .find(|b| b.is_default)
                    .map(|b| b.id.clone())
            })
            .or_else(|| catalog.backgrounds.first().map(|b| b.id.clone()))
            .unwrap_or_default(),
        name: String::new(),
        file: None,
        color: Some("#DCE6F0".into()),
        composite: None,
        colors: Default::default(),
    });
    let mut actor = Actor::new(&character, 5);
    actor.x = 275.0;
    actor.y = 330.0;
    if let Ok(action) = std::env::var("ZAPPER_ACTION") {
        if let Some(cue) = actor.cues.first_mut() {
            cue.action_id = action;
        }
    }
    scene.actors.push(actor);
    if !no_bubble {
        scene.bubbles.push(Bubble {
        text: "Welcome to Comedy World!".into(),
        kind: BubbleKind::Speech,
        x: 155.0,
        y: 44.0,
        w: 240.0,
        h: 96.0,
        tail_x: 30.0,
        tail_y: 46.0,
            ..Default::default()
        });
    }
    project.scenes = vec![scene];

    let mut renderer = StageRenderer::new(store, Arc::clone(&catalog));
    let t = std::env::var("ZAPPER_T")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);
    let pixmap = renderer.render_project(&project, t, 1100, 720);
    pixmap.save_png(&out).expect("save png");
    eprintln!("wrote {out} ({}x{})", pixmap.width(), pixmap.height());
}
