//! Theme and character-library catalog parsing.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use anyhow::{Context, Result};
use zapper_core::{
    color_hex, parse_hex, ActionDef, AssetEntry, AssetKind, BodyShape, ColorChoice, ComponentDef,
    ComponentState, CompositeBackground, CompositeLayer, FacialDef, PrebuiltAction,
    PrebuiltCharacter, Selection, ThemeCatalog,
};

use crate::store::AssetStore;
use crate::xml::{parse_xml, XmlNode};

#[derive(Clone, Debug)]
pub struct ThemeSummary {
    pub id: String,
    pub name: String,
    pub cc_theme: Option<String>,
    pub prebuilt_count: usize,
    pub modular: bool,
    pub color: [u8; 3],
}

impl ThemeSummary {
    pub fn subtitle(&self) -> String {
        if self.modular {
            format!("{} prebuilt · character creator", self.prebuilt_count)
        } else {
            format!("{} prebuilt characters", self.prebuilt_count)
        }
    }
}

pub fn list_themes(store: &AssetStore) -> Vec<ThemeSummary> {
    let mut order: Vec<String> = Vec::new();
    if let Ok(src) = std::fs::read_to_string(store.root().join("themelist.xml")) {
        if let Ok(root) = parse_xml(&src) {
            for t in root.children_named("theme") {
                if let Some(id) = t.attr("id") {
                    if store.has_theme(id) && !is_excluded(id) {
                        order.push(id.to_string());
                    }
                }
            }
        }
    }
    for id in store.list_theme_dirs() {
        if !is_excluded(&id) && id != "common" && !order.iter().any(|x| x == &id) {
            order.push(id);
        }
    }
    let mut out = Vec::new();
    for id in order {
        let path = store.theme_xml(&id);
        let src = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let root = match parse_xml(&src) {
            Ok(r) => r,
            Err(_) => continue,
        };
        let name = root.attr("name").unwrap_or(&id).to_string();
        let cc_theme = root.attr("cc_theme_id").map(|s| s.to_string());
        let prebuilt_count = root.children_named("char").count();
        let modular = cc_theme
            .as_deref()
            .map(|cc| store.cc_theme_xml(cc).is_file())
            .unwrap_or(false);
        let color = theme_accent(&id);
        out.push(ThemeSummary {
            id,
            name,
            cc_theme,
            prebuilt_count,
            modular,
            color,
        });
    }
    out
}

/// Business Friendly is deliberately not bundled. If a user has a local copy
/// they can still import it manually through Settings → Import theme.
fn is_excluded(id: &str) -> bool {
    let lower = id.to_lowercase();
    lower.contains("business") || lower.contains("vyond") || lower.contains("biz")
}

fn theme_accent(id: &str) -> [u8; 3] {
    match id {
        "custom" => [230, 57, 70],
        "action" => [255, 154, 60],
        "retro" => [233, 196, 106],
        "stick" => [116, 185, 255],
        "anime" => [199, 125, 255],
        "politic" | "politics2" => [72, 149, 239],
        "ben10" => [82, 196, 26],
        "domo" => [255, 143, 112],
        _ => [160, 170, 190],
    }
}

pub struct CatalogCache {
    store: AssetStore,
    cache: std::sync::Mutex<HashMap<String, Arc<ThemeCatalog>>>,
    summaries: Vec<ThemeSummary>,
}

impl CatalogCache {
    pub fn new(store: AssetStore) -> Self {
        let summaries = list_themes(&store);
        Self {
            store,
            cache: Default::default(),
            summaries,
        }
    }

    pub fn store(&self) -> &AssetStore {
        &self.store
    }

    pub fn set_store(&mut self, store: AssetStore) {
        self.summaries = list_themes(&store);
        self.store = store;
        self.cache.get_mut().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn summaries(&self) -> &[ThemeSummary] {
        &self.summaries
    }

    pub fn summary(&self, id: &str) -> Option<&ThemeSummary> {
        self.summaries.iter().find(|s| s.id == id)
    }

    pub fn get(&self, theme_id: &str) -> Result<Arc<ThemeCatalog>> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.get(theme_id) {
            return Ok(c.clone());
        }
        let cat = Arc::new(load_catalog(&self.store, theme_id)?);
        cache.insert(theme_id.to_string(), cat.clone());
        Ok(cat)
    }
}

pub fn load_catalog(store: &AssetStore, theme_id: &str) -> Result<ThemeCatalog> {
    let theme_path = store.theme_xml(theme_id);
    let theme_src = std::fs::read_to_string(&theme_path)
        .with_context(|| format!("missing theme.xml for theme '{theme_id}'"))?;
    let root = parse_xml(&theme_src)?;
    let name = root.attr("name").unwrap_or(theme_id).to_string();
    let cc_theme = root.attr("cc_theme_id").map(|s| s.to_string());

    let mut cat = ThemeCatalog {
        id: theme_id.to_string(),
        name,
        cc_theme: cc_theme.clone(),
        ..Default::default()
    };

    // ---- Theme asset library ------------------------------------------------
    collect_theme_assets(&mut cat, &root, theme_id, store);
    collect_prebuilt_characters(&mut cat, &root);

    // Wrapper: Offline keeps shared sounds, props and effects in `common`.
    // Themes reference them by id, so merge any entries the theme itself does
    // not define before the editor builds its asset trays.
    if theme_id != "common" {
        if let Ok(common_src) = std::fs::read_to_string(store.theme_xml("common")) {
            if let Ok(common_root) = parse_xml(&common_src) {
                merge_common_assets(&mut cat, &common_root, store);
            }
        }
    }

    // ---- Modular character creator -----------------------------------------
    if let Some(cc) = &cc_theme {
        if let Ok(cc_src) = std::fs::read_to_string(store.cc_theme_xml(cc)) {
            if let Ok(cc_root) = parse_xml(&cc_src) {
                merge_cc_catalog(&mut cat, &cc_root, store, cc);
            }
        }
    }

    Ok(cat)
}

/// Parse the theme library sections shared by every theme.
fn collect_theme_assets(cat: &mut ThemeCatalog, root: &XmlNode, theme_id: &str, store: &AssetStore) {
    for bg in root.children_named("background") {
        if !enabled(bg) {
            continue;
        }
        let id = bg.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let display = clean_name(bg.attr("name"), id);
        cat.backgrounds.push(AssetEntry {
            id: id.to_string(),
            name: display,
            file: id.to_string(),
            kind: AssetKind::Background,
            thumb: store
                .background_preview(theme_id, id)
                .map(|p| p.to_string_lossy().to_string()),
            is_default: bg.attr_bool("default"),
            ..Default::default()
        });
    }

    for cbg in root.children_named("compositebg") {
        if !enabled(cbg) {
            continue;
        }
        let id = cbg.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let mut composite = CompositeBackground::default();
        if let Some(bg) = cbg.child("bg") {
            composite.background = bg
                .child_text("file")
                .or_else(|| bg.attr("file"))
                .unwrap_or_default()
                .to_string();
            composite.colors = piece_colors(bg);
        }
        for layer in cbg.children_named("prop") {
            let file = layer
                .child_text("file")
                .or_else(|| layer.attr("file"))
                .unwrap_or_default()
                .to_string();
            if file.is_empty() {
                continue;
            }
            composite.layers.push(CompositeLayer {
                file,
                index: layer.attr("index").and_then(|s| s.parse().ok()).unwrap_or(0),
                x: num(layer.child_text("x")),
                y: num(layer.child_text("y")),
                scale_x: num_or(layer.child_text("xscale"), 1.0),
                scale_y: num_or(layer.child_text("yscale"), 1.0),
                rotation: num(layer.child_text("rotation")),
                face: layer
                    .child_text("face")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(1),
                colors: piece_colors(layer),
            });
        }
        composite.layers.sort_by_key(|l| l.index);
        let thumb = cbg.attr("thumb").map(|t| {
            store
                .theme_dir(theme_id)
                .join("bg")
                .join(t)
                .to_string_lossy()
                .to_string()
        });
        cat.composites.push(AssetEntry {
            id: id.to_string(),
            name: clean_name(cbg.attr("name"), id),
            file: String::new(),
            kind: AssetKind::Background,
            thumb,
            composite: Some(composite),
            is_default: cbg.attr_bool("default"),
            ..Default::default()
        });
    }

    for prop in root.children_named("prop") {
        if !enabled(prop) {
            continue;
        }
        // Composite prop entries are nested under <compositebg>, not here.
        if prop.child("file").is_some() || prop.attr("index").is_some() {
            continue;
        }
        let id = prop.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        cat.props.push(AssetEntry {
            id: id.to_string(),
            name: clean_name(prop.attr("name"), id),
            file: id.to_string(),
            kind: AssetKind::Prop,
            thumb: prop
                .attr("thumb")
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty()),
            // How the classic tray grouped its props.
            tags: ["holdable", "wearable"]
                .into_iter()
                .filter(|a| prop.attr_bool(a))
                .map(str::to_string)
                .collect(),
            ..Default::default()
        });
    }

    for sound in root.children_named("sound") {
        if !enabled(sound) {
            continue;
        }
        let id = sound.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        cat.sounds.push(AssetEntry {
            id: id.to_string(),
            name: clean_name(sound.attr("name"), id),
            file: id.to_string(),
            kind: AssetKind::Sound,
            tags: sound
                .children_named("tag")
                .map(|t| t.text_trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            duration_ms: sound
                .attr("duration")
                .and_then(|s| s.parse().ok())
                .or_else(|| {
                    sound
                        .child_text("duration")
                        .and_then(|s| s.parse().ok())
                }),
            subtype: sound.attr("subtype").unwrap_or_default().to_string(),
            ..Default::default()
        });
    }

    for bubble in root.children_named("bubble") {
        if !enabled(bubble) {
            continue;
        }
        let id = bubble.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        cat.bubbles.push(AssetEntry {
            id: id.to_string(),
            name: clean_name(bubble.attr("name"), id),
            file: String::new(),
            kind: AssetKind::Bubble,
            width: bubble.attr("w").and_then(|s| s.parse().ok()),
            height: bubble.attr("h").and_then(|s| s.parse().ok()),
            ..Default::default()
        });
    }

    for effect in root.children_named("effect") {
        if !enabled(effect) {
            continue;
        }
        let id = effect.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        cat.effects.push(AssetEntry {
            id: id.to_string(),
            name: clean_name(effect.attr("name"), id),
            file: id.to_string(),
            kind: AssetKind::Effect,
            thumb: effect
                .attr("thumb")
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty()),
            ..Default::default()
        });
    }
}

/// Merge entries from `common/theme.xml` without shadowing theme-specific
/// assets with the same id.
fn merge_common_assets(cat: &mut ThemeCatalog, root: &XmlNode, store: &AssetStore) {
    let mut common = ThemeCatalog {
        id: "common".into(),
        ..Default::default()
    };
    collect_theme_assets(&mut common, root, "common", store);

    fn merge(dst: &mut Vec<AssetEntry>, src: Vec<AssetEntry>) {
        for entry in src {
            if !dst
                .iter()
                .any(|e| e.id == entry.id && e.kind == entry.kind)
            {
                dst.push(entry);
            }
        }
    }
    merge(&mut cat.backgrounds, common.backgrounds);
    merge(&mut cat.composites, common.composites);
    merge(&mut cat.props, common.props);
    merge(&mut cat.sounds, common.sounds);
    merge(&mut cat.bubbles, common.bubbles);
    merge(&mut cat.effects, common.effects);
}

fn enabled(node: &XmlNode) -> bool {
    !matches!(node.attr("enable"), Some("N" | "n" | "0" | "false" | "FALSE"))
}

fn collect_prebuilt_characters(cat: &mut ThemeCatalog, root: &XmlNode) {
    for ch in root.children_named("char") {
        if !enabled(ch) {
            continue;
        }
        let id = ch.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let mut actions = Vec::new();
        collect_prebuilt_actions(ch, "", &mut actions);
        let mut facials = Vec::new();
        collect_prebuilt_facials(ch, &mut facials);

        // Some themes list the default/motion clips only as attributes.
        for (file, category) in [
            (ch.attr("default"), "Standing"),
            (ch.attr("motion"), "Motion"),
        ] {
            let Some(file) = file.filter(|f| !f.is_empty()) else {
                continue;
            };
            if !actions.iter().any(|a| a.file == file) {
                actions.push(PrebuiltAction {
                    id: file.trim_end_matches(".swf").to_string(),
                    name: file.trim_end_matches(".swf").replace('_', " "),
                    file: file.to_string(),
                    looped: true,
                    total_frames: 24,
                    category: category.into(),
                });
            }
        }
        cat.prebuilt.push(PrebuiltCharacter {
            id: id.to_string(),
            name: clean_name(ch.attr("name"), id),
            folder: id.to_string(),
            thumb: ch.attr("thumb").map(|s| s.to_string()),
            default_action: ch.attr("default").unwrap_or("stand.swf").to_string(),
            motion: ch.attr("motion").unwrap_or("walk.swf").to_string(),
            facing: ch.attr("facing").unwrap_or("left").to_string(),
            actions,
            facials,
        });
    }
}

fn collect_prebuilt_actions(node: &XmlNode, category: &str, out: &mut Vec<PrebuiltAction>) {
    for child in &node.children {
        match child.name.as_str() {
            "action" | "motion" => {
                if !enabled(child) {
                    continue;
                }
                let file = child.attr("id").unwrap_or_default();
                if file.is_empty() || out.iter().any(|a| a.file == file) {
                    continue;
                }
                let is_motion = child.name == "motion" || child.attr_bool("is_motion");
                out.push(PrebuiltAction {
                    id: file.trim_end_matches(".swf").to_string(),
                    name: clean_name(child.attr("name"), file),
                    file: file.to_string(),
                    looped: child
                        .attr("loop")
                        .map(|s| s != "N")
                        .unwrap_or(true),
                    total_frames: child
                        .attr("totalframe")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(if is_motion { 24 } else { 1 }),
                    category: category.to_string(),
                });
            }
            "category" => {
                let name = child.attr("name").unwrap_or(category);
                collect_prebuilt_actions(child, name, out);
            }
            _ => {
                // Tolerate additional wrappers around action lists.
                if !child.children.is_empty() {
                    collect_prebuilt_actions(child, category, out);
                }
            }
        }
    }
}

fn collect_prebuilt_facials(node: &XmlNode, out: &mut Vec<PrebuiltAction>) {
    for child in &node.children {
        match child.name.as_str() {
            "facial" => {
                if !enabled(child) {
                    continue;
                }
                let file = child.attr("id").unwrap_or_default();
                if file.is_empty() || out.iter().any(|a| a.file == file) {
                    continue;
                }
                out.push(PrebuiltAction {
                    id: file.trim_end_matches(".swf").to_string(),
                    name: clean_name(child.attr("name"), file),
                    file: file.to_string(),
                    looped: false,
                    total_frames: child
                        .attr("totalframe")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(1),
                    category: "Facial".into(),
                });
            }
            _ => {
                if !child.children.is_empty() {
                    collect_prebuilt_facials(child, out);
                }
            }
        }
    }
}

fn merge_cc_catalog(cat: &mut ThemeCatalog, root: &XmlNode, store: &AssetStore, cc_theme: &str) {
    // Colors
    for c in root.children_named("color") {
        let role = c.attr("r").unwrap_or_default().to_string();
        if role.is_empty() {
            continue;
        }
        let mut choices = Vec::new();
        for ch in c.children_named("choice") {
            if let Some(hex) = parse_hex(ch.text_trim()) {
                choices.push(color_hex(hex));
            }
        }
        cat.colors.push(ColorChoice {
            role,
            placeholder: c.attr("oc").and_then(parse_hex).map(color_hex),
            component: c.attr("component_type").unwrap_or_default().to_string(),
            parent_role: c.attr("parent_color_r").map(|s| s.to_string()),
            choices,
        });
    }

    // Faces
    for f in root.children_named("facial") {
        let id = f.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let selections = f
            .children_named("selection")
            .filter_map(|s| {
                let ty = s.attr("type")?;
                let state = s.attr("state_id")?;
                Some((ty.to_string(), state.to_string()))
            })
            .collect();
        cat.facials.push(FacialDef {
            id: id.to_string(),
            name: clean_name(f.attr("name"), id),
            selections,
        });
    }

    // Components and library items.
    for c in root.children_named("component") {
        if let Some(def) = component_from(c, true, store, cc_theme) {
            if def.category == "freeaction" {
                // Free actions are full-body animations; expose their files.
                let dir = store.cc_dir(cc_theme).join("freeaction").join(&def.id);
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    let mut states: Vec<ComponentState> = rd
                        .flatten()
                        .filter_map(|e| {
                            let name = e.file_name().to_string_lossy().to_string();
                            name.ends_with(".swf").then(|| ComponentState {
                                id: name.trim_end_matches(".swf").to_string(),
                                file: name,
                            })
                        })
                        .collect();
                    states.sort_by(|a, b| a.id.cmp(&b.id));
                    if !states.is_empty() {
                        let mut d = def;
                        d.states = states;
                        cat.components.push(d);
                        continue;
                    }
                }
            }
            cat.components.push(def);
        }
    }
    for lib in root.children_named("library") {
        if let Some(def) = component_from(lib, false, store, cc_theme) {
            cat.components.push(def);
        }
    }

    // Actions directly under the cc theme (rare).
    for a in root.children_named("action") {
        if let Some(def) = action_from(a) {
            cat.actions.push(def);
        }
    }

    // Bodyshapes
    for bs in root.children_named("bodyshape") {
        let id = bs.attr("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let mut shape = BodyShape {
            id: id.to_string(),
            name: clean_name(bs.attr("name"), id),
            default_action: bs.attr("default_action").unwrap_or("stand").to_string(),
            default_motion: bs.attr("default_motion").unwrap_or("walk").to_string(),
            tag: bs.attr("tag").unwrap_or_default().to_string(),
            thumb: bs.attr("thumb_path").map(|s| s.to_string()),
            ..Default::default()
        };

        if let Some(dc) = bs.child("default_char") {
            let design = crate::import::CharacterDesign::read(dc);
            shape.colors = design.colors;
            shape.parts = design.parts;
            shape.figure = design.figure;
        }

        // Body art (`upper_body`, `lower_body`, `skeleton`, ...) lives inside
        // `<bodyshape>` as `<component>` entries whose files sit in a folder
        // named after the component id. Some themes also use `<library>`
        // entries here, so accept both spellings.
        for child in bs
            .children_named("component")
            .chain(bs.children_named("library"))
        {
            // Libraries are single files, components have folders.
            let nested = child.name == "component";
            let Some(mut def) = component_from(child, nested, store, cc_theme) else {
                continue;
            };
            let known = cat.components.iter_mut();
            let mut known = known.filter(|c| c.category == def.category && c.id == def.id);
            match known.next() {
                // Listed for another shape too, or for all.
                Some(c) if !c.shapes.is_empty() => c.shapes.push(id.to_string()),
                Some(_) => {}
                None => {
                    def.shapes.push(id.to_string());
                    cat.components.push(def);
                }
            }
        }
        // The newer themes group their actions in packs.
        let packs = bs.children_named("actionpack").filter(|p| p.attr("enable") != Some("N"));
        for holder in std::iter::once(bs).chain(packs) {
            shape.actions.extend(holder.children_named("action").filter_map(action_from));
        }
        cat.bodyshapes.push(shape);
    }

    // Fallback: if a shape has no actions but a global list exists, share it.
    if cat.actions.is_empty() {
        if let Some(first) = cat.bodyshapes.first() {
            cat.actions = first.actions.clone();
        }
    }
    for shape in &mut cat.bodyshapes {
        if shape.actions.is_empty() {
            shape.actions = cat.actions.clone();
        }
        if shape.colors.is_empty() {
            for c in &cat.colors {
                if let Some(ch) = c.choices.first() {
                    shape.colors.insert(c.role.clone(), ch.clone());
                }
            }
        }
    }
}

fn component_from(
    node: &XmlNode,
    nested: bool,
    store: &AssetStore,
    cc_theme: &str,
) -> Option<ComponentDef> {
    let category = node.attr("type")?.to_string();
    let id = node.attr("id")?.to_string();
    if id.is_empty() {
        return None;
    }
    let mut states: Vec<ComponentState> = Vec::new();
    for s in node.children_named("state") {
        if let (Some(sid), Some(file)) = (s.attr("id"), s.attr("filename")) {
            states.push(ComponentState {
                id: sid.to_string(),
                file: file.to_string(),
            });
        }
    }
    if states.is_empty() {
        let fallback = store
            .resolve_cc_component(cc_theme, &category, &id, &format!("{id}.swf"), nested);
        if fallback.is_file() {
            states.push(ComponentState {
                id: "default".into(),
                file: format!("{id}.swf"),
            });
        }
    }
    if states.is_empty() {
        return None;
    }
    Some(ComponentDef {
        category,
        id: id.clone(),
        name: clean_name(node.attr("name"), &id),
        states,
        display_order: node
            .attr("display_order")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        thumb: node.attr("thumb").map(|s| s.to_string()).filter(|s| !s.is_empty()),
        nested,
        shapes: Vec::new(),
    })
}

fn action_from(node: &XmlNode) -> Option<ActionDef> {
    let id = node.attr("id")?.to_string();
    if id.is_empty() {
        return None;
    }
    let mut selections = Vec::new();
    let mut facial = None;
    let mut props = Vec::new();
    for s in node.children_named("selection") {
        let category = s.attr("type").unwrap_or_default().to_string();
        match category.as_str() {
            "facial" => {
                facial = s.attr("facial_id").map(|x| x.to_string());
            }
            "prop" => {
                if let Some(pid) = s.attr("id") {
                    props.push(pid.to_string());
                }
            }
            _ => {
                selections.push(Selection {
                    category,
                    state: s.attr("state_id").map(|x| x.to_string()),
                    facial: s.attr("facial_id").map(|x| x.to_string()),
                    asset: s.attr("id").map(|x| x.to_string()),
                });
            }
        }
    }
    for p in node.children_named("prop") {
        if let (Some(theme), Some(file)) = (p.attr("theme"), p.attr("id")) {
            props.push(format!("{theme}.{file}"));
        }
    }
    Some(ActionDef {
        name: clean_name(node.attr("name"), &id),
        id,
        looped: node.attr("loop").map(|s| s != "N").unwrap_or(true),
        total_frames: node
            .attr("totalframe")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1),
        is_motion: node.attr_bool("is_motion"),
        category: node
            .attr("category")
            .map(|s| prettify(s))
            .unwrap_or_else(|| "Actions".into()),
        facial,
        selections,
        props,
        enabled: node.attr("enable").map(|s| s != "N").unwrap_or(true),
    })
}

/// The recoloring given to one piece of a furnished background.
fn piece_colors(node: &XmlNode) -> BTreeMap<String, String> {
    node.children_named("color")
        .filter_map(|c| {
            let hex = crate::import::legacy_color(c.text_trim())?;
            Some((c.attr("r")?.to_string(), hex))
        })
        .collect()
}

fn clean_name(name: Option<&str>, fallback: &str) -> String {
    match name {
        Some(n) if !n.trim().is_empty() && n.trim() != "Y" && n.trim() != "N" => {
            n.trim().to_string()
        }
        _ => prettify(fallback.trim_end_matches(".swf")),
    }
}

pub(crate) fn prettify(s: &str) -> String {
    let s = s.trim_end_matches(".swf").replace(['_', '-'], " ");
    let mut out = String::with_capacity(s.len());
    let mut upper = true;
    for ch in s.chars() {
        if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
        if ch == ' ' {
            upper = true;
        }
    }
    out.trim().to_string()
}

fn num(s: Option<&str>) -> f32 {
    s.and_then(|v| v.parse().ok()).unwrap_or(0.0)
}

fn num_or(s: Option<&str>, default: f32) -> f32 {
    s.and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Build the initial cast entry for a theme. Modular themes use their first
/// available bodyshape; prebuilt themes use their first enabled character.
pub fn catalog_has_modular(cat: &ThemeCatalog) -> bool {
    !cat.bodyshapes.is_empty() && !cat.bodyshapes[0].parts.is_empty()
}

pub fn default_character(cat: &ThemeCatalog) -> Option<zapper_core::Character> {
    if let Some(bs) = cat.bodyshapes.first() {
        if !bs.parts.is_empty() {
            return Some(zapper_core::Character::from_bodyshape(
                cat,
                bs,
                zapper_core::new_id("char"),
                format!("{} 1", bs.name),
            ));
        }
    }
    if let Some(p) = cat.prebuilt.first() {
        return Some(zapper_core::Character::from_prebuilt(
            cat,
            p,
            zapper_core::new_id("char"),
            p.name.clone(),
        ));
    }
    None
}

#[allow(dead_code)]
fn _keep(_: &BTreeMap<String, String>) {}
