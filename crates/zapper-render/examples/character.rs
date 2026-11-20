//! Render a default Comedy World character to a PNG for visual calibration.
//!
//! Usage: cargo run -p zapper-render --example character -- [theme] [action] [out.png]

use std::collections::BTreeMap;

use tiny_skia::{Color, Pixmap};
use zapper_assets::catalog::{default_character, CatalogCache};
use zapper_assets::store::AssetStore;
use zapper_assets::swf_import::ClipCache;
use zapper_render::character::{character_bounds, character_ground, render_character};
use zapper_render::draw::Palette;
use zapper_render::library::load_character_assets;

fn main() {
    let mut args = std::env::args().skip(1);
    let theme = args.next().unwrap_or_else(|| "custom".into());
    let action = args.next().unwrap_or_else(|| "stand".into());
    let out = args
        .next()
        .unwrap_or_else(|| "/tmp/opencode/cw_character.png".into());

    let store = AssetStore::require_default().expect("asset store");
    let mut catalogs = CatalogCache::new(store.clone());
    let catalog = catalogs.get(&theme).expect("theme catalog");
    let character = default_character(&catalog).expect("default character");
    eprintln!(
        "theme={} character={} id={:?} parts={:?}",
        catalog.name,
        character.name,
        character.id,
        character
            .parts
            .iter()
            .map(|(k, v)| (k.as_str(), v.id.as_str(), v.state.as_str()))
            .collect::<Vec<_>>()
    );
    eprintln!(
        "colors={:?}",
        character
            .colors
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect::<Vec<_>>()
    );

    let cache = ClipCache::new(256);
    let faces: BTreeMap<String, String> = BTreeMap::new();
    let assets = load_character_assets(&store, &catalog, &cache, &character, &action, &faces);
    for (category, clip) in &assets.parts {
        eprintln!(
            "part {category}: frames={} ops={} exports={}",
            clip.frame_count,
            clip.frames.first().map(|f| f.ops.len()).unwrap_or(0),
            clip.exports.len()
        );
    }
    eprintln!(
        "skeleton: {:?}",
        assets.skeleton.as_ref().map(|s| s.frame_count)
    );

    let ground = character_ground(&assets);
    let bounds = character_bounds(&assets, 0);
    eprintln!("ground={ground} bounds={bounds:?}");

    let mut pixmap = Pixmap::new(550, 360).expect("pixmap");
    pixmap.fill(Color::from_rgba8(150, 190, 225, 255));
    let palette = Palette::for_character(&catalog, &character);
    // Feet at y=330, centered on the stage.
    let m = zapper_render::actor_transform(275.0, 330.0, 1.0, false, ground);
    render_character(&mut pixmap, &assets, &palette, m, 0, 0, 1.0);
    pixmap.save_png(&out).expect("save png");
    eprintln!("wrote {out}");
}
