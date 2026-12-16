//! Loading the files behind a modular character.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zapper_assets::store::AssetStore;
use zapper_assets::swf_import::{Clip, ClipCache};
use zapper_core::{AssetKind, Character, ThemeCatalog};

use crate::character::{CharacterAssets, HeadPart};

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

/// The mouth to show while a character speaks: the expression stays, and only
/// the mouth is swapped for a talking one of the same mood. The pairs are those
/// of the classic player. Best first; some themes lack the moods.
pub fn speaking_mouths(state: &str) -> Vec<String> {
    let (view, mood) = match state.strip_prefix("side_") {
        Some(mood) => ("side_", mood),
        None => ("", state),
    };
    let talking = match mood {
        "talk_happy" | "happy" | "happy02" | "laugh" | "surprised" | "chewing" | "schemeing" => {
            "talk_happy"
        }
        "talk_sad" | "talk_cry" | "sad" | "cry" | "shock" | "sick" => "talk_sad",
        "talk_angry" | "angry" | "taunt" => "talk_angry",
        _ => "talk",
    };
    let mut out = vec![format!("{view}{talking}"), format!("{view}talk"), "talk".to_string()];
    out.dedup();
    out
}

/// What a character is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Performance<'a> {
    pub action: &'a str,
    /// Head part → state, from [`resolve_face_states`].
    pub faces: BTreeMap<String, String>,
    pub look_at_camera: bool,
    pub speaking: bool,
    /// A prop in their hand.
    pub held: Option<&'a str>,
    /// A prop worn on the head.
    pub worn: Option<&'a str>,
}

/// The first of these files that can be read. Some files of the classic store
/// are damaged, and not every part has a drawing for every expression.
fn first_clip(
    files: impl IntoIterator<Item = PathBuf>,
    load: impl Fn(&Path) -> anyhow::Result<Arc<Clip>>,
) -> Option<Arc<Clip>> {
    files.into_iter().find_map(|f| load(&f).ok())
}

/// Load every clip required to draw `character` performing.
pub fn load_character_assets(
    store: &AssetStore,
    catalog: &ThemeCatalog,
    cache: &ClipCache,
    character: &Character,
    doing: &Performance,
) -> CharacterAssets {
    let mut out = CharacterAssets { figure: character.figure, ..Default::default() };
    let Some(cc_theme) = catalog.cc_theme.as_deref() else {
        return out;
    };
    if character.kind != zapper_core::CharacterKind::Modular {
        return out;
    }
    let shape = catalog.bodyshape(&character.bodyshape);
    let action = catalog.action_for(Some(&character.bodyshape), doing.action);
    let dir = |category: &str, id: &str| store.cc_dir(cc_theme).join(category).join(id);

    // What the action is called in the files of one kind of part.
    let action_files = |category: &str, id: &str| -> Vec<PathBuf> {
        let chosen = action.and_then(|a| a.selection_state(category));
        let fallback = shape.map(|s| s.default_action.as_str());
        let names = chosen.into_iter().chain([doing.action]).chain(fallback);
        let dir = dir(category, id);
        names.chain(["stand", "default"]).map(|n| dir.join(format!("{n}.swf"))).collect()
    };
    // Characters saved by earlier versions have no body of their own in the
    // newer themes. They wear what their body shape comes with.
    let mut worn = character.parts.clone();
    let body = |k: &str| k.starts_with("Go") || matches!(k, "upper_body" | "lower_body");
    if !worn.keys().any(|k| body(k)) {
        let usual = shape.into_iter().flat_map(|s| &s.parts);
        for (k, part) in usual.filter(|(k, _)| body(k) || matches!(k.as_str(), "freeaction" | "skeleton")) {
            worn.entry(k.clone()).or_insert_with(|| part.clone());
        }
    }
    let rig_kind = ["freeaction", "skeleton"].into_iter().find(|k| worn.contains_key(*k));
    if let Some(kind) = rig_kind {
        // The newer themes keep one set of actions per body shape.
        let ids = [worn[kind].id.as_str(), character.bodyshape.as_str(), "default"];
        let files = ids.iter().flat_map(|id| action_files(kind, id));
        out.rig = first_clip(files, |p| cache.load_rig(p));
    }

    // What the action is done with: a sword, a microphone.
    let held = doing.held.or_else(|| Some(action?.props.first()?.as_str()));
    let held = held.and_then(|id| store.resolve_theme_asset(&catalog.id, AssetKind::Prop, id));
    if let Some(clip) = held.and_then(|p| cache.load_animated(&p).ok()) {
        out.body.insert("GoProp".into(), clip);
    }
    let headgear = doing.worn.and_then(|id| store.resolve_theme_asset(&catalog.id, AssetKind::Prop, id));
    out.wear = headgear.and_then(|p| cache.load_animated(&p).ok());

    let mut head: Vec<(usize, HeadPart)> = Vec::new();
    for (category, part) in &worn {
        let kind = category.split("_").next().unwrap_or(category);
        if part.id.is_empty() || matches!(category.as_str(), "skeleton" | "freeaction" | "bodyshape")
        {
            continue;
        }
        let slot = match category.as_str() {
            "upper_body" => Some("theUpper"),
            "lower_body" => Some("theLower"),
            c if c.starts_with("Go") => Some(c),
            _ => None,
        };
        if let Some(slot) = slot {
            let files = if category.starts_with("Go") {
                vec![store.cc_dir(cc_theme).join(category).join(format!("{}.swf", part.id))]
            } else {
                action_files(category, &part.id)
            };
            if let Some(clip) = first_clip(files, |p| cache.load_part(p)) {
                out.body.insert(slot.to_string(), clip);
            }
            continue;
        }
        let dir = dir(kind, &part.id);
        let load = |names: &[&str]| {
            first_clip(names.iter().map(|n| dir.join(format!("{n}.swf"))), |p| cache.load_part(p))
        };
        let state = doing.faces.get(kind).map_or(part.state.as_str(), String::as_str);
        if kind == "mouth" && doing.speaking {
            let moods = speaking_mouths(state);
            let names: Vec<String> = moods.iter().map(|m| format!("{m}_sync")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            if let Some(clip) = load(&names) {
                let parts = HeadPart::from_part(category, part, &clip, false);
                head.extend(parts.into_iter().map(|(at, p)| (at, p.speaking())));
                continue;
            }
            // No mouth for each loudness; one that keeps moving will do.
            let names: Vec<&str> = moods.iter().map(String::as_str).collect();
            if let Some(clip) = load(&names) {
                let parts = HeadPart::from_part(category, part, &clip, false);
                head.extend(parts.into_iter().map(|(at, p)| (at, p.babbling())));
                continue;
            }
        }
        let side = if state.starts_with("side_") { "side_default" } else { "default" };
        if let Some(clip) = load(&[state, part.state.as_str(), side, "default", "side_default"]) {
            head.extend(HeadPart::from_part(category, part, &clip, doing.look_at_camera));
        }
    }
    head.sort_by_key(|(at, _)| *at);
    out.head = head.into_iter().map(|(_, part)| part).collect();
    out
}
