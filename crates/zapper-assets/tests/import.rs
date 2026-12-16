//! Validation against real GoAnimate store assets.
//!
//! These tests skip silently when the asset root is not present, so `cargo
//! test` still passes on a fresh checkout. On the dev machine the store is
//! detected automatically via `AssetStore::default_root()`.

use std::sync::Arc;

use zapper_assets::swf_import::{ClipCache, Clip};
use zapper_assets::store::AssetStore;

fn store() -> Option<AssetStore> {
    AssetStore::default_root().map(|root| AssetStore::open(root).expect("open store"))
}

fn dump_clip(name: &str, clip: &Clip) {
    eprintln!("== {name} ==");
    eprintln!(
        "frames={} rate={} bounds={:?}",
        clip.frame_count, clip.frame_rate, clip.bounds
    );
    let f0 = clip.frames.first().expect("frame 0");
    eprintln!("frame0 ops={} ", f0.ops.len());
    for (i, op) in f0.ops.iter().take(6).enumerate() {
        eprintln!(
            "  op{i}: segs={} fill={:?} stroke={} role={:?} alpha={:.2} matrix=({:.3},{:.3},{:.3},{:.3},{:.1},{:.1})",
            op.path.len(),
            op.fill.as_ref().map(|f| match f {
                zapper_assets::swf_import::Fill::Solid(c) => {
                    format!("solid {:02x}{:02x}{:02x}a{:02x}", c[0], c[1], c[2], c[3])
                }
                zapper_assets::swf_import::Fill::Gradient(g) => {
                    format!("gradient {} stops", g.stops.len())
                }
                zapper_assets::swf_import::Fill::Bitmap { .. } => "bitmap".into(),
            }),
            op.stroke.as_ref().map(|s| format!("{:.2}", s.width)).unwrap_or_default(),
            op.role,
            op.alpha,
            op.matrix.a,
            op.matrix.b,
            op.matrix.c,
            op.matrix.d,
            op.matrix.tx,
            op.matrix.ty,
        );
    }
    if let Some(nodes) = clip.nodes.first() {
        eprintln!("frame0 nodes={}", nodes.len());
        for (name, node) in nodes {
            let m = &node.matrix;
            eprintln!(
                "  {name}: char={} m=({:.4},{:.4},{:.4},{:.4},{:.1},{:.1})",
                node.character_id, m.a, m.b, m.c, m.d, m.tx, m.ty
            );
        }
    }
    // Distinct roles in frame 0.
    let mut roles = std::collections::BTreeMap::new();
    for op in &f0.ops {
        if let Some(r) = &op.role {
            let hex = match &op.fill {
                Some(zapper_assets::swf_import::Fill::Solid(c)) => {
                    format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2])
                }
                _ => "?".to_string(),
            };
            roles.entry(r.clone()).or_insert_with(Vec::new).push(hex);
        }
    }
    for (r, colors) in &roles {
        eprintln!("  role {r}: {:?}", &colors[..colors.len().min(6)]);
    }
}

#[test]
fn import_cc_family_skeleton() {
    let Some(store) = store() else {
        eprintln!("store root missing; skipping");
        return;
    };
    let cache = ClipCache::new(64);
    let path = store.resolve_cc_component("family", "skeleton", "adam_001", "stand.swf", true);
    let clip = cache.load(&path).expect("import skeleton");
    dump_clip("skeleton/adam_001/stand", &clip);
    assert!(clip.frame_count >= 1);
    // Comedy World skeletons are pure articulation rigs: the placeholder
    // sprites for the limbs/head are empty and all artwork comes from the
    // component SWFs that plug into these nodes.
    assert!(
        clip.frames[0].ops.is_empty(),
        "skeleton should not carry art, got {} ops",
        clip.frames[0].ops.len()
    );
    let node_names: Vec<&str> = clip.nodes[0].keys().map(|s| s.as_str()).collect();
    eprintln!("all node names: {node_names:?}");
    for required in ["theLower", "theUpper", "theHead"] {
        assert!(
            node_names.contains(&required),
            "skeleton must expose {required}, got {node_names:?}"
        );
    }
}

#[test]
fn import_cc_family_parts() {
    let Some(store) = store() else {
        eprintln!("store root missing; skipping");
        return;
    };
    let cache = ClipCache::new(64);
    // The `000` entries for most facial categories are deliberately empty
    // placeholders; the Comedy World default character uses 001/003/004.
    for (category, id, state) in [
        ("upper_body", "adam_005", "default.swf"),
        ("lower_body", "adam_001", "default.swf"),
        ("faceshape", "001", "default.swf"),
        ("eye", "004", "default.swf"),
        ("eyebrow", "003", "default.swf"),
        ("nose", "001", "default.swf"),
        ("mouth", "001", "default.swf"),
        ("ear", "006", "default.swf"),
        ("hair", "008", "default.swf"),
    ] {
        let path = store.resolve_cc_component("family", category, id, state, true);
        if !path.is_file() {
            eprintln!("missing {category}/{id}/{state}");
            continue;
        }
        let clip = cache.load(&path).expect(category);
        dump_clip(&format!("{category}/{id}/{state}"), &clip);
        let has_art = !clip.frames[0].ops.is_empty()
            || clip.exports.iter().any(|e| !e.frames[0].ops.is_empty());
        assert!(has_art, "{category} must have art");
        if category == "eye" {
            assert!(
                clip.export("eyeLeft").is_some() && clip.export("eyeRight").is_some(),
                "eye must export left/right symbols, got {:?}",
                clip.exports.iter().map(|e| &e.class_name).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn import_prebuilt_char_action() {
    let Some(store) = store() else {
        eprintln!("store root missing; skipping");
        return;
    };
    let cache = ClipCache::new(64);
    // Ben 10 uses the legacy RC4 key; exercise that path too.
    let path = store.prebuilt_char_action("ben10", "ben10", "stand.swf");
    if path.is_file() {
        let clip = cache.load(&path).expect("import ben10 stand");
        dump_clip("ben10/ben10/stand", &clip);
        assert!(!clip.frames[0].ops.is_empty());
    } else {
        eprintln!("ben10 char not found at {:?}", path);
    }
}

#[test]
fn probe_background_swf() {
    let Some(store) = store() else {
        eprintln!("store root missing; skipping");
        return;
    };
    // Backgrounds ship as JPGs; if a theme has SWF backgrounds, exercise them.
    let theme_dir = store.theme_dir("family");
    let bg_dir = theme_dir.join("bg");
    if bg_dir.is_dir() {
        let mut count = 0;
        for entry in std::fs::read_dir(&bg_dir).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().map(|e| e == "swf").unwrap_or(false) {
                let (frames, width) =
                    zapper_assets::swf_import::probe_clip(&p).expect("probe");
                eprintln!("bg {:?}: frames={frames} width={width}", p.file_name());
                count += 1;
                if count >= 3 {
                    break;
                }
            }
        }
        eprintln!("swf backgrounds probed: {count}");
    } else {
        eprintln!("no bg dir for family");
    }
}

#[test]
fn cache_roundtrip() {
    let Some(store) = store() else {
        eprintln!("store root missing; skipping");
        return;
    };
    let cache = ClipCache::new(8);
    let path = store.resolve_cc_component("family", "skeleton", "adam_001", "stand.swf", true);
    let a: Arc<Clip> = cache.load(&path).expect("first load");
    let b: Arc<Clip> = cache.load(&path).expect("second load");
    assert!(Arc::ptr_eq(&a, &b), "cache must return the same Arc");
    assert_eq!(cache.len(), 1);
}

/// Headgear keeps its drawing in a part named `theTop`, which the original
/// moved to the top of the head. The loader marks that drawing and keeps
/// where it was.
#[test]
fn headgear_marks_the_drawing_on_top() {
    let Some(store) = store() else { return };
    let cache = ClipCache::new(8);
    for file in ["cc_crown.swf", "cc_beanie_hat.swf"] {
        let path = store.resolve_theme_asset("custom", zapper_core::AssetKind::Prop, file).expect(file);
        let clip = cache.load_animated(&path).expect("load");
        let ops = &clip.frames[0].ops;
        let top = ops.iter().filter(|op| op.wear_top).count();
        assert!(top > 0, "{file}: nothing marked");
        let node = clip.nodes[0].get("theTop").expect("theTop is a named node");
        assert!(node.matrix.ty < -10.0, "{file}: theTop at {}", node.matrix.ty);
        assert!(clip.nodes[0].contains_key("theWear"), "{file}");
    }
    // Other props have nothing marked.
    let path = store.resolve_theme_asset("custom", zapper_core::AssetKind::Prop, "cc_book.swf").expect("a book");
    let book = cache.load_animated(&path).expect("load");
    assert!(book.frames.iter().all(|f| f.ops.iter().all(|op| !op.wear_top)));
}
