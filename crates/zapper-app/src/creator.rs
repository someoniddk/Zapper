//! Character Creator: build a modular character from theme components.
//!
//! The preview is rendered by the same `StageRenderer` used by the video
//! maker and exporter, so what you assemble here is exactly what appears on
//! stage. No Flash movie is running — every part is a converted display list.

use eframe::egui::{
    self, Align, Color32, Layout, Rect, RichText, Sense, TextureHandle, TextureOptions, Vec2,
};
use zapper_assets::store::AssetStore;
use zapper_core::{
    new_id, role_label, ActionCue, Actor, Camera, Character, CharacterKind, PartChoice, Project,
    Scene, ThemeCatalog,
};

use crate::app::{Mode, ZapperApp};
use crate::theme::{self, ACCENT, CYAN, MUTED, TEXT};

/// Categories shown first in the creator. Everything else follows in catalog
/// order so unusual themes still expose their parts.
const PREFERRED: &[&str] = &[
    "faceshape",
    "hair",
    "fronthair",
    "backhair",
    "eyebrow",
    "eye",
    "nose",
    "mouth",
    "ear",
    "glasses",
    "facedecoration",
    "beard",
    "mustache",
    "upper_body",
    "lower_body",
];

/// Categories that are not directly customisable.
const HIDDEN: &[&str] = &["skeleton", "bodyshape"];

pub(crate) struct CreatorState {
    pub character: Character,
    /// Action used for the preview (`stand`, `walk`, ...).
    pub action: String,
    /// Facial expression id, empty for the action's default.
    pub facial: String,
    /// Currently open component category.
    pub category: String,
    /// Play the selected action instead of holding frame 0.
    pub animating: bool,
    /// Preview clock, only advanced while animating.
    pub time: f32,
    pub preview: Option<TextureHandle>,
    last_preview_key: String,
    pub thumbs: std::collections::HashMap<String, TextureHandle>,
    seed: u64,
}

impl CreatorState {
    pub fn new(catalog: &ThemeCatalog, _store: &AssetStore) -> Self {
        let mut state = Self {
            character: Character::default(),
            action: "stand".into(),
            facial: String::new(),
            category: String::new(),
            animating: true,
            time: 0.0,
            preview: None,
            last_preview_key: String::new(),
            thumbs: std::collections::HashMap::new(),
            seed: 0x9E37_79B9_7F4A_7C15,
        };
        state.reset(catalog);
        state
    }

    fn reset(&mut self, catalog: &ThemeCatalog) {
        let character = if let Some(bs) = catalog.bodyshapes.first() {
            Character::from_bodyshape(catalog, bs, new_id("char"), format!("{} 1", bs.name))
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
        self.action = catalog
            .bodyshape(&character.bodyshape)
            .map(|b| b.default_action.clone())
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| "stand".into());
        self.facial.clear();
        self.character = character;
        self.category = creator_categories(catalog)
            .into_iter()
            .next()
            .unwrap_or_default();
        self.time = 0.0;
        self.preview = None;
        self.last_preview_key.clear();
        self.thumbs.clear();
    }

    /// Keep in sync when the active theme changes.
    pub fn sync(&mut self, catalog: &ThemeCatalog) {
        let valid_shape = self.character.kind == CharacterKind::Prebuilt
            || catalog.bodyshape(&self.character.bodyshape).is_some();
        if self.character.theme_id != catalog.id || !valid_shape {
            self.reset(catalog);
        }
    }

    fn pick_seed(&mut self) -> u64 {
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.seed ^ (self.seed >> 33)
    }

    fn randomize_colors(&mut self, catalog: &ThemeCatalog) {
        for c in &catalog.colors {
            if c.choices.is_empty() {
                continue;
            }
            let i = (self.pick_seed() as usize) % c.choices.len();
            self.character
                .colors
                .insert(c.role.clone(), c.choices[i].clone());
        }
        self.touch();
    }

    fn set_bodyshape(&mut self, catalog: &ThemeCatalog, id: &str) {
        let Some(bs) = catalog.bodyshape(id) else {
            return;
        };
        let old_colors = self.character.colors.clone();
        let mut ch = Character::from_bodyshape(
            catalog,
            bs,
            self.character.id.clone(),
            self.character.name.clone(),
        );
        // Keep the user's palette where the new bodyshape supports the role.
        for (role, value) in old_colors {
            if ch.colors.contains_key(&role) {
                ch.colors.insert(role, value);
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
        self.touch();
    }

    fn set_part(&mut self, catalog: &ThemeCatalog, category: &str, id: &str) {
        let state = if id.is_empty() {
            "default".to_string()
        } else {
            catalog
                .component(category, id)
                .and_then(|def| {
                    def.states
                        .iter()
                        .find(|s| s.id == "default")
                        .or_else(|| def.states.first())
                })
                .map(|s| s.id.clone())
                .unwrap_or_else(|| "default".into())
        };
        self.character.parts.insert(
            category.to_string(),
            PartChoice {
                id: id.to_string(),
                state,
                ..Default::default()
            },
        );
        self.touch();
    }

    fn set_state(&mut self, category: &str, state: &str) {
        if let Some(part) = self.character.parts.get_mut(category) {
            part.state = state.to_string();
            self.touch();
        }
    }

    fn touch(&mut self) {
        self.last_preview_key.clear();
    }

    fn preview_key(&self) -> String {
        let mut key = String::new();
        key.push_str(&self.character.bodyshape);
        key.push('|');
        key.push_str(&self.action);
        key.push('|');
        key.push_str(&self.facial);
        for (cat, part) in &self.character.parts {
            key.push('|');
            key.push_str(cat);
            key.push('=');
            key.push_str(&part.id);
            key.push('#');
            key.push_str(&part.state);
        }
        for (role, value) in &self.character.colors {
            key.push('|');
            key.push_str(role);
            key.push('=');
            key.push_str(value);
        }
        key
    }

    pub(crate) fn signature(&self) -> String {
        let parts = self
            .character
            .parts
            .iter()
            .map(|(c, p)| format!("{c}={}#{}", p.id, p.state))
            .collect::<Vec<_>>()
            .join("&");
        let colors = self
            .character
            .colors
            .iter()
            .map(|(r, v)| format!("{r}={v}"))
            .collect::<Vec<_>>()
            .join("&");
        format!("{}|{}|{}|{}|{}", self.character.bodyshape, self.action, self.facial, parts, colors)
    }
}

/// Categories present in the theme's component library, in creator order.
pub(crate) fn creator_categories(catalog: &ThemeCatalog) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let has = |cat: &str| catalog.components.iter().any(|c| c.category == cat);
    for cat in PREFERRED {
        if has(cat) && !out.iter().any(|c| c == cat) {
            out.push((*cat).to_string());
        }
    }
    let mut rest: Vec<String> = catalog
        .components
        .iter()
        .map(|c| c.category.clone())
        .filter(|c| !HIDDEN.contains(&c.as_str()) && !out.contains(c))
        .collect();
    rest.sort();
    rest.dedup();
    out.extend(rest);
    out
}

fn category_label(cat: &str) -> String {
    cat.split('_')
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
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
    }];
    let mut scene = Scene {
        name: "Preview".into(),
        duration: 8.0,
        ..Default::default()
    };
    scene.actors.push(actor);
    project.scenes = vec![scene];
    project
}

impl ZapperApp {
    /// Render the character preview at 550×360 and refresh the texture.
    fn render_creator_preview(&mut self, ctx: &egui::Context) {
        let key = self.creator.preview_key();
        let frame = if self.creator.animating {
            (self.creator.time * 24.0).floor() as i64
        } else {
            0
        };
        let full = format!("{key}|{frame}");
        if self.creator.last_preview_key == full && self.creator.preview.is_some() {
            return;
        }
        let project = preview_project(
            &self.creator.character,
            &self.creator.action,
            &self.creator.facial,
            1.15,
            348.0,
        );
        let t = if self.creator.animating {
            self.creator.time
        } else {
            0.0
        };
        let pixmap = self.renderer.render_project(&project, t, 550, 360);
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [pixmap.width() as usize, pixmap.height() as usize],
            pixmap.data(),
        );
        match &mut self.creator.preview {
            Some(tex) => tex.set(image, TextureOptions::LINEAR),
            None => {
                self.creator.preview = Some(ctx.load_texture(
                    "creator_preview",
                    image,
                    TextureOptions::LINEAR,
                ))
            }
        }
        self.creator.last_preview_key = full;
    }

    /// Small full-character thumbnail for a component choice.
    fn creator_thumbnail(
        &mut self,
        ctx: &egui::Context,
        category: &str,
        id: &str,
        state: &str,
    ) -> Option<TextureHandle> {
        let key = format!(
            "cc:{}:{}:{}:{}",
            category,
            id,
            state,
            self.creator.signature()
        );
        if let Some(t) = self.creator.thumbs.get(&key) {
            return Some(t.clone());
        }
        if self.creator.thumbs.len() > 256 {
            self.creator.thumbs.clear();
        }
        let mut ch = self.creator.character.clone();
        ch.parts.insert(
            category.to_string(),
            PartChoice {
                id: id.to_string(),
                state: state.to_string(),
                ..Default::default()
            },
        );
        let mut project = preview_project(&ch, "stand", "", 1.15, 348.0);
        // Head components are tiny on a full-body thumb; zoom the camera into
        // the face for those categories, like the classic creator did.
        if !matches!(category, "upper_body" | "lower_body") {
            project.scenes[0].camera = Camera {
                x: 0.0,
                y: -20.0,
                zoom: 2.6,
                rotation: 0.0,
                keys: Vec::new(),
            };
        }
        let pixmap = self.renderer.render_project(&project, 0.0, 220, 144);
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [pixmap.width() as usize, pixmap.height() as usize],
            pixmap.data(),
        );
        let tex = ctx.load_texture(key.clone(), image, TextureOptions::LINEAR);
        self.creator.thumbs.insert(key, tex.clone());
        Some(tex)
    }

    pub(crate) fn creator_ui(&mut self, ctx: &egui::Context) {
        let catalog = self.catalog.clone();
        self.creator.sync(&catalog);

        if self.creator.animating {
            let dt = ctx.input(|i| i.stable_dt).min(0.05);
            self.creator.time = (self.creator.time + dt) % 8.0;
            ctx.request_repaint();
        }
        self.render_creator_preview(ctx);

        self.creator_left(ctx, &catalog);
        self.creator_right(ctx, &catalog);
        self.creator_stage(ctx, &catalog);
    }

    fn creator_left(&mut self, ctx: &egui::Context, catalog: &ThemeCatalog) {
        egui::SidePanel::left("creator_parts")
            .resizable(true)
            .default_width(318.0)
            .width_range(250.0..=440.0)
            .frame(theme::panel_frame())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("BUILD").size(12.0).color(MUTED).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        theme::muted(ui, format!("{} parts", catalog.components.len()));
                    });
                });
                ui.add_space(2.0);

                let categories = creator_categories(catalog);
                if categories.is_empty() {
                    theme::muted(
                        ui,
                        "This theme has no modular parts. Pick a prebuilt character instead.",
                    );
                    return;
                }
                if !categories.contains(&self.creator.category) {
                    self.creator.category = categories[0].clone();
                }
                let current = self.creator.category.clone();
                egui::ComboBox::from_id_salt("cc_category")
                    .selected_text(category_label(&current))
                    .width(ui.available_width() - 8.0)
                    .show_ui(ui, |ui| {
                        for cat in &categories {
                            if ui
                                .selectable_label(*cat == current, category_label(cat))
                                .clicked()
                            {
                                self.creator.category = cat.clone();
                            }
                        }
                    });

                // Compact category strip for quick switching.
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for cat in &categories {
                        let selected = *cat == self.creator.category;
                        if ui
                            .selectable_label(selected, RichText::new(category_label(cat)).size(11.0))
                            .clicked()
                        {
                            self.creator.category = cat.clone();
                        }
                    }
                });
                ui.separator();

                let category = self.creator.category.clone();
                let current_part = self
                    .creator
                    .character
                    .parts
                    .get(&category)
                    .map(|p| p.id.clone())
                    .unwrap_or_default();
                let current_state = self
                    .creator
                    .character
                    .parts
                    .get(&category)
                    .map(|p| p.state.clone())
                    .unwrap_or_else(|| "default".into());

                // State selector for the active component.
                let state_def = catalog
                    .component(&category, &current_part)
                    .filter(|def| def.states.len() > 1);
                if let Some(def) = state_def {
                    let states: Vec<(String, String)> = def
                        .states
                        .iter()
                        .map(|s| (s.id.clone(), s.id.replace('_', " ")))
                        .collect();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Variant").size(11.5).color(MUTED));
                        egui::ComboBox::from_id_salt("cc_part_state")
                            .selected_text(
                                states
                                    .iter()
                                    .find(|(id, _)| *id == current_state)
                                    .map(|(_, n)| n.clone())
                                    .unwrap_or_else(|| current_state.clone()),
                            )
                            .width(170.0)
                            .show_ui(ui, |ui| {
                                for (id, name) in &states {
                                    if ui
                                        .selectable_label(current_state == *id, name)
                                        .clicked()
                                    {
                                        self.creator.set_state(&category, id);
                                    }
                                }
                            });
                    });
                    ui.add_space(2.0);
                }

                let choices: Vec<(String, String, String)> = {
                    let mut out = Vec::new();
                    if !matches!(
                        category.as_str(),
                        "faceshape" | "hair" | "upper_body" | "lower_body" | "skeleton"
                    ) {
                        out.push((String::new(), "None".into(), "default".into()));
                    }
                    let mut defs = catalog.components_in(&category);
                    defs.sort_by(|a, b| {
                        a.display_order
                            .cmp(&b.display_order)
                            .then(a.name.cmp(&b.name))
                    });
                    for def in defs {
                        let state = def
                            .states
                            .iter()
                            .find(|s| s.id == "default")
                            .or_else(|| def.states.first())
                            .map(|s| s.id.clone())
                            .unwrap_or_else(|| "default".into());
                        out.push((def.id.clone(), def.name.clone(), state));
                    }
                    out
                };

                egui::ScrollArea::vertical()
                    .id_salt("cc_choices")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut picked: Option<String> = None;
                        ui.horizontal_wrapped(|ui| {
                            for (id, name, state) in &choices {
                                let tex = if id.is_empty() {
                                    None
                                } else {
                                    self.creator_thumbnail(ctx, &category, id, state)
                                };
                                let selected = *id == current_part;
                                ui.allocate_ui(Vec2::new(94.0, 92.0), |ui| {
                                    ui.vertical(|ui| {
                                        let clicked = if let Some(tex) = &tex {
                                            ui.add(
                                                egui::ImageButton::new((
                                                    tex.id(),
                                                    Vec2::new(90.0, 59.0),
                                                ))
                                                .corner_radius(4)
                                                .selected(selected),
                                            )
                                            .clicked()
                                        } else {
                                            ui.add_sized(
                                                [90.0, 59.0],
                                                egui::Button::new(RichText::new("—").size(18.0))
                                                    .selected(selected),
                                            )
                                            .clicked()
                                        };
                                        let label = ui.add(
                                            egui::Label::new(
                                                RichText::new(truncate(&display_name(name, id), 14))
                                                    .size(11.0)
                                                    .color(if selected { ACCENT } else { TEXT }),
                                            )
                                            .sense(Sense::click()),
                                        );
                                        if clicked || label.clicked() {
                                            picked = Some(id.clone());
                                        }
                                    });
                                });
                            }
                        });
                        if let Some(id) = picked {
                            self.creator.set_part(catalog, &category, &id);
                        }
                        if choices.is_empty() {
                            theme::muted(ui, "No components in this category.");
                        }
                    });
            });
    }

    fn creator_right(&mut self, ctx: &egui::Context, catalog: &ThemeCatalog) {
        egui::SidePanel::right("creator_style")
            .resizable(true)
            .default_width(292.0)
            .width_range(250.0..=420.0)
            .frame(theme::panel_frame())
            .show(ctx, |ui| {
                ui.label(RichText::new("CHARACTER").size(12.0).color(MUTED).strong());
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.creator.character.name)
                            .desired_width(ui.available_width()),
                    );
                });

                if !catalog.bodyshapes.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label("Body");
                        let current = catalog
                            .bodyshape(&self.creator.character.bodyshape)
                            .map(|b| b.name.clone())
                            .unwrap_or_else(|| "—".into());
                        egui::ComboBox::from_id_salt("cc_bodyshape")
                            .selected_text(current)
                            .width(170.0)
                            .show_ui(ui, |ui| {
                                let shapes: Vec<(String, String, String)> = catalog
                                    .bodyshapes
                                    .iter()
                                    .map(|b| (b.id.clone(), b.name.clone(), b.tag.clone()))
                                    .collect();
                                for (id, name, tag) in shapes {
                                    let label = if tag.is_empty() {
                                        name
                                    } else {
                                        format!("{name} · {tag}")
                                    };
                                    if ui
                                        .selectable_label(
                                            self.creator.character.bodyshape == id,
                                            label,
                                        )
                                        .clicked()
                                    {
                                        self.creator.set_bodyshape(catalog, &id);
                                    }
                                }
                            });
                    });
                }

                ui.add_space(6.0);
                if ui
                    .add_sized(
                        [ui.available_width(), 32.0],
                        theme::accent_button("Add to Cast"),
                    )
                    .clicked()
                {
                    let mut ch = self.creator.character.clone();
                    ch.id = new_id("char");
                    if ch.name.trim().is_empty() {
                        ch.name = "New Character".into();
                    }
                    self.add_character(ch);
                    self.mode = Mode::Maker;
                    self.set_status(format!("{} joined the cast.", self.creator.character.name));
                }
                ui.horizontal(|ui| {
                    if ui.button("Randomize colors").clicked() {
                        self.creator.randomize_colors(catalog);
                    }
                    if ui.button("Reset").clicked() {
                        let name = self.creator.character.name.clone();
                        self.creator.reset(catalog);
                        self.creator.character.name = name;
                    }
                });

                ui.separator();
                theme::section(ui, "Pose & expression");
                ui.horizontal(|ui| {
                    let actions: Vec<(String, String)> = if self.creator.character.kind
                        == CharacterKind::Modular
                    {
                        catalog
                            .actions_for(Some(&self.creator.character.bodyshape))
                            .into_iter()
                            .map(|a| (a.id, a.name))
                            .collect()
                    } else {
                        self.creator
                            .character
                            .prebuilt_id
                            .as_deref()
                            .and_then(|id| catalog.prebuilt(id))
                            .map(|p| {
                                p.actions
                                    .iter()
                                    .map(|a| (a.id.clone(), a.name.clone()))
                                    .collect()
                            })
                            .unwrap_or_default()
                    };
                    let current = actions
                        .iter()
                        .find(|(id, _)| *id == self.creator.action)
                        .map(|(_, n)| n.clone())
                        .unwrap_or_else(|| self.creator.action.clone());
                    egui::ComboBox::from_id_salt("cc_action")
                        .selected_text(truncate(&current, 18))
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            for (id, name) in &actions {
                                if ui
                                    .selectable_label(self.creator.action == *id, name)
                                    .clicked()
                                {
                                    self.creator.action = id.clone();
                                    self.creator.time = 0.0;
                                    self.creator.touch();
                                }
                            }
                        });
                });
                if !catalog.facials.is_empty() {
                    ui.horizontal(|ui| {
                        let current = if self.creator.facial.is_empty() {
                            "Action default".to_string()
                        } else {
                            catalog
                                .facial(&self.creator.facial)
                                .map(|f| f.name.clone())
                                .unwrap_or_else(|| self.creator.facial.clone())
                        };
                        egui::ComboBox::from_id_salt("cc_facial")
                            .selected_text(truncate(&current, 18))
                            .width(180.0)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        self.creator.facial.is_empty(),
                                        "Action default",
                                    )
                                    .clicked()
                                {
                                    self.creator.facial.clear();
                                    self.creator.touch();
                                }
                                let facials: Vec<(String, String)> = catalog
                                    .facials
                                    .iter()
                                    .map(|f| (f.id.clone(), f.name.clone()))
                                    .collect();
                                for (id, name) in facials {
                                    if ui
                                        .selectable_label(self.creator.facial == id, name)
                                        .clicked()
                                    {
                                        self.creator.facial = id;
                                        self.creator.touch();
                                    }
                                }
                            });
                        ui.checkbox(&mut self.creator.animating, "Play");
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.creator.animating, "Play action");
                    });
                }

                ui.separator();
                theme::section(ui, "Colors");
                let roles: Vec<(String, String)> = primary_roles(&self.creator.character, catalog);
                egui::ScrollArea::vertical()
                    .id_salt("cc_colors")
                    .max_height(280.0)
                    .show(ui, |ui| {
                        for (role, label) in &roles {
                            let value = self
                                .creator
                                .character
                                .colors
                                .get(role)
                                .cloned()
                                .unwrap_or_else(|| "#808080".into());
                            ui.horizontal(|ui| {
                                let mut c = theme::color32(&value, Color32::GRAY);
                                if ui.color_edit_button_srgba(&mut c).changed() {
                                    self.creator
                                        .character
                                        .colors
                                        .insert(role.clone(), theme::hex(c));
                                    self.creator.touch();
                                }
                                ui.label(RichText::new(label).size(12.0));
                                if let Some(choice) = catalog.color(role) {
                                    for hex in choice.choices.iter().take(8) {
                                        let col = theme::color32(hex, Color32::GRAY);
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::splat(15.0),
                                            Sense::click(),
                                        );
                                        ui.painter().rect_filled(rect, 3.0, col);
                                        if resp.clicked() {
                                            self.creator
                                                .character
                                                .colors
                                                .insert(role.clone(), hex.clone());
                                            self.creator.touch();
                                        }
                                    }
                                }
                            });
                        }
                        if roles.is_empty() {
                            theme::muted(
                                ui,
                                "This character's colors come from its original artwork.",
                            );
                        }
                    });
            });
    }

    fn creator_stage(&mut self, ctx: &egui::Context, catalog: &ThemeCatalog) {
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(crate::theme::BG).inner_margin(egui::Margin::same(12)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("CHARACTER CREATOR")
                            .size(16.0)
                            .strong()
                            .color(ACCENT),
                    );
                    ui.separator();
                    theme::muted(
                        ui,
                        format!("{} · {} px stage · rendered by Zapper", catalog.name, "550×360"),
                    );
                });
                ui.add_space(4.0);
                let size = fit_preview(ui.available_size());
                let (outer, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
                let rect = Rect::from_center_size(outer.center(), size);
                ui.painter().rect_filled(
                    rect.expand(4.0),
                    8.0,
                    Color32::from_rgb(9, 11, 15),
                );
                ui.painter().rect_filled(rect, 4.0, Color32::WHITE);
                if let Some(tex) = self.creator.preview.clone() {
                    ui.painter().image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Building character…",
                        egui::FontId::proportional(15.0),
                        MUTED,
                    );
                }
                ui.painter().text(
                    rect.left_bottom() + egui::vec2(2.0, 18.0),
                    egui::Align2::LEFT_TOP,
                    format!(
                        "{} · {}{}",
                        self.creator.character.name,
                        category_label(&self.creator.action),
                        if self.creator.facial.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", self.creator.facial.replace('_', " "))
                        }
                    ),
                    egui::FontId::proportional(12.0),
                    MUTED,
                );
                ui.painter().text(
                    rect.right_bottom() + egui::vec2(-2.0, 18.0),
                    egui::Align2::RIGHT_TOP,
                    if self.creator.animating {
                        "LIVE PREVIEW"
                    } else {
                        "STILL"
                    },
                    egui::FontId::proportional(11.0),
                    if self.creator.animating { CYAN } else { MUTED },
                );
            });
    }
}

/// Roles worth exposing in the creator, in a sensible order.
fn primary_roles(character: &Character, catalog: &ThemeCatalog) -> Vec<(String, String)> {
    let order = [
        "ccSkinColor",
        "ccHairMajor",
        "ccHairMinor",
        "ccUpperMain",
        "ccUpperMinor",
        "ccLowerMain",
        "ccLowerMinor",
        "ccEyeIris",
        "ccEyebrow",
        "ccMouthLip",
        "ccHandMain",
        "ccBackMajor",
        "ccBackMinor",
        "ccDecMajor",
        "ccDecMinor",
        "ccMustache",
        "ccBeard",
        "ccGlassesFrame",
        "ccGlassesLens",
        "ccEarrings",
    ];
    let mut out = Vec::new();
    for role in order {
        if character.colors.contains_key(role) || catalog.color(role).is_some() {
            out.push((role.to_string(), role_label(role).to_string()));
        }
    }
    out
}

fn display_name(name: &str, id: &str) -> String {
    if name.trim().is_empty() {
        id.to_string()
    } else {
        name.to_string()
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn fit_preview(avail: Vec2) -> Vec2 {
    let aspect = 550.0 / 360.0;
    let width = avail.x.min(avail.y * aspect).max(160.0);
    Vec2::new(width, width / aspect)
}
