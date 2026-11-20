//! Resolve modular character definitions into loaded clips.

use std::collections::BTreeMap;
use std::sync::Arc;

use zapper_assets::store::AssetStore;
use zapper_assets::swf_import::{Clip, ClipCache, Mat};
use zapper_core::{Character, ComponentDef, ThemeCatalog};

use crate::character::CharacterAssets;

fn translate(x: f32, y: f32) -> Mat {
    Mat {
        tx: x,
        ty: y,
        ..Mat::IDENTITY
    }
}

fn scale(x: f32, y: f32) -> Mat {
    Mat {
        a: x,
        d: y,
        ..Mat::IDENTITY
    }
}

fn rotate(deg: f32) -> Mat {
    let r = deg.to_radians();
    let (s, c) = r.sin_cos();
    Mat {
        a: c,
        b: s,
        c: -s,
        d: c,
        tx: 0.0,
        ty: 0.0,
    }
}

fn component<'a>(
    catalog: &'a ThemeCatalog,
    category: &str,
    id: &str,
) -> Option<&'a ComponentDef> {
    catalog.component(category, id)
}

fn state_file<'a>(def: &'a ComponentDef, wanted: &[&str]) -> Option<&'a str> {
    for want in wanted {
        if let Some(s) = def.states.iter().find(|s| s.id == *want) {
            return Some(&s.file);
        }
    }
    def.states
        .iter()
        .find(|s| s.id == "default")
        .or_else(|| def.states.first())
        .map(|s| s.file.as_str())
}

fn load_part(
    store: &AssetStore,
    catalog: &ThemeCatalog,
    cache: &ClipCache,
    character: &Character,
    category: &str,
    wanted_states: &[&str],
) -> Option<Arc<Clip>> {
    let cc_theme = catalog.cc_theme.as_deref()?;
    let part = character.parts.get(category)?;
    if part.id.is_empty() {
        return None;
    }
    let Some(def) = component(catalog, category, &part.id) else {
        return None;
    };
    let Some(file) = state_file(def, wanted_states) else {
        return None;
    };
    let path = store.resolve_cc_component(cc_theme, category, &part.id, file, def.nested);
    match cache.load(&path) {
        Ok(c) => Some(c),
        Err(_) => None,
    }
}

/// Helper to build the facial state map from a facial expression ID or action default.
pub fn resolve_face_states(
    catalog: &ThemeCatalog,
    bodyshape: Option<&str>,
    action: &str,
    facial_override: Option<&str>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let action_def = catalog.action_for(bodyshape, action);
    let facial_id = facial_override.or_else(|| action_def.and_then(|a| a.facial.as_deref()));
    if let Some(fid) = facial_id {
        if let Some(def) = catalog.facial(fid) {
            for (cat, state) in &def.selections {
                out.insert(cat.clone(), state.clone());
            }
        }
    }
    out
}

/// Head categories whose state follows the facial expression.
const FACE_STATE_CATEGORIES: &[&str] = &[
    "eye",
    "eyebrow",
    "mouth",
    "nose",
    "faceshape",
    "hair",
    "ear",
    "beard",
    "mustache",
    "glasses",
    "facedecoration",
];

/// Load every clip required to draw `character` performing `action`.
///
/// `face_states` optionally overrides categories with a facial-expression
/// state (`head_talk_a` → `mouth = talk_a`). If empty, the action's default
/// facial expression is used. Categories not present fall back to the
/// character's selected part state and then `default`.
pub fn load_character_assets(
    store: &AssetStore,
    catalog: &ThemeCatalog,
    cache: &ClipCache,
    character: &Character,
    action: &str,
    face_states: &BTreeMap<String, String>,
) -> CharacterAssets {
    let mut out = CharacterAssets::default();
    if character.kind != zapper_core::CharacterKind::Modular {
        return out;
    }

    let action_def = catalog.action_for(Some(&character.bodyshape), action);
    let auto_face = if face_states.is_empty() {
        action_def
            .and_then(|a| a.facial.as_deref())
            .map(|fid| {
                let mut m = BTreeMap::new();
                if let Some(fdef) = catalog.facial(fid) {
                    for (cat, state) in &fdef.selections {
                        m.insert(cat.clone(), state.clone());
                    }
                }
                m
            })
            .unwrap_or_default()
    } else {
        BTreeMap::new()
    };
    let active_face_states = if face_states.is_empty() {
        &auto_face
    } else {
        face_states
    };

    // Skeleton: action selection -> action id -> "stand" -> "default"
    let skel_wanted: Vec<&str> = action_def
        .and_then(|a| a.selection_state("skeleton"))
        .into_iter()
        .chain([action, "stand", "default"])
        .collect();
    out.skeleton = load_part(store, catalog, cache, character, "skeleton", &skel_wanted);
    out.action_stop = out.skeleton.as_ref().and_then(|c| c.stop_frame);
    if out.skeleton.is_none() {
        // Some themes do not list skeleton states in the catalog; probe the
        // folder directly.
        if let Some(cc_theme) = catalog.cc_theme.as_deref() {
            if let Some(part) = character.parts.get("skeleton") {
                for file in [format!("{action}.swf"), "stand.swf".to_string(), "default.swf".to_string()] {
                    let path = store.cc_dir(cc_theme).join("skeleton").join(&part.id).join(&file);
                    if path.is_file() {
                        if let Ok(clip) = cache.load(&path) {
                            out.action_stop = clip.stop_frame;
                            out.skeleton = Some(clip);
                            break;
                        }
                    }
                }
            }
        }
    }

    for (category, part) in &character.parts {
        if category == "skeleton" || category == "bodyshape" {
            continue;
        }
        if part.x != 0.0
            || part.y != 0.0
            || (part.scale_x - 1.0).abs() > 0.0001
            || (part.scale_y - 1.0).abs() > 0.0001
            || part.rotation != 0.0
        {
            out.part_xforms.insert(
                category.clone(),
                translate(part.x, part.y)
                    * rotate(part.rotation)
                    * scale(part.scale_x, part.scale_y),
            );
        }
        if part.offset != 0.0 {
            out.part_offsets.insert(category.clone(), part.offset);
        }
        let face_state = active_face_states.get(category).map(|s| s.as_str());
        let part_state = part.state.as_str();
        let wanted: Vec<&str> = if FACE_STATE_CATEGORIES.contains(&category.as_str()) {
            face_state
                .into_iter()
                .chain([part_state, "default"])
                .collect()
        } else if category == "upper_body" || category == "lower_body" {
            let sel = action_def.and_then(|a| a.selection_state(category));
            sel.into_iter()
                .chain([action, part_state, "default"])
                .collect()
        } else {
            vec![part_state, "default"]
        };
        if let Some(clip) = load_part(store, catalog, cache, character, category, &wanted) {
            out.insert(category.clone(), clip);
        }
    }

    out
}
