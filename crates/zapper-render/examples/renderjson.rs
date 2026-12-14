//! Render a serialized project at chosen times, optionally forcing a camera.
//!
//! cargo run -p zapper-render --example renderjson -- <project.json> <out-prefix> [times...]
//!
//! Set `ZAPPER_CAMERA=x,y,zoom` to override every scene's camera.

use std::path::PathBuf;
use std::sync::Arc;

use zapper_assets::catalog::CatalogCache;
use zapper_assets::store::AssetStore;
use zapper_core::Project;
use zapper_render::StageRenderer;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.first().expect("project.json");
    let prefix = args.get(1).cloned().unwrap_or_else(|| "/tmp/opencode/proj".into());
    let times: Vec<f32> = if args.len() > 2 {
        args[2..].iter().map(|s| s.parse().expect("time")).collect()
    } else {
        vec![0.0]
    };
    let text = std::fs::read_to_string(json).expect("read project");
    let mut project: Project = serde_json::from_str(&text).expect("parse project");
    project.upgrade();
    let cam_override = std::env::var("ZAPPER_CAMERA").ok().and_then(|s| {
        let mut it = s.split(',');
        let x = it.next()?.trim().parse().ok()?;
        let y = it.next()?.trim().parse().ok()?;
        let zoom = it.next()?.trim().parse().ok()?;
        Some((x, y, zoom))
    });
    if let Some((x, y, zoom)) = cam_override {
        for scene in &mut project.scenes {
            scene.camera.x = x;
            scene.camera.y = y;
            scene.camera.zoom = zoom;
            scene.camera.keys.clear();
        }
    }

    let dest = PathBuf::from(format!("{prefix}-assets"));
    let store = AssetStore::require_default()
        .expect("asset store")
        .with_extra_root(&dest);
    let mut catalogs = CatalogCache::new(store.clone());
    let catalog = catalogs.get(&project.theme_id).expect("theme catalog");
    let mut renderer = StageRenderer::new(store, Arc::clone(&catalog));
    for (i, t) in times.iter().enumerate() {
        let pixmap = renderer.render_project(&project, *t, project.width * 2, project.height * 2);
        let out = format!("{prefix}-{i}.png");
        pixmap.save_png(&out).expect("save png");
        eprintln!("wrote {out} at t={t:.2}");
    }
}
