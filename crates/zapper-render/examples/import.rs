//! Import a legacy movie ZIP and render frames for visual verification.
//!
//! cargo run -p zapper-render --example import -- <zip> <out-prefix> [t1 t2 ...]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zapper_assets::catalog::CatalogCache;
use zapper_assets::import::import_zip;
use zapper_assets::store::AssetStore;
use zapper_render::StageRenderer;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let zip = args.first().expect("usage: import <zip> <out-prefix> [times...]");
    let prefix = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "/tmp/opencode/imp".into());
    let dest = PathBuf::from(format!("{prefix}-assets"));
    let imported = import_zip(Path::new(zip), &dest).expect("import");
    for w in &imported.warnings {
        eprintln!("warning: {w}");
    }
    let project = &imported.project;
    eprintln!(
        "{}: {} scenes, {} cast, {}x{}, {:.2}s",
        project.title,
        project.scenes.len(),
        project.cast.len(),
        project.width,
        project.height,
        project.duration()
    );
    let json = serde_json::to_string_pretty(project).expect("serialize");
    std::fs::write(format!("{prefix}.json"), json).expect("write json");

    let store = AssetStore::require_default()
        .expect("asset store")
        .with_extra_root(&dest);
    let mut catalogs = CatalogCache::new(store.clone());
    let catalog = catalogs.get(&project.theme_id).expect("theme catalog");
    let mut renderer = StageRenderer::new(store, Arc::clone(&catalog));

    let times: Vec<f32> = if args.len() > 2 {
        args[2..].iter().map(|s| s.parse().expect("time")).collect()
    } else {
        vec![0.0, project.duration() * 0.5]
    };
    for (i, t) in times.iter().enumerate() {
        let pixmap = renderer.render_project(project, *t, project.width * 2, project.height * 2);
        let out = format!("{prefix}-{i}.png");
        pixmap.save_png(&out).expect("save png");
        eprintln!("wrote {out} at t={t:.2}");
    }
}