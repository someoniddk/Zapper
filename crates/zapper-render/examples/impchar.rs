//! Render one character from an imported legacy movie for calibration.
//!
//! cargo run -p zapper-render --example impchar -- <zip> <index> <out.png> [action]

use std::collections::BTreeMap;

use tiny_skia::{Color, Pixmap};
use zapper_assets::catalog::CatalogCache;
use zapper_assets::import::import_zip;
use zapper_assets::store::AssetStore;
use zapper_assets::swf_import::ClipCache;
use zapper_render::character::{character_ground, render_character};
use zapper_render::draw::Palette;
use zapper_render::library::load_character_assets;

fn main() {
    let mut args = std::env::args().skip(1);
    let zip = args.next().expect("zip");
    let index: usize = args.next().unwrap_or_else(|| "0".into()).parse().expect("index");
    let out = args
        .next()
        .unwrap_or_else(|| "/tmp/opencode/impchar.png".into());
    let action = args.next().unwrap_or_else(|| "stand".into());
    let frame: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let facial = args.next();

    let dest = std::path::PathBuf::from("/tmp/opencode/impchar-assets");
    let imported = import_zip(std::path::Path::new(&zip), &dest).expect("import");
    let store = AssetStore::require_default()
        .expect("store")
        .with_extra_root(&dest);
    let mut catalogs = CatalogCache::new(store.clone());
    let catalog = catalogs.get(&imported.project.theme_id).expect("catalog");
    let character = imported.project.cast.get(index).expect("cast index").clone();
    eprintln!("character={} id={} parts={:?}", character.name, character.id, character.parts.keys().collect::<Vec<_>>());
    let cache = ClipCache::new(256);
    let mut faces: BTreeMap<String, String> = BTreeMap::new();
    if let Some(fid) = facial {
        if let Some(def) = catalog.facial(&fid) {
            for (cat, state) in &def.selections {
                faces.insert(cat.clone(), state.clone());
            }
        } else {
            eprintln!("unknown facial {fid}");
        }
    }
    let assets = load_character_assets(&store, &catalog, &cache, &character, &action, &faces);
    let ground = character_ground(&assets);
    eprintln!("action={action} frame={frame} ground={ground:.2}");
    let mut pixmap = Pixmap::new(550, 360).expect("pixmap");
    pixmap.fill(Color::from_rgba8(150, 190, 225, 255));
    let palette = Palette::for_character(&catalog, &character);
    eprintln!(
        "upperMain={:?} upperMinor={:?} ph336699={:?} phe5e5e5={:?}",
        palette.roles.get("ccUpperMain"),
        palette.roles.get("ccUpperMinor"),
        palette.placeholders.get(&0x336699),
        palette.placeholders.get(&0xE5E5E5),
    );
    let m = zapper_render::actor_transform(275.0, 330.0, 1.0, false, ground);
    render_character(&mut pixmap, &assets, &palette, m, frame, frame, 1.0);
    pixmap.save_png(&out).expect("save png");
    eprintln!("wrote {out}");
}
