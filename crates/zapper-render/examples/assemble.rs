//! Assemble body parts manually for debugging.
//!
//! cargo run -p zapper-render --example assemble -- <zip> <castIndex> <action> <frame> <out.png>

use std::collections::BTreeMap;

use tiny_skia::{Color, Pixmap};
use zapper_assets::catalog::CatalogCache;
use zapper_assets::import::import_zip;
use zapper_assets::store::AssetStore;
use zapper_assets::swf_import::{ClipCache, Mat};
use zapper_render::draw::{draw_symbol, Palette};
use zapper_render::library::load_character_assets;

fn main() {
    let mut args = std::env::args().skip(1);
    let zip = args.next().unwrap();
    let index: usize = args.next().unwrap().parse().unwrap();
    let action = args.next().unwrap();
    let frame: usize = args.next().unwrap().parse().unwrap();
    let out = args.next().unwrap();

    let dest = std::path::PathBuf::from("/tmp/opencode/impchar-assets");
    let imported = import_zip(std::path::Path::new(&zip), &dest).unwrap();
    let store = AssetStore::require_default().unwrap().with_extra_root(&dest);
    let mut catalogs = CatalogCache::new(store.clone());
    let catalog = catalogs.get(&imported.project.theme_id).unwrap();
    let character = imported.project.cast.get(index).unwrap().clone();
    let cache = ClipCache::new(128);
    let faces: BTreeMap<String, String> = BTreeMap::new();
    let assets = load_character_assets(&store, &catalog, &cache, &character, &action, &faces);
    let palette = Palette::for_character(&catalog, &character);

    let mut pm = Pixmap::new(550, 360).unwrap();
    pm.fill(Color::from_rgba8(255, 0, 255, 255));
    let base = Mat {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 275.0,
        ty: 330.0 - 114.5,
    };
    for (cat, sym) in [("lower_body", "excited_fla.theLower_1"), ("upper_body", "excited_fla.theUpper_1")] {
        if let Some(clip) = assets.get(cat) {
            let mut pal = palette.clone();
            let role = if cat == "lower_body" { "ccLowerMain" } else { "ccUpperMain" };
            if let Some(c) = palette.roles.get(role) {
                pal.roles.insert("shaderObj".into(), *c);
            }
            let name = clip
                .exports
                .iter()
                .map(|e| e.class_name.clone())
                .find(|n| n.contains(if cat == "lower_body" { "theLower" } else { "theUpper" }))
                .unwrap();
            eprintln!("{cat} sym={name}");
            draw_symbol(&mut pm, clip, &name, frame, base, 1.0, &pal);
            pm.save_png(&format!("{out}.{cat}.png")).unwrap();
        }
    }
    pm.save_png(&out).unwrap();
    eprintln!("wrote {out}");
}
