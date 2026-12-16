//! Character Creator: build a modular character from theme components.
//!
//! The preview is rendered by the same `StageRenderer` used by the video
//! maker and exporter, so what you assemble here is exactly what appears on
//! stage. No Flash movie is running — every part is a converted display list.

use std::collections::HashMap;

use eframe::egui::{self, RichText, TextureHandle, TextureOptions};
use zapper_assets::store::AssetStore;
use zapper_core::{
    new_id, ActionCue, Actor, Camera, Character, CharacterKind, ComponentDef, Figure,
    PartChoice, Project, Scene, SceneBackground, ThemeCatalog,
};
use zapper_render::Anatomy;

use crate::app::ZapperApp;
use crate::creator_stage::Grab;
use crate::theme::{self, MUTED};

/// The tab for the sizes of head and body.
pub(crate) const FIGURE: &str = "figure";
pub(crate) const DECORATION: &str = "facedecoration";

/// Parts in the order of the original creator.
const ORDER: &[&str] = &[
    "upper_body",
    "lower_body",
    "GoUpper",
    "GoLower",
    "GoHands",
    "GoBehindBody",
    "GoFeet",
    "faceshape",
    "hair",
    "beard",
    "mouth",
    "ear",
    "mustache",
    "eye",
    "eyebrow",
    "nose",
    "glasses",
    DECORATION,
];

/// Parts a character can do without.
pub(crate) const OPTIONAL: &[&str] = &[
    "glasses",
    "mustache",
    "beard",
    "eyebrow",
    "hair",
    "ear",
    "faceshape",
    "GoBehindBody",
    "eye",
    "mouth",
    "nose",
];

/// Older themes have a drawing with nothing on it under this number.
pub(crate) const BLANK: &str = "000";

/// `facedecoration_2` is a `facedecoration`.
fn part_kind(key: &str) -> &str {
    if key.starts_with(DECORATION) { DECORATION } else { key }
}

fn is_clothing(category: &str) -> bool {
    matches!(category, "upper_body" | "lower_body") || category.starts_with("Go")
}

pub(crate) struct CreatorState {
    pub character: Character,
    /// Action used for the preview (`stand`, `walk`, ...).
    pub action: String,
    /// Facial expression id, empty for the action's default.
    pub facial: String,
    /// Currently open part tab.
    pub category: String,
    /// The face decoration being worked on, as there can be several.
    pub piece: String,
    /// Look at the face instead of the whole character.
    pub close_up: bool,
    /// Play the selected action instead of holding frame 0.
    pub animating: bool,
    /// Preview clock, only advanced while animating.
    pub time: f32,
    pub preview: Option<TextureHandle>,
    last_preview_key: String,
    /// Where everything was in the last preview.
    pub(crate) anatomy: Anatomy,
    /// Camera positions for close-ups, so they hold still while parts change.
    faces: HashMap<String, Camera>,
    pub(crate) grab: Option<Grab>,
    /// The frame around the open tab's part, for tests to aim at.
    #[cfg(test)]
    pub frame: Option<egui::Rect>,
    pub thumbs: HashMap<String, TextureHandle>,
    /// The small pad with buttons to move, resize and turn a part.
    pub pad: bool,
    /// Looking at what the character can do, as behind the original's PREVIEW.
    pub trying: bool,
    undo: Vec<Character>,
    redo: Vec<Character>,
    /// The character after the last finished change.
    settled: Character,
    seed: u64,
}

impl CreatorState {
    pub fn new(catalog: &ThemeCatalog, _store: &AssetStore) -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let mut state = Self {
            character: Character::default(),
            action: "stand".into(),
            facial: String::new(),
            category: String::new(),
            piece: String::new(),
            close_up: false,
            animating: true,
            time: 0.0,
            preview: None,
            last_preview_key: String::new(),
            anatomy: Anatomy::default(),
            faces: HashMap::new(),
            grab: None,
            #[cfg(test)]
            frame: None,
            thumbs: HashMap::new(),
            pad: false,
            trying: false,
            undo: Vec::new(),
            redo: Vec::new(),
            settled: Character::default(),
            seed: 0x9E37_79B9_7F4A_7C15 ^ now.map_or(0, |d| d.as_nanos() as u64),
        };
        state.reset(catalog);
        state
    }

    fn reset(&mut self, catalog: &ThemeCatalog) {
        let character = if let Some(bs) = catalog.bodyshapes.first() {
            let name = if bs.id == "default" { "Character" } else { &bs.name };
            Character::from_bodyshape(catalog, bs, new_id("char"), format!("{name} 1"))
        } else if let Some(pb) = catalog.prebuilt.first() {
            Character::from_prebuilt(catalog, pb, new_id("char"), pb.name.clone())
        } else {
            Character {
                id: new_id("char"),
                name: "New Character".into(),
                theme_id: catalog.id.clone(),
                ..Default::default()
            }
        };
        self.start_with(character, catalog);
    }

    fn start_with(&mut self, character: Character, catalog: &ThemeCatalog) {
        self.action = catalog
            .bodyshape(&character.bodyshape)
            .map(|b| b.default_action.clone())
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| "stand".into());
        if character.kind == CharacterKind::Prebuilt {
            let id = character.prebuilt_id.as_deref().unwrap_or_default();
            if let Some(p) = catalog.prebuilt(id) {
                self.action = p.default_action.clone();
            }
        }
        self.facial.clear();
        self.settled = character.clone();
        self.character = character;
        self.undo.clear();
        self.redo.clear();
        self.category = creator_categories(catalog)
            .into_iter()
            .find(|c| c != FIGURE)
            .unwrap_or_default();
        self.piece.clear();
        self.trying = false;
        self.grab = None;
        self.time = 0.0;
        self.preview = None;
        self.last_preview_key.clear();
        self.thumbs.clear();
        self.faces.clear();
    }

    /// Keep in sync when the active theme changes.
    pub fn sync(&mut self, catalog: &ThemeCatalog) {
        let valid_shape = self.character.kind == CharacterKind::Prebuilt
            || catalog.bodyshape(&self.character.bodyshape).is_some();
        if self.character.theme_id != catalog.id || !valid_shape {
            self.reset(catalog);
        }
    }

    /// Continue working on an existing character.
    pub fn open(&mut self, character: Character, catalog: &ThemeCatalog) {
        self.start_with(character, catalog);
    }

    /// Remember finished changes, one step for each drag or click.
    fn settle(&mut self) {
        if self.character != self.settled {
            let before = std::mem::replace(&mut self.settled, self.character.clone());
            self.undo.push(before);
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn can_step(&self, forward: bool) -> bool {
        let list = if forward { &self.redo } else { &self.undo };
        !list.is_empty() || (!forward && self.character != self.settled)
    }

    /// Undo, or redo when `forward`.
    pub fn step(&mut self, forward: bool) {
        self.settle();
        self.grab = None;
        let (from, to) = if forward {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(then) = from.pop() {
            to.push(std::mem::replace(&mut self.character, then));
            self.settled = self.character.clone();
        }
    }

    fn pick(&mut self, n: usize) -> usize {
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.seed >> 33) as usize) % n.max(1)
    }

    /// Change a colour, and those that follow it: eyelids have the skin's.
    pub(crate) fn set_color(&mut self, catalog: &ThemeCatalog, role: &str, hex: &str) {
        if let Some(part) = self.character.parts.get_mut(&self.piece) {
            if self.category == DECORATION && role.starts_with("ccDec") {
                part.colors.insert(role.to_string(), hex.to_string());
                return;
            }
        }
        let follows = |c: &&zapper_core::ColorChoice| c.parent_role.as_deref() == Some(role);
        for c in catalog.colors.iter().filter(follows) {
            self.character.colors.insert(c.role.clone(), hex.to_string());
        }
        self.character.colors.insert(role.to_string(), hex.to_string());
    }

    pub(crate) fn color(&self, role: &str) -> Option<&String> {
        let own = self.character.parts.get(&self.piece).filter(|_| self.category == DECORATION);
        let own = own.and_then(|p| p.colors.get(role));
        own.or_else(|| self.character.colors.get(role))
    }

    pub(crate) fn randomize_colors(&mut self, catalog: &ThemeCatalog) {
        for c in catalog.colors.iter().filter(|c| !c.choices.is_empty()) {
            if c.parent_role.as_deref().is_none_or(str::is_empty) {
                let i = self.pick(c.choices.len());
                self.set_color(catalog, &c.role, &c.choices[i]);
            }
        }
    }

    /// Dress somebody up at random.
    pub(crate) fn surprise(&mut self, catalog: &ThemeCatalog) {
        self.randomize_colors(catalog);
        for category in creator_categories(catalog) {
            if matches!(category.as_str(), FIGURE | DECORATION) {
                continue;
            }
            let rare = matches!(category.as_str(), "mustache" | "beard" | "glasses" | "GoBehindBody");
            let choices = choices(catalog, &self.character, &category);
            let i = self.pick(choices.len());
            if rare && self.pick(4) != 0 {
                self.character.parts.remove(&category);
            } else if let Some(def) = choices.get(i) {
                self.set_part(catalog, &category, &def.id);
            }
        }
    }

    pub(crate) fn set_bodyshape(&mut self, catalog: &ThemeCatalog, id: &str) {
        let Some(bs) = catalog.bodyshape(id) else {
            return;
        };
        let old = self.character.clone();
        let mut ch = Character::from_bodyshape(catalog, bs, old.id, old.name);
        // The face and the colours stay. Clothes are cut for one shape.
        ch.colors.extend(old.colors);
        ch.figure = old.figure;
        ch.parts.retain(|k, _| is_clothing(k) || matches!(k.as_str(), "skeleton" | "freeaction"));
        for (key, part) in old.parts {
            let suits = catalog
                .component(&key, &part.id)
                .is_some_and(|def| def.shapes.is_empty() || def.shapes.iter().any(|s| s == id));
            if suits || !(is_clothing(&key) || matches!(key.as_str(), "skeleton" | "freeaction")) {
                ch.parts.insert(key, part);
            }
        }
        self.character = ch;
        if catalog.action_for(Some(id), &self.action).is_none() {
            self.action = if bs.default_action.is_empty() {
                "stand".into()
            } else {
                bs.default_action.clone()
            };
        }
    }

    /// Wear a part. It goes where the one it replaces was. Decorations are
    /// added to those already there.
    pub(crate) fn set_part(&mut self, catalog: &ThemeCatalog, category: &str, id: &str) {
        if id.is_empty() {
            let gone = |k: &String| k == category || k.starts_with(&format!("{category}_"));
            self.character.parts.retain(|k, _| !gone(k));
            return;
        }
        let mut key = category.to_string();
        if category == DECORATION {
            let free = (1..).map(|n| format!("{DECORATION}_{n}"));
            key = free.into_iter().find(|k| !self.character.parts.contains_key(k)).unwrap();
            self.piece = key.clone();
        }
        let part = self.character.parts.entry(key).or_default();
        part.id = id.to_string();
        part.state = catalog
            .component(category, id)
            .and_then(|def| {
                let plain = def.states.iter().find(|s| s.id.ends_with("default"));
                plain.or(def.states.first()).map(|s| s.id.clone())
            })
            .unwrap_or_else(|| "default".into());
        if category == "hair" {
            // Long hair has a piece behind the body in some themes.
            let back = catalog.component("GoHair", id).map(|_| id);
            match back {
                Some(id) => self.set_part(catalog, "GoHair", id),
                None => drop(self.character.parts.remove("GoHair")),
            }
        }
    }

    /// The part that is moved and resized: the open tab's.
    pub(crate) fn active(&self) -> Option<&str> {
        if self.category != DECORATION {
            let key = self.category.as_str();
            return self.character.parts.contains_key(key).then_some(key);
        }
        let worn = |k: &&String| k.starts_with(DECORATION);
        let mut all = self.character.parts.keys().filter(worn);
        let last = all.clone().last();
        all.find(|k| **k == self.piece).or(last).map(String::as_str)
    }

    /// Where a part that was just put on is kept.
    pub(crate) fn active_key(&self, category: &str) -> String {
        if category == DECORATION { self.piece.clone() } else { category.to_string() }
    }

    pub(crate) fn active_part(&mut self) -> Option<&mut PartChoice> {
        let key = self.active()?.to_string();
        self.character.parts.get_mut(&key)
    }

    /// Whether the open tab's part can be moved at all.
    pub(crate) fn movable(&self) -> bool {
        self.category == FIGURE
            || self
                .active()
                .is_some_and(|k| !is_clothing(k) && !self.anatomy.fixed.iter().any(|f| f == k))
    }
}

/// What can be chosen for one kind of part on this body.
pub(crate) fn choices<'a>(
    catalog: &'a ThemeCatalog,
    character: &Character,
    category: &str,
) -> Vec<&'a ComponentDef> {
    let mut defs = catalog.components_in(category);
    defs.retain(|d| d.shapes.is_empty() || d.shapes.contains(&character.bodyshape));
    // An empty drawing, which is what "None" is for.
    defs.retain(|d| d.id != BLANK || !OPTIONAL.contains(&category));
    defs.sort_by(|a, b| (a.display_order, &a.name).cmp(&(b.display_order, &b.name)));
    defs
}

/// Tabs of the creator for a theme.
pub(crate) fn creator_categories(catalog: &ThemeCatalog) -> Vec<String> {
    let has = |cat: &&&str| catalog.components.iter().any(|c| c.category == **cat);
    let mut out: Vec<String> = ORDER.iter().filter(has).map(|c| c.to_string()).collect();
    if !out.is_empty() {
        out.insert(0, FIGURE.into());
    }
    out
}

pub(crate) fn category_label(cat: &str) -> &str {
    match cat {
        FIGURE => "Head & body",
        "upper_body" | "GoUpper" => "Top",
        "lower_body" | "GoLower" => "Bottoms",
        "GoHands" => "Hands",
        "GoBehindBody" => "Back",
        "GoFeet" => "Shoes",
        "faceshape" => "Face",
        "hair" => "Hair",
        "eye" => "Eyes",
        "eyebrow" => "Eyebrows",
        "nose" => "Nose",
        "mustache" => "Mustache",
        "beard" => "Beard",
        "mouth" => "Mouth",
        "ear" => "Ears",
        "glasses" => "Glasses",
        c if c.starts_with(DECORATION) => "Extras",
        c => c,
    }
}

fn preview_project(
    character: &Character,
    action: &str,
    facial: &str,
    scale: f32,
    feet_y: f32,
) -> Project {
    let mut project = Project {
        theme_id: character.theme_id.clone(),
        title: "Character preview".into(),
        ..Default::default()
    };
    project.ensure_cast(character.clone());
    let mut actor = Actor::new(character, 1);
    actor.x = 275.0;
    actor.y = feet_y;
    actor.scale = scale;
    actor.cues = vec![ActionCue {
        time: 0.0,
        action_id: action.to_string(),
        facial_id: if facial.is_empty() {
            None
        } else {
            Some(facial.to_string())
        },
        looped: true,
        phase: 0.0,
        speed: 1.0,
    }];
    let mut scene = Scene {
        name: "Preview".into(),
        duration: 8.0,
        background: Some(SceneBackground {
            color: Some(theme::BACKDROP_HEX.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    scene.actors.push(actor);
    project.scenes = vec![scene];
    project
}

impl ZapperApp {
    /// Camera for a close-up of the face. It does not follow changes to the
    /// design, or the picture would slip away under the pointer.
    fn face_camera(&mut self, action: &str) -> Camera {
        let ch = &self.creator.character;
        let key = format!("{}|{action}", ch.bodyshape);
        if let Some(camera) = self.creator.faces.get(&key) {
            return camera.clone();
        }
        let mut plain = ch.clone();
        plain.figure = Default::default();
        let project = preview_project(&plain, action, "", 1.15, 348.0);
        let actor = &project.scenes[0].actors[0];
        let found = self.renderer.anatomy(&project, actor, 0.0);
        let face = found.as_ref().and_then(|a| {
            let named = |n: &str| a.parts.iter().find(|(k, _)| k == n).map(|(_, b)| *b);
            named("faceshape").or_else(|| named("hair"))
        });
        let [x0, y0, x1, y1] = face.unwrap_or([220.0, 60.0, 330.0, 170.0]);
        let zoom = (200.0 / (y1 - y0).max(1.0)).clamp(1.0, 6.0);
        let camera = Camera {
            x: (275.0 - (x0 + x1) * 0.5) * zoom,
            // Hats and hair need room above.
            y: (180.0 - (y0 + y1) * 0.5) * zoom + 20.0,
            zoom,
            ..Default::default()
        };
        if face.is_some() {
            self.creator.faces.insert(key, camera.clone());
        }
        camera
    }

    /// What the creator's stage looks through.
    pub(crate) fn creator_camera(&mut self) -> Camera {
        if self.creator.close_up {
            let action = self.creator.action.clone();
            self.face_camera(&action)
        } else {
            Camera::default()
        }
    }

    /// Draw the character as large as it is shown and note where its parts are.
    pub(crate) fn render_creator_preview(&mut self, ctx: &egui::Context, width: u32) {
        let frame = if self.creator.animating {
            (self.creator.time * 24.0).floor() as i64
        } else {
            0
        };
        let camera = self.creator_camera();
        let c = &self.creator;
        let look = serde_json::to_string(&c.character).unwrap_or_default();
        let key = format!("{look}|{}|{}|{}|{width}|{frame}", c.action, c.facial, c.close_up);
        if c.last_preview_key == key && c.preview.is_some() {
            return;
        }
        let mut project = preview_project(&c.character, &c.action, &c.facial, 1.15, 348.0);
        let t = frame as f32 / 24.0;
        let actor = &project.scenes[0].actors[0];
        self.creator.anatomy = self.renderer.anatomy(&project, actor, t).unwrap_or_default();
        project.scenes[0].camera = camera;
        let height = width * 360 / 550;
        let pixmap = self.renderer.render_project(&project, t + 0.0005, width, height);
        let image = egui::ColorImage::from_rgba_premultiplied(
            [pixmap.width() as usize, pixmap.height() as usize],
            pixmap.data(),
        );
        match &mut self.creator.preview {
            Some(tex) => tex.set(image, TextureOptions::LINEAR),
            None => {
                self.creator.preview =
                    Some(ctx.load_texture("creator_preview", image, TextureOptions::LINEAR))
            }
        }
        self.creator.last_preview_key = key;
    }

    pub(crate) fn creator_ui(&mut self, ctx: &egui::Context) {
        // Characters are made in the theme the tray shows.
        let catalog = self.shelf.clone();
        self.creator.sync(&catalog);
        if self.creator.animating {
            // Parts hold still while one is being moved.
            if self.creator.grab.is_none() {
                let dt = ctx.input(|i| i.stable_dt).min(0.05);
                self.creator.time = (self.creator.time + dt) % 8.0;
            }
            ctx.request_repaint();
        }
        self.creator_bar(ctx, &catalog);
        self.creator_person(ctx, &catalog);
        self.creator_chooser(ctx, &catalog);
        if !ctx.input(|i| i.pointer.any_down()) {
            self.creator.settle();
        }
    }

    /// The decorations that are worn, as there can be several.
    pub(crate) fn worn_decorations(&mut self, ui: &mut egui::Ui) {
        let decorations: Vec<String> = self.creator.character.parts.keys()
            .filter(|k| k.starts_with(DECORATION))
            .cloned()
            .collect();
        if self.creator.category == DECORATION && !decorations.is_empty() {
            let active = self.creator.active().map(str::to_string);
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                theme::muted(ui, "Wearing:");
                for (i, key) in decorations.iter().enumerate() {
                    let on = active.as_deref() == Some(key);
                    if ui.selectable_label(on, format!("{}", i + 1)).clicked() {
                        self.creator.piece = key.clone();
                    }
                    if on && ui.small_button("Take off").clicked() {
                        remove = Some(key.clone());
                    }
                }
            });
            if let Some(key) = remove {
                self.creator.character.parts.remove(&key);
            }
        }
    }

    /// Exact numbers for where the open tab's part sits on the face.
    pub(crate) fn placement_ui(&mut self, ui: &mut egui::Ui) {
        let pair = matches!(self.creator.category.as_str(), "eye" | "eyebrow" | "glasses");
        let Some(part) = self.creator.active_part() else {
            return;
        };
        let mut reset = false;
        egui::CollapsingHeader::new(RichText::new("Exact values").size(12.5))
            .default_open(false)
            .show(ui, |ui| {
                egui::Grid::new("cc_place").num_columns(2).spacing([8.0, 3.0]).show(ui, |ui| {
                    let width = (ui.available_width() - 120.0).clamp(90.0, 220.0);
                    ui.spacing_mut().slider_width = width;
                    let mut row = |name: &str, value: &mut f32, range, step: f64| {
                        ui.label(RichText::new(name).size(12.0).color(MUTED));
                        ui.add(theme::slider(value, range).step_by(step).max_decimals(2));
                        ui.end_row();
                    };
                    let mut size = (part.scale_x + part.scale_y) * 0.5;
                    let before = size;
                    row("Sideways", &mut part.x, -60.0..=60.0, 0.5);
                    row("Up and down", &mut part.y, -60.0..=60.0, 0.5);
                    row("Size", &mut size, 0.2..=3.0, 0.01);
                    if size != before && before > 0.0 {
                        part.scale_x *= size / before;
                        part.scale_y *= size / before;
                    }
                    row("Width", &mut part.scale_x, 0.2..=3.0, 0.01);
                    row("Height", &mut part.scale_y, 0.2..=3.0, 0.01);
                    row("Turn", &mut part.rotation, -180.0..=180.0, 1.0);
                    if pair {
                        row("Apart", &mut part.offset, -40.0..=40.0, 0.5);
                    }
                });
                reset = ui.small_button("Put it back").clicked();
            });
        if reset {
            let plain = PartChoice::default();
            (part.x, part.y, part.rotation, part.offset) = (plain.x, plain.y, plain.rotation, plain.offset);
            (part.scale_x, part.scale_y) = (plain.scale_x, plain.scale_y);
        }
    }

    /// Sizes of head and body, with the original's four ready-made ones.
    pub(crate) fn figure_ui(&mut self, ui: &mut egui::Ui, catalog: &ThemeCatalog) {
        theme::section(ui, "Proportions");
        let presets = figure_presets(catalog.cc_theme.as_deref().unwrap_or(""));
        let figure = &mut self.creator.character.figure;
        ui.horizontal_wrapped(|ui| {
            for (name, preset) in ["Tall", "Normal", "Big head", "Cartoon"].iter().zip(presets) {
                if ui.selectable_label(*figure == preset, *name).clicked() {
                    *figure = preset;
                }
            }
        });
        ui.add_space(6.0);
        egui::Grid::new("cc_figure").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 130.0).clamp(90.0, 220.0);
            let mut row = |name: &str, value: &mut f32, range, step: f64| {
                ui.label(RichText::new(name).size(12.0).color(MUTED));
                ui.add(theme::slider(value, range).step_by(step).max_decimals(2));
                ui.end_row();
            };
            row("Body width", &mut figure.body.0, 0.4..=2.0, 0.01);
            row("Body height", &mut figure.body.1, 0.4..=2.0, 0.01);
            row("Head width", &mut figure.head.0, 0.3..=3.0, 0.01);
            row("Head height", &mut figure.head.1, 0.3..=3.0, 0.01);
            row("Head sideways", &mut figure.head_at.0, -60.0..=60.0, 0.5);
            row("Head up/down", &mut figure.head_at.1, -60.0..=60.0, 0.5);
        });
        theme::muted(ui, "You can also drag the head on the character.");
        if catalog.bodyshapes.len() > 1 {
            ui.add_space(8.0);
            theme::section(ui, "Body");
            ui.horizontal_wrapped(|ui| {
                for shape in &catalog.bodyshapes {
                    let on = self.creator.character.bodyshape == shape.id;
                    if ui.selectable_label(on, RichText::new(&shape.name).size(14.0)).clicked() && !on {
                        self.creator.set_bodyshape(catalog, &shape.id);
                    }
                }
            });
        }
    }
}

/// Head and body sizes the original offered, by kind of character.
fn figure_presets(cc_theme: &str) -> [Figure; 4] {
    let (head, body, at) = match cc_theme {
        "cc2" => (
            [0.83, 1.0, 1.49, 1.18],
            [1.35, 1.0, 0.74, 1.0],
            [(0.0, 4.0), (0.0, 0.0), (0.0, -6.0), (-13.0, 20.0)],
        ),
        "chibi" | "ninja" => ([1.0, 0.9, 1.1, 1.25], [1.0, 1.1, 0.9, 0.8], [(0.0, 0.0); 4]),
        _ => ([0.8, 1.0, 1.2, 1.6], [1.2, 1.0, 0.8, 0.8], [(0.0, 0.0); 4]),
    };
    std::array::from_fn(|i| Figure {
        body: (body[i], body[i]),
        head: (head[i], head[i]),
        head_at: at[i],
    })
}

/// Colours of a character, those of the open tab first.
pub(crate) fn color_roles(character: &Character, catalog: &ThemeCatalog, category: &str) -> Vec<String> {
    let mut out: Vec<&zapper_core::ColorChoice> = catalog.colors.iter().collect();
    if character.kind != CharacterKind::Modular {
        return Vec::new();
    }
    // Nobody needs the colour of glasses they are not wearing.
    let worn = |of: &str| character.parts.keys().any(|k| part_kind(k) == part_kind(of));
    out.retain(|c| c.component == "bodyshape" || c.component == category || worn(&c.component));
    out.sort_by_key(|c| (c.component != category, c.component != "bodyshape"));
    out.into_iter().map(|c| c.role.clone()).collect()
}
