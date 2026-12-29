//! Settings of whatever is selected. Like in the classic editor they take the
//! place of the asset tray until they are closed.

use std::ops::RangeInclusive;

use eframe::egui::{self, Align, Color32, Layout, Rect, RichText, Sense, Vec2};
use zapper_core::{
    ActionCue, AssetEntry, AssetKind, CameraKey, Character, CharacterKind, Edge, MotionPoint, Scene,
    Transition, TransitionKind,
};

use crate::app::{bubble_kind_name, truncate, PanelTab, Selection, TrayTab, ZapperApp};
use crate::edit::{self, End, Side, FRAME, SHORTEST_SCENE};
use crate::icons::{self, Icon};
use crate::thumbs::Shot;
use crate::theme::{self, slider, DANGER, MUTED, NAVY, TEXT};
use crate::tray::{self, look, scroll, Grid, Pick, BUBBLES};

/// A number the user can type or drag. Values outside `range` are left alone
/// until they are edited.
fn number(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut f32,
    speed: f32,
    range: RangeInclusive<f32>,
    unit: &str,
) -> bool {
    ui.label(name);
    let field = egui::DragValue::new(value)
        .speed(speed)
        .range(range)
        .clamp_existing_to_range(false)
        .max_decimals(2)
        .suffix(unit);
    let changed = ui.add(field).changed();
    ui.end_row();
    changed
}

/// Something for a character's hand rather than the scene.
pub(crate) fn holdable(entry: &AssetEntry) -> bool {
    entry.tags.iter().any(|t| t == "holdable")
}

/// Something a character wears on the head: a hat, glasses, a mask.
pub(crate) fn wearable(entry: &AssetEntry) -> bool {
    entry.tags.iter().any(|t| t == "wearable")
}

/// Where a character can have a prop.
#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Hand,
    Head,
}

/// How fast an animation plays, in percent of how it was drawn.
fn speed_field(ui: &mut egui::Ui, speed: &mut f32) -> bool {
    let shown = zapper_core::playing_speed(*speed);
    let mut percent = shown * 100.0;
    let limits = *zapper_core::SPEEDS.start() * 100.0..=*zapper_core::SPEEDS.end() * 100.0;
    let field = egui::DragValue::new(&mut percent).speed(1.0).range(limits).max_decimals(0).suffix("%");
    let tip = "How fast the animation plays";
    let r = ui.add(field).on_hover_text(tip);
    if r.changed() {
        *speed = percent / 100.0;
    }
    let reset = (shown - 1.0).abs() > 0.005
        && ui.small_button("Normal").on_hover_text("Back to 100%").clicked();
    if reset {
        *speed = 1.0;
    }
    r.changed() || reset
}

fn fields(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .min_col_width(80.0)
        .show(ui, add);
}

const ANYWHERE: RangeInclusive<f32> = -5000.0..=5000.0;
const TIME: RangeInclusive<f32> = 0.0..=600.0;

/// When an object comes and goes. A length of zero lasts to the scene's end.
fn timing(ui: &mut egui::Ui, start: &mut f32, duration: &mut f32, scene_length: f32) -> bool {
    let mut changed = number(ui, "Appears at", start, 0.05, TIME, " s");
    ui.label("Stays");
    let mut whole = *duration <= 0.0;
    if ui.checkbox(&mut whole, "until the scene ends").changed() {
        *duration = if whole { 0.0 } else { (scene_length - *start).max(0.5) };
        changed = true;
    }
    ui.end_row();
    if *duration > 0.0 {
        changed |= number(ui, "Length", duration, 0.05, FRAME..=600.0, " s");
    }
    changed
}

impl ZapperApp {
    pub(crate) fn settings_ui(&mut self, ui: &mut egui::Ui) {
        // Undo, for example, can take the selected object away.
        if !self.selection_exists() {
            self.selected = Selection::None;
            return;
        }
        let what = self.selected.clone();
        let (title, name) = self.settings_title(&what);
        let mut close = false;
        egui::Frame::default()
            .fill(NAVY)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).size(14.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = icons::sized_button(ui, Icon::Close, true, "Back to the tray (Esc)", 24.0)
                            .clicked();
                    });
                });
                ui.horizontal(|ui| {
                    self.avatar(ui, &what);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(truncate(&name, 34)).size(13.0).color(MUTED));
                        self.object_buttons(ui, 30.0);
                    });
                });
            });
        if close {
            self.selected = Selection::None;
            return;
        }
        ui.spacing_mut().item_spacing.y = 7.0;
        let tabs: &[(PanelTab, &str)] = match what {
            Selection::Actor(_) => &[
                (PanelTab::Actions, "ACTIONS"),
                (PanelTab::Voice, "DIALOG"),
                (PanelTab::Moves, "ENTER/EXIT"),
                (PanelTab::More, "MORE"),
            ],
            Selection::Prop(_) => &[(PanelTab::Moves, "ENTER/EXIT"), (PanelTab::More, "MORE")],
            _ => &[],
        };
        let mut open = self.panel_tab;
        if !tabs.is_empty() {
            let current = tabs.iter().position(|(t, _)| *t == open).unwrap_or(0);
            open = tabs[current].0;
            let names: Vec<&str> = tabs.iter().map(|(_, n)| *n).collect();
            if let Some(i) = tray::tabs(ui, &names, current) {
                open = tabs[i].0;
                self.panel_tab = open;
            }
        }
        if let (Selection::Actor(id), PanelTab::Actions) = (&what, open) {
            self.actions_tab(ui, id);
            return;
        }
        egui::Frame::default().inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            match (&what, open) {
                (Selection::Actor(id), PanelTab::Voice) => self.voice_tab(ui, id),
                (Selection::Actor(_) | Selection::Prop(_), PanelTab::Moves) => {
                    scroll(ui, "moves", |ui| self.moves_tab(ui, &what));
                }
                _ => scroll(ui, "more", |ui| match &what {
                    Selection::Actor(id) => self.actor_fields(ui, id),
                    Selection::Prop(id) => self.prop_fields(ui, id),
                    Selection::Bubble(id) => self.bubble_fields(ui, id),
                    Selection::Effect(id) => self.effect_fields(ui, id),
                    Selection::Sound(id) => self.sound_fields(ui, id),
                    Selection::Scene => self.scene_fields(ui),
                    Selection::Backdrop | Selection::BackdropPart(_) => self.backdrop_fields(ui, &what),
                    Selection::Camera(i) => self.camera_fields(ui, *i),
                    Selection::None => {}
                }),
            }
        });
    }

    fn settings_title(&self, what: &Selection) -> (&'static str, String) {
        let scene = self.scene();
        match what {
            Selection::Actor(id) => {
                let name = scene.actor(id).map(|a| a.name.clone());
                ("Character Settings", name.unwrap_or_default())
            }
            Selection::Prop(id) => {
                let found = scene.props.iter().find(|p| p.id == *id);
                ("Prop Settings", found.map(|p| p.name.clone()).unwrap_or_default())
            }
            Selection::Bubble(id) => {
                let found = scene.bubbles.iter().find(|b| b.id == *id);
                let name = found.map(|b| bubble_kind_name(b.kind).to_string());
                ("Text Settings", name.unwrap_or_default())
            }
            Selection::Effect(id) => {
                let found = scene.effects.iter().find(|e| e.id == *id);
                let name = found.map(|e| match e.scripted() {
                    Some(s) => s.name().to_string(),
                    None => e.name.clone(),
                });
                ("Effect Settings", name.unwrap_or_default())
            }
            Selection::Sound(id) => {
                let found = edit::find_sound(&self.project, id);
                let name = found.map(|(s, n)| self.project.scenes[s].sounds[n].name.clone());
                ("Sound Settings", name.unwrap_or_default())
            }
            Selection::Backdrop | Selection::BackdropPart(_) => {
                let name = scene.background.as_ref().map(|b| b.name.clone()).unwrap_or_default();
                match what {
                    Selection::Backdrop => ("Background Settings", name),
                    _ => ("Part of the Background", name),
                }
            }
            Selection::Camera(_) => ("Camera Settings", format!("Scene {}", self.scene_index + 1)),
            Selection::Scene | Selection::None => {
                ("Scene Settings", format!("Scene {}", self.scene_index + 1))
            }
        }
    }

    /// The picture at the top of the settings.
    fn avatar(&mut self, ui: &mut egui::Ui, what: &Selection) {
        let texture = match what {
            Selection::Actor(id) => self.character_of(id).and_then(|c| {
                self.pose_thumb(&look(&c), "", "", Shot::Face, || c.clone())
            }),
            Selection::Prop(id) => {
                let asset = self.scene().props.iter().find(|p| p.id == *id);
                let asset = asset.map(|p| p.asset_id.clone()).unwrap_or_default();
                let entry = self.find_entry(AssetKind::Prop, &asset);
                entry.and_then(|e| self.clip_thumb(&e, AssetKind::Prop))
            }
            _ => None,
        };
        let Some(texture) = texture else { return };
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(54.0), Sense::hover());
        ui.painter().rect_filled(rect, 5.0, theme::BACKDROP);
        let size = texture.size_vec2();
        let shown = Rect::from_center_size(rect.center(), size * (50.0 / size.max_elem()));
        let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter().image(texture.id(), shown, uv, Color32::WHITE);
    }

    /// Movement, flip, layers and delete. Also the bar floating over the stage.
    pub(crate) fn object_buttons(&mut self, ui: &mut egui::Ui, side: f32) {
        let what = self.selected.clone();
        let button = |ui: &mut egui::Ui, icon, tip| icons::sized_button(ui, icon, true, tip, side).clicked();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let moves = matches!(what, Selection::Actor(_) | Selection::Prop(_));
            let backdrop = matches!(what, Selection::Backdrop | Selection::BackdropPart(_));
            if backdrop {
                if button(ui, Icon::Flip, "Flip") {
                    edit::place(self.scene_mut(), &what, End::Both, |p| p.flip = !p.flip);
                    self.mark_dirty();
                }
                if button(ui, Icon::Undo, "Put back") {
                    edit::put_back(self.scene_mut(), &what);
                    self.mark_dirty();
                }
            }
            let layered = moves || matches!(what, Selection::Bubble(_) | Selection::Effect(_));
            if let Selection::Actor(id) = &what {
                self.swap_menu(ui, id, side);
            }
            if moves {
                let has = edit::motion(self.scene(), &what).is_some();
                let tip = if has { "Remove the movement" } else { "Add a movement" };
                if button(ui, Icon::Movement, tip) {
                    let stage = self.stage_size();
                    if has {
                        edit::remove_movement(self.scene_mut(), &what, stage);
                    } else {
                        edit::add_movement(self.scene_mut(), &what, stage.0);
                        self.seek(self.project.scene_start(self.scene_index));
                    }
                    self.mark_dirty();
                }
                if button(ui, Icon::Flip, "Flip") {
                    let end = self.active_end();
                    edit::place(self.scene_mut(), &what, end, |p| p.flip = !p.flip);
                    self.mark_dirty();
                }
            }
            if layered {
                if button(ui, Icon::Forward, "Bring forward") {
                    edit::change_layer(self.scene_mut(), &what, true);
                    self.mark_dirty();
                }
                if button(ui, Icon::Backward, "Send backward") {
                    edit::change_layer(self.scene_mut(), &what, false);
                    self.mark_dirty();
                }
            }
            if layered || backdrop || matches!(what, Selection::Sound(_) | Selection::Camera(_)) {
                if button(ui, Icon::Trash, "Delete") {
                    self.delete_selected();
                }
            }
        });
    }

    /// Choose somebody else to play this part.
    fn swap_menu(&mut self, ui: &mut egui::Ui, id: &str, side: f32) {
        ui.scope(|ui| {
            ui.spacing_mut().button_padding = Vec2::ZERO;
            ui.spacing_mut().interact_size.y = side;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
            let gap = " ".repeat((side / 4.0) as usize);
            let menu = ui.menu_button(gap, |ui| {
                ui.set_min_width(170.0);
                let theme = self.shelf.id.clone();
                let mine: Vec<Character> = self.library.of_theme(&theme).cloned().collect();
                let kept = |c: &&Character| !mine.iter().any(|m| m.id == c.id);
                let cast: Vec<Character> = self.project.cast.iter().filter(kept).cloned().collect();
                let mut pick = None;
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (title, list) in [("In this video", cast), ("My characters", mine)] {
                        if list.is_empty() {
                            continue;
                        }
                        ui.label(RichText::new(title).color(MUTED));
                        for c in list {
                            if ui.button(truncate(&c.name, 28)).clicked() {
                                pick = Some(c);
                                ui.close_menu();
                            }
                        }
                    }
                });
                if let Some(c) = pick {
                    self.swap_character(id, c);
                }
            });
            let spot = Rect::from_center_size(menu.response.rect.center(), Vec2::splat(side * 0.66));
            let color = if menu.response.hovered() { Color32::WHITE } else { Color32::from_rgb(190, 203, 232) };
            icons::paint(ui.painter(), Icon::Swap, spot, color);
            menu.response.on_hover_text("Swap with another character");
        });
    }

    /// Somebody else takes over a part: the same place, movement and lines.
    /// Actions they do not know become standing.
    pub(crate) fn swap_character(&mut self, id: &str, character: Character) {
        let known: Vec<String> = self.actions_of(&character).into_iter().map(|a| a.0).collect();
        let rest = match character.kind {
            CharacterKind::Prebuilt => {
                let id = character.prebuilt_id.as_deref().unwrap_or_default();
                self.catalog_of(&character).prebuilt(id).map(|p| p.default_action.clone())
            }
            _ => self.catalog_of(&character).bodyshape(&character.bodyshape).map(|b| b.default_action.clone()),
        };
        let rest = rest.filter(|r| !r.is_empty()).unwrap_or_else(|| "stand".into());
        self.project.ensure_cast(character.clone());
        if let Some(a) = self.scene_mut().actor_mut(id) {
            a.character_id = character.id;
            a.name = character.name;
            for cue in a.cues.iter_mut().filter(|c| !known.contains(&c.action_id)) {
                cue.action_id = rest.clone();
                cue.facial_id = None;
            }
        }
        self.mark_dirty();
    }

    pub(crate) fn character_of(&self, actor_id: &str) -> Option<Character> {
        let actor = self.scene().actor(actor_id)?;
        self.project.character(&actor.character_id).cloned()
    }

    // -- Characters --------------------------------------------------------

    /// Id, name and group of everything a character can do.
    pub(crate) fn actions_of(&self, character: &Character) -> Vec<(String, String, String)> {
        let catalog = &self.catalog_of(character);
        if character.kind == CharacterKind::Prebuilt {
            let id = character.prebuilt_id.as_deref().unwrap_or_default();
            let found = catalog.prebuilt(id);
            return found.map_or_else(Vec::new, |p| {
                p.actions
                    .iter()
                    .map(|a| (a.id.clone(), a.name.clone(), a.category.clone()))
                    .collect()
            });
        }
        let all = catalog.actions_for(Some(&character.bodyshape));
        let mut all: Vec<_> = all.into_iter().map(|a| (a.id, a.name, a.category)).collect();
        // Plain standing is what people come back to most.
        all.sort_by_key(|a| a.0 != "stand");
        all
    }

    pub(crate) fn facials_of(&self, character: &Character) -> Vec<(String, String)> {
        let catalog = &self.catalog_of(character);
        if character.kind == CharacterKind::Prebuilt {
            let id = character.prebuilt_id.as_deref().unwrap_or_default();
            return catalog.prebuilt(id).map_or_else(Vec::new, |p| {
                p.facials.iter().map(|f| (f.id.clone(), f.name.clone())).collect()
            });
        }
        catalog.facials.iter().map(|f| (f.id.clone(), f.name.clone())).collect()
    }

    /// The action that counts at the playhead.
    fn cue_index(&self, actor_id: &str) -> Option<usize> {
        let actor = self.scene().actor(actor_id)?;
        let t = (self.local_time() - actor.start).max(0.0);
        let cue = actor.cue_at(t)?;
        actor.cues.iter().position(|c| std::ptr::eq(c, cue))
    }

    /// Change what a character does or how it looks from the playhead's cue on.
    fn change_cue(&mut self, actor_id: &str, change: impl FnOnce(&mut ActionCue)) {
        let index = self.cue_index(actor_id);
        let Some(actor) = self.scene_mut().actor_mut(actor_id) else {
            return;
        };
        match index {
            Some(i) => change(&mut actor.cues[i]),
            None => {
                let mut cue = standing(0.0);
                change(&mut cue);
                actor.cues.push(cue);
            }
        }
        self.mark_dirty();
    }

    fn actions_tab(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(character) = self.character_of(id) else {
            theme::muted(ui, "This character has no look of its own. It only speaks.");
            return;
        };
        let actions = self.actions_of(&character);
        let mut names: Vec<String> = Vec::new();
        for (_, _, group) in &actions {
            let title = group_title(group);
            if !names.contains(&title) {
                names.push(title);
            }
        }
        let cue = self
            .cue_index(id)
            .map(|i| self.scene().actor(id).expect("selected").cues[i].clone())
            .unwrap_or_else(|| standing(0.0));
        let look = look(&character);
        let flip = self.scene().actor(id).is_some_and(|a| a.flip);
        let full = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(full);
        let side = 104.0;
        let (body, foot) = full.split_top_bottom_at_y(full.bottom() - 188.0);

        // Groups on the left.
        let list = body.with_max_x(body.left() + side);
        ui.painter().rect_filled(full.with_max_x(full.left() + side), 0.0, theme::TRAY);
        let current = self.action_group.min(names.len().saturating_sub(1));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            ui.set_clip_rect(list.intersect(ui.clip_rect()));
            let picked = tray::groups(ui, "actions", &mut self.action_search, &names, current);
            if let Some(i) = picked {
                self.action_group = i;
            }
        });

        // Pictures of the character doing each action.
        let query = self.action_search.to_lowercase();
        let shown: Vec<&(String, String, String)> = actions
            .iter()
            .filter(|(_, name, group)| {
                if query.is_empty() {
                    names.get(current).is_some_and(|n| *n == group_title(group))
                } else {
                    name.to_lowercase().contains(&query)
                }
            })
            .collect();
        let labels: Vec<String> = shown.iter().map(|a| a.1.clone()).collect();
        let grid_rect = body.with_min_x(body.left() + side).shrink(6.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(grid_rect), |ui| {
            ui.set_clip_rect(grid_rect.expand(6.0).intersect(ui.clip_rect()));
            scroll(ui, "action_grid", |ui| {
                let grid = Grid {
                    id: "action",
                    columns: 3,
                    shape: 1.28,
                    labels: true,
                    current: shown.iter().position(|a| a.0 == cue.action_id),
                    plus: None,
                };
                let pick = self.picture_grid(ui, grid, &labels, None, |app, i| {
                    app.pose_thumb(&look, &shown[i].0, "", Shot::Action { flip }, || character.clone())
                });
                if let Some(Pick::Hover(i)) = pick {
                    self.tryout_next = Some((id.to_string(), shown[i].0.clone()));
                }
                if let Some(Pick::Click(i)) = pick {
                    let action = shown[i].0.clone();
                    self.change_cue(id, |c| {
                        c.action_id = action;
                        // A newly chosen action starts from its beginning.
                        c.phase = 0.0;
                        c.speed = 1.0;
                    });
                }
            });
        });

        // Expression and the list of changes during the scene.
        let left = foot.with_max_x(foot.left() + side);
        for (i, text) in ["Expression", "Handheld", "Headgear", "Speed", "In this scene"].iter().enumerate() {
            ui.painter().text(
                left.left_top() + Vec2::new(8.0, 21.0 + 35.0 * i as f32),
                egui::Align2::LEFT_CENTER,
                *text,
                egui::FontId::proportional(12.5),
                Color32::from_rgb(205, 217, 243),
            );
        }
        let right = foot.with_min_x(foot.left() + side).shrink2(Vec2::new(8.0, 6.0));
        ui.painter().rect_filled(foot.with_min_x(left.right()), 0.0, theme::PANEL_ALT);
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            ui.horizontal(|ui| self.expression_menu(ui, id, &character, &look, &cue));
            ui.add_space(2.0);
            ui.horizontal(|ui| self.prop_menu(ui, id, &character, Spot::Hand));
            ui.add_space(2.0);
            ui.horizontal(|ui| self.prop_menu(ui, id, &character, Spot::Head));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let mut speed = cue.speed;
                if speed_field(ui, &mut speed) {
                    self.change_cue(id, |c| c.speed = speed);
                }
            });
            ui.add_space(2.0);
            egui::ScrollArea::horizontal().id_salt("cues").show(ui, |ui| {
                ui.horizontal(|ui| self.cue_chips(ui, id, &actions));
            });
        });
    }

    fn expression_menu(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        character: &Character,
        look: &str,
        cue: &ActionCue,
    ) {
        let faces = self.facials_of(character);
        let face = cue.facial_id.clone().unwrap_or_default();
        let picture = self.pose_thumb(look, &cue.action_id, &face, Shot::Face, || character.clone());
        if let Some(texture) = picture {
            ui.add(egui::Image::new((texture.id(), Vec2::splat(30.0))));
        }
        let current = match &cue.facial_id {
            None => "Auto".to_string(),
            Some(f) => faces
                .iter()
                .find(|(i, _)| i == f)
                .map_or_else(|| f.clone(), |(_, n)| n.clone()),
        };
        let mut pick: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("expression")
            .selected_text(truncate(&current, 20))
            .width(ui.available_width() - 42.0)
            .height(320.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(cue.facial_id.is_none(), "Auto").clicked() {
                    pick = Some(None);
                }
                for (f, name) in &faces {
                    let on = cue.facial_id.as_ref() == Some(f);
                    if ui.selectable_label(on, name).clicked() {
                        pick = Some(Some(f.clone()));
                    }
                }
            });
        if let Some(face) = pick {
            self.change_cue(id, |c| c.facial_id = face);
        }
        let on = self.scene().actor(id).is_some_and(|a| a.look_at_camera);
        // Ready-made characters have their eyes painted on.
        let can = character.kind == CharacterKind::Modular;
        let tip = match (can, on) {
            (false, _) => "This character's eyes cannot be turned",
            (_, true) => "Looking at the camera. Click to look away again",
            _ => "Look at the camera",
        };
        if icons::toggle(ui, Icon::Eye, can, on, tip).clicked() {
            if let Some(a) = self.scene_mut().actor_mut(id) {
                a.look_at_camera = !on;
            }
            self.mark_dirty();
        }
    }

    /// What the character has in their hand, or wears on the head.
    fn prop_menu(&mut self, ui: &mut egui::Ui, id: &str, character: &Character, spot: Spot) {
        // The character's own theme offers its things. Their names here are
        // the video's; the character keeps them the way its theme names them.
        let own = self.catalog_of(character);
        let catalog = self.view_of(&own);
        let actor = self.scene().actor(id);
        let now = actor.and_then(|a| if spot == Spot::Hand { a.held.clone() } else { a.worn.clone() });
        let named = |app: &Self, p: &AssetEntry| app.rebase(&p.id, &own.id);
        let same = |app: &Self, p: &AssetEntry| now.as_ref().is_some_and(|h| *h == named(app, p));
        let entry = catalog.props.iter().find(|p| same(self, p)).cloned();
        // Something from yet another theme, put on from the tray.
        let entry = entry.or_else(|| now.as_deref().and_then(|n| self.find_entry(AssetKind::Prop, n)));
        if let Some(texture) = entry.as_ref().and_then(|p| self.clip_thumb(p, AssetKind::Prop)) {
            ui.add(egui::Image::new((texture.id(), Vec2::splat(30.0))));
        }
        let name = match (entry, &now) {
            (Some(p), _) => p.name.clone(),
            (None, Some(_)) => "From the movie".into(),
            _ => "Nothing".into(),
        };
        // Hands are found in the drawings of the creator's characters only;
        // every character has a head.
        let can = match spot {
            Spot::Hand => character.kind == CharacterKind::Modular,
            Spot::Head => character.kind != CharacterKind::Imported,
        };
        let fits = |p: &&AssetEntry| if spot == Spot::Hand { holdable(p) } else { wearable(p) };
        let offers: Vec<(String, String)> =
            catalog.props.iter().filter(fits).map(|p| (p.name.clone(), named(self, p))).collect();
        let mut pick = None;
        ui.add_enabled_ui(can, |ui| {
            let salt = if spot == Spot::Hand { "held" } else { "worn" };
            let menu = egui::ComboBox::from_id_salt(salt).selected_text(truncate(&name, 20)).width(150.0);
            menu.height(360.0).show_ui(ui, |ui| {
                if ui.selectable_label(now.is_none(), "Nothing").clicked() {
                    pick = Some(None);
                }
                for (name, prop) in &offers {
                    if ui.selectable_label(now.as_ref() == Some(prop), name).clicked() {
                        pick = Some(Some(prop.clone()));
                    }
                }
            });
        });
        let tip = if spot == Spot::Hand { "Put it away" } else { "Take it off" };
        if now.is_some() && icons::button(ui, Icon::Close, true, tip).clicked() {
            pick = Some(None);
        }
        if spot == Spot::Hand && now.is_some() && can && !self.holding(id) {
            let text = RichText::new("Hidden").size(11.0).color(MUTED);
            let tip = "The artwork of this action has no place for something in the hand. It shows in other actions.";
            ui.add(egui::Label::new(text).truncate()).on_hover_text(tip);
        }
        match (pick, spot) {
            (Some(prop), Spot::Hand) => self.hold(id, prop.as_deref()),
            (Some(prop), Spot::Head) => self.wear(id, prop.as_deref()),
            (None, _) => {}
        }
    }

    /// Whether the prop is seen right now.
    fn holding(&mut self, id: &str) -> bool {
        let t = self.local_time();
        let scene = &self.project.scenes[self.scene_index];
        let drawn = scene.actor(id).and_then(|a| self.renderer.anatomy(&self.project, a, t));
        drawn.is_some_and(|a| a.parts.iter().any(|(k, _)| k == "GoProp"))
    }

    /// Put a prop on a character's head, or take it off.
    pub(crate) fn wear(&mut self, id: &str, prop: Option<&str>) {
        if let Some(a) = self.scene_mut().actor_mut(id) {
            a.worn = prop.map(str::to_string);
        }
        self.mark_dirty();
    }

    /// Put a prop into a character's hand, or take it away.
    pub(crate) fn hold(&mut self, id: &str, prop: Option<&str>) {
        if let Some(a) = self.scene_mut().actor_mut(id) {
            a.held = prop.map(str::to_string);
        }
        self.mark_dirty();
    }

    /// One button for each change of action, and one to add a change.
    fn cue_chips(&mut self, ui: &mut egui::Ui, id: &str, actions: &[(String, String, String)]) {
        let Some(actor) = self.scene().actor(id) else {
            return;
        };
        let (cues, start) = (actor.cues.clone(), actor.start);
        let current = self.cue_index(id);
        let mut order: Vec<usize> = (0..cues.len()).collect();
        order.sort_by(|a, b| cues[*a].time.total_cmp(&cues[*b].time));
        let mut remove = None;
        for i in order {
            let cue = &cues[i];
            let name = actions
                .iter()
                .find(|a| a.0 == cue.action_id)
                .map_or(cue.action_id.as_str(), |a| a.1.as_str());
            let text = RichText::new(format!("{:.1}s {}", cue.time, truncate(name, 14))).size(11.0);
            let chip = ui
                .selectable_label(current == Some(i), text)
                .on_hover_text("Click to go there. Right-click to change the time or remove it.");
            if chip.clicked() {
                self.seek(self.project.scene_start(self.scene_index) + start + cue.time);
            }
            chip.context_menu(|ui| {
                let mut time = cue.time;
                fields(ui, "cue_time", |ui| {
                    if number(ui, "Starts at", &mut time, 0.05, TIME, " s") {
                        if let Some(a) = self.scene_mut().actor_mut(id) {
                            a.cues[i].time = time;
                        }
                        self.mark_dirty();
                    }
                });
                if cues.len() > 1 && ui.button("Remove").clicked() {
                    remove = Some(i);
                    ui.close_menu();
                }
            });
        }
        if let Some(i) = remove {
            if let Some(a) = self.scene_mut().actor_mut(id) {
                a.cues.remove(i);
            }
            self.mark_dirty();
            return;
        }
        let now = (self.local_time() - start).max(0.0);
        let taken = cues.iter().any(|c| (c.time - now).abs() < FRAME);
        let tip = if taken {
            "Move the playhead to where the character should do something else"
        } else {
            "Do something else from the playhead on"
        };
        if icons::sized_button(ui, Icon::Plus, !taken, tip, 22.0).clicked() {
            let like = current.map_or_else(|| standing(now), |i| cues[i].clone());
            let phase = like.played(now);
            if let Some(a) = self.scene_mut().actor_mut(id) {
                a.cues.push(ActionCue { time: now, phase, ..like });
            }
            self.mark_dirty();
        }
    }

    fn actor_fields(&mut self, ui: &mut egui::Ui, id: &str) {
        let length = self.scene().duration;
        let Some(a) = self.scene_mut().actor_mut(id) else {
            return;
        };
        let before = a.clone();
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut a.name).desired_width(f32::INFINITY));
        });
        fields(ui, "actor", |ui| {
            changed |= number(ui, "X", &mut a.x, 1.0, ANYWHERE, "");
            changed |= number(ui, "Y", &mut a.y, 1.0, ANYWHERE, "");
            ui.label("Size");
            changed |= ui.add(slider(&mut a.scale, 0.1..=4.0)).changed();
            ui.end_row();
            ui.label("Height");
            changed |= ui.add(slider(&mut a.stretch, 0.3..=3.0)).changed();
            ui.end_row();
            ui.label("Rotation");
            changed |= ui.add(slider(&mut a.rotation, -180.0..=180.0).suffix("°")).changed();
            ui.end_row();
            ui.label("Opacity");
            changed |= ui.add(slider(&mut a.opacity, 0.0..=1.0)).changed();
            ui.end_row();
            ui.label("Layer");
            changed |= ui.add(egui::DragValue::new(&mut a.layer)).changed();
            ui.end_row();
            changed |= timing(ui, &mut a.start, &mut a.duration, length);
        });
        changed |= ui.checkbox(&mut a.hidden, "Hidden").changed();
        if changed {
            let moved = (a.x, a.y, a.scale, a.stretch, a.rotation)
                != (before.x, before.y, before.scale, before.stretch, before.rotation);
            if moved && a.motion.is_some() {
                let after = std::mem::replace(a, before.clone());
                a.layer = after.layer;
                (a.opacity, a.start, a.duration, a.hidden) =
                    (after.opacity, after.start, after.duration, after.hidden);
                let what = Selection::Actor(id.to_string());
                let grow = after.scale / before.scale.max(0.001);
                let taller = grow * after.stretch / before.stretch.max(0.001);
                edit::place(self.scene_mut(), &what, End::Both, |p| {
                    p.x += after.x - before.x;
                    p.y += after.y - before.y;
                    p.scale_x *= grow;
                    p.scale_y *= taller;
                    p.rotation += after.rotation - before.rotation;
                });
            }
            self.mark_dirty();
        }
        ui.add_space(10.0);
        if let Some(character) = self.character_of(id) {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Edit in Character Creator").clicked() {
                    self.edit_character(character.clone());
                }
                if self.library.get(&character.id).is_none()
                    && ui.button("Keep in My characters").clicked()
                {
                    self.keep_character(&character);
                }
            });
        }
    }

    // -- Movement ----------------------------------------------------------

    /// Store the selected character or prop as it is now in a keyframe.
    pub(crate) fn add_key_here(&mut self) {
        let what = self.selected.clone();
        if !matches!(what, Selection::Actor(_) | Selection::Prop(_)) {
            return;
        }
        let t = edit::frame_of(self.local_time() - self.clock_start(&what));
        if edit::add_key(self.scene_mut(), &what, t).is_some() {
            self.mark_dirty();
        }
    }

    /// One line per keyframe: when, how it moves on, how see-through it is.
    fn keyframes_section(&mut self, ui: &mut egui::Ui, what: &Selection) {
        theme::section(ui, "Keyframes");
        if ui
            .button("Add keyframe (K)")
            .on_hover_text("Keep how it looks now, at the playhead")
            .clicked()
        {
            self.add_key_here();
        }
        let Some(path) = edit::motion(self.scene(), what).cloned() else {
            theme::muted(ui, "Add keyframes to move, grow, turn or fade at chosen moments.");
            return;
        };
        let start = self.clock_start(what);
        let movie = self.project.scene_start(self.scene_index) + start;
        let now = self.local_time() - start;
        let mut changed = false;
        for (i, key) in path.keys.iter().enumerate() {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let here = (key.t - now).abs() <= FRAME * 0.5;
                let time = RichText::new(zapper_core::format_time(start + key.t));
                let time = if here { time.color(theme::ACCENT).strong() } else { time };
                if ui.button(time).on_hover_text("Go to this keyframe").clicked() {
                    self.seek(movie + key.t);
                }
                egui::ComboBox::from_id_salt(("key_ease", i))
                    .selected_text(key.ease.name())
                    .width(84.0)
                    .show_ui(ui, |ui| {
                        for ease in zapper_core::Ease::ALL {
                            if ui.selectable_label(key.ease == ease, ease.name()).clicked() {
                                edit::set_ease(self.scene_mut(), what, i, ease);
                                changed = true;
                            }
                        }
                    })
                    .response
                    .on_hover_text("How it moves on to the next keyframe");
                if icons::sized_button(ui, Icon::Trash, true, "Delete keyframe", 22.0).clicked() {
                    edit::delete_key(self.scene_mut(), what, i);
                    changed = true;
                }
            });
            if changed {
                // The keys changed under us; draw them again next time.
                break;
            }
            ui.horizontal(|ui| {
                let mut see = ((1.0 - key.opacity) * 100.0).round();
                ui.label("See-through");
                if ui.add(theme::slider(&mut see, 0.0..=100.0).suffix(" %").fixed_decimals(0)).changed() {
                    edit::set_key_opacity(self.scene_mut(), what, i, 1.0 - see / 100.0);
                    changed = true;
                }
            });
        }
        if changed {
            self.mark_dirty();
        }
    }

    fn moves_tab(&mut self, ui: &mut egui::Ui, what: &Selection) {
        let stage = self.stage_size();
        let length = self.scene().duration;
        self.keyframes_section(ui, what);
        theme::section(ui, "Add a motion");
        let mut done = false;
        ui.horizontal(|ui| {
            for (name, enter) in [("Enter from", true), ("Exit to", false)] {
                ui.menu_button(format!("{name} ⏷"), |ui| {
                    for side in Side::ALL {
                        if ui.button(side.name()).clicked() {
                            let scene = self.scene_mut();
                            if enter {
                                edit::slide_in(scene, what, side, stage);
                            } else {
                                edit::slide_out(scene, what, side, stage);
                            }
                            done = true;
                            ui.close_menu();
                        }
                    }
                });
            }
            let has = edit::motion(self.scene(), what).is_some();
            if ui.add_enabled(!has, egui::Button::new("Move")).clicked() {
                edit::add_movement(self.scene_mut(), what, stage.0);
                done = true;
            }
        });
        if done {
            self.seek(self.project.scene_start(self.scene_index));
        }
        self.effects_section(ui, what);
        theme::section(ui, "Your enter / exit motions");
        let Some(Some(path)) = edit::motion_mut(self.scene_mut(), what) else {
            theme::muted(ui, "None yet. A motion can also start with the arrow button above.");
            self.timing_fields(ui, what, length);
            return;
        };
        let mut changed = false;
        let count = path.keys.len();
        if count > 5 {
            // A drawn curve: its timing can change, its shape is edited on stage.
            let (from, to) = (path.keys[0].t, path.keys[count - 1].t);
            let (mut delay, mut duration) = (from, to - from);
            motion_card(ui, "Motion path", 0, |ui| {
                changed |= number(ui, "Delay", &mut delay, 0.05, TIME, " s");
                changed |= number(ui, "Duration", &mut duration, 0.05, FRAME..=600.0, " s");
            });
            if changed {
                let stretch = duration / (to - from).max(0.0001);
                for k in &mut path.keys {
                    k.t = delay + (k.t - from) * stretch;
                }
            }
        } else {
            let outside = |k: &MotionPoint| k.x < -20.0 || k.x > stage.0 + 20.0 || k.y < 0.0 || k.y > stage.1 + 80.0;
            for i in 1..count {
                let (a, b) = (path.keys[i - 1], path.keys[i]);
                if same_place(&a, &b) {
                    continue;
                }
                let name = match (outside(&a), outside(&b)) {
                    (true, false) => "Enter",
                    (false, true) => "Exit",
                    _ => "Move",
                };
                let (mut delay, mut duration) = (a.t, b.t - a.t);
                let mut edited = false;
                motion_card(ui, name, i, |ui| {
                    edited |= number(ui, "Delay", &mut delay, 0.05, TIME, " s");
                    edited |= number(ui, "Duration", &mut duration, 0.05, FRAME..=600.0, " s");
                });
                if edited {
                    // Stay between the motions before and after this one.
                    let least = if i > 1 { path.keys[i - 2].t } else { 0.0 };
                    let most = path.keys.get(i + 1).map_or(600.0, |k| k.t);
                    let from = delay.clamp(least, (most - FRAME).max(least));
                    path.keys[i - 1].t = from;
                    path.keys[i].t = (from + duration).clamp(from + FRAME, most.max(from + FRAME));
                    changed = true;
                }
            }
        }
        if changed {
            self.mark_dirty();
        }
        if ui.button(RichText::new("Remove all motions").color(DANGER)).clicked() {
            edit::remove_movement(self.scene_mut(), what, stage);
            self.mark_dirty();
        }
        theme::muted(ui, "Drag the faded copy on the stage to choose where a motion ends.");
        self.timing_fields(ui, what, length);
    }

    /// Enter and exit effects, as in the original's ENTER/EXIT panel.
    fn effects_section(&mut self, ui: &mut egui::Ui, what: &Selection) {
        theme::section(ui, "Enter / exit effects");
        let Some((enter, exit)) = edit::transitions_mut(self.scene_mut(), what) else { return };
        let mut changed = false;
        fields(ui, "transitions", |ui| {
            for (name, end) in [("Enter effect", enter), ("Exit effect", exit)] {
                ui.label(name);
                let shown = end.map_or("None", |t| t.kind.name());
                egui::ComboBox::from_id_salt(name).selected_text(shown).width(130.0).show_ui(ui, |ui| {
                    if ui.selectable_label(end.is_none(), "None").clicked() {
                        changed |= end.take().is_some();
                    }
                    for kind in TransitionKind::ALL {
                        let on = end.is_some_and(|t| t.kind == kind);
                        if ui.selectable_label(on, kind.name()).clicked() && !on {
                            // Keep the length and side already chosen.
                            let kept = end.map_or(Transition::new(kind), |t| Transition { kind, ..t });
                            *end = Some(kept);
                            changed = true;
                        }
                    }
                });
                ui.end_row();
                let Some(t) = end.as_mut() else { continue };
                changed |= number(ui, "    Length", &mut t.duration, 0.05, FRAME..=10.0, " s");
                if t.kind == TransitionKind::Wipe {
                    ui.label("    Side");
                    egui::ComboBox::from_id_salt((name, "side")).selected_text(t.from.name()).show_ui(ui, |ui| {
                        for edge in Edge::ALL {
                            changed |= ui.selectable_value(&mut t.from, edge, edge.name()).changed();
                        }
                    });
                    ui.end_row();
                }
            }
        });
        if changed {
            self.mark_dirty();
        }
    }

    fn timing_fields(&mut self, ui: &mut egui::Ui, what: &Selection, length: f32) {
        theme::section(ui, "Timing");
        let scene = self.scene_mut();
        let times = match what {
            Selection::Actor(id) => scene.actor_mut(id).map(|a| (&mut a.start, &mut a.duration)),
            Selection::Prop(id) => scene
                .props
                .iter_mut()
                .find(|p| p.id == *id)
                .map(|p| (&mut p.start, &mut p.duration)),
            _ => None,
        };
        let mut changed = false;
        if let Some((start, duration)) = times {
            fields(ui, "timing", |ui| changed = timing(ui, start, duration, length));
        }
        if changed {
            self.mark_dirty();
        }
    }

    // -- Props, bubbles, effects and sounds --------------------------------

    fn prop_fields(&mut self, ui: &mut egui::Ui, id: &str) {
        let length = self.scene().duration;
        let Some(p) = self.scene_mut().props.iter_mut().find(|p| p.id == id) else {
            return;
        };
        let before = p.clone();
        let mut changed = false;
        fields(ui, "prop", |ui| {
            changed |= number(ui, "X", &mut p.x, 1.0, ANYWHERE, "");
            changed |= number(ui, "Y", &mut p.y, 1.0, ANYWHERE, "");
            ui.label("Width");
            changed |= ui.add(slider(&mut p.scale_x, 0.1..=4.0)).changed();
            ui.end_row();
            ui.label("Height");
            changed |= ui.add(slider(&mut p.scale_y, 0.1..=4.0)).changed();
            ui.end_row();
            ui.label("Rotation");
            changed |= ui.add(slider(&mut p.rotation, -180.0..=180.0).suffix("°")).changed();
            ui.end_row();
            ui.label("Opacity");
            changed |= ui.add(slider(&mut p.opacity, 0.0..=1.0)).changed();
            ui.end_row();
            ui.label("Layer");
            changed |= ui.add(egui::DragValue::new(&mut p.layer)).changed();
            ui.end_row();
            changed |= timing(ui, &mut p.start, &mut p.duration, length);
            ui.label("Speed");
            changed |= ui.horizontal(|ui| speed_field(ui, &mut p.speed)).inner;
            ui.end_row();
        });
        changed |= ui.checkbox(&mut p.hidden, "Hidden").changed();
        if !changed {
            return;
        }
        let after = p.clone();
        if after.motion.is_some() {
            (p.x, p.y, p.rotation) = (before.x, before.y, before.rotation);
            (p.scale_x, p.scale_y) = (before.scale_x, before.scale_y);
            let what = Selection::Prop(id.to_string());
            edit::place(self.scene_mut(), &what, End::Both, |at| {
                at.x += after.x - before.x;
                at.y += after.y - before.y;
                at.scale_x *= after.scale_x / before.scale_x.max(0.001);
                at.scale_y *= after.scale_y / before.scale_y.max(0.001);
                at.rotation += after.rotation - before.rotation;
            });
        }
        self.mark_dirty();
    }

    fn backdrop_fields(&mut self, ui: &mut egui::Ui, what: &Selection) {
        let Some(bg) = self.scene_mut().background.as_mut() else { return };
        let mut changed = false;
        fields(ui, "backdrop", |ui| match what {
            Selection::BackdropPart(depth) => {
                let mut part = bg.parts.get(depth).cloned().unwrap_or_default();
                changed |= number(ui, "Move X", &mut part.x, 1.0, ANYWHERE, "");
                changed |= number(ui, "Move Y", &mut part.y, 1.0, ANYWHERE, "");
                ui.label("Size");
                changed |= ui.add(slider(&mut part.scale, 0.1..=4.0)).changed();
                ui.end_row();
                ui.label("Rotation");
                changed |= ui.add(slider(&mut part.rotation, -180.0..=180.0).suffix("°")).changed();
                ui.end_row();
                if changed {
                    bg.parts.insert(*depth, part);
                }
            }
            _ => {
                changed |= number(ui, "Move X", &mut bg.x, 1.0, ANYWHERE, "");
                changed |= number(ui, "Move Y", &mut bg.y, 1.0, ANYWHERE, "");
                ui.label("Size");
                changed |= ui.add(slider(&mut bg.scale, 0.5..=4.0)).changed();
                ui.end_row();
            }
        });
        let removed = bg.parts.values().filter(|p| p.removed).count();
        if removed > 0 && ui.button(format!("Bring back deleted parts ({removed})")).clicked() {
            bg.parts.retain(|_, p| !p.removed);
            changed = true;
        }
        if matches!(what, Selection::BackdropPart(_)) {
            if ui.button("Select the whole background").clicked() {
                self.selected = Selection::Backdrop;
            }
        } else {
            theme::muted(ui, "Drag the picture to move it. Furniture and other drawings in it can be dragged on their own.");
            if ui.button("Change background…").clicked() {
                self.tray = TrayTab::Backgrounds;
                self.search.clear();
                self.selected = Selection::None;
            }
        }
        if changed {
            self.mark_dirty();
        }
    }

    fn bubble_fields(&mut self, ui: &mut egui::Ui, id: &str) {
        // Out of the way while the bubble is being changed.
        let (mut fonts, store) = (std::mem::take(&mut self.fonts), self.store.clone());
        let Some(b) = self.scene_mut().bubbles.iter_mut().find(|b| b.id == id) else {
            self.fonts = fonts;
            return;
        };
        let mut changed = ui
            .add(
                egui::TextEdit::multiline(&mut b.text)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text("Type the words here"),
            )
            .changed();
        fields(ui, "bubble", |ui| {
            ui.label("Style");
            egui::ComboBox::from_id_salt("bubble_kind")
                .selected_text(bubble_kind_name(b.kind))
                .show_ui(ui, |ui| {
                    for k in BUBBLES {
                        if ui.selectable_label(b.kind == k, bubble_kind_name(k)).clicked() {
                            b.kind = k;
                            changed = true;
                        }
                    }
                });
            ui.end_row();
            ui.label("Font");
            changed |= fonts.field(ui, &store, b);
            ui.end_row();
            changed |= number(ui, "Text size", &mut b.font_size, 0.5, 6.0..=96.0, "");
            for (name, color, plain) in [
                ("Text colour", &mut b.text_color, Color32::BLACK),
                ("Fill", &mut b.color, Color32::WHITE),
                ("Outline", &mut b.outline, Color32::BLACK),
            ] {
                ui.label(name);
                let mut c = theme::color32(color, plain);
                if ui.color_edit_button_srgba(&mut c).changed() {
                    *color = theme::hex(c);
                    changed = true;
                }
                ui.end_row();
            }
            changed |= number(ui, "X", &mut b.x, 1.0, ANYWHERE, "");
            changed |= number(ui, "Y", &mut b.y, 1.0, ANYWHERE, "");
            changed |= number(ui, "Width", &mut b.w, 1.0, 40.0..=2000.0, "");
            changed |= number(ui, "Height", &mut b.h, 1.0, 32.0..=2000.0, "");
            changed |= number(ui, "Tail X", &mut b.tail_x, 1.0, ANYWHERE, "");
            changed |= number(ui, "Tail Y", &mut b.tail_y, 1.0, ANYWHERE, "");
            changed |= number(ui, "Appears at", &mut b.start, 0.05, TIME, " s");
            changed |= number(ui, "Length", &mut b.duration, 0.05, FRAME..=600.0, " s");
        });
        changed |= ui.checkbox(&mut b.hidden, "Hidden").changed();
        self.fonts = fonts;
        if changed {
            self.mark_dirty();
        }
        self.effects_section(ui, &Selection::Bubble(id.to_string()));
    }

    fn effect_fields(&mut self, ui: &mut egui::Ui, id: &str) {
        let length = self.scene().duration;
        let Some(e) = self.scene_mut().effects.iter_mut().find(|e| e.id == id) else {
            return;
        };
        let mut changed = false;
        let drawn = e.scripted().is_none();
        fields(ui, "effect", |ui| {
            changed |= timing(ui, &mut e.start, &mut e.duration, length);
            if drawn {
                changed |= number(ui, "X", &mut e.x, 1.0, ANYWHERE, "");
                changed |= number(ui, "Y", &mut e.y, 1.0, ANYWHERE, "");
                ui.label("Size");
                changed |= ui.add(slider(&mut e.scale, 0.1..=4.0)).changed();
                ui.end_row();
                ui.label("Rotation");
                changed |= ui.add(slider(&mut e.rotation, -180.0..=180.0).suffix("°")).changed();
                ui.end_row();
                ui.label("Opacity");
                changed |= ui.add(slider(&mut e.opacity, 0.0..=1.0)).changed();
                ui.end_row();
            }
        });
        changed |= ui.checkbox(&mut e.hidden, "Hidden").changed();
        if !drawn {
            theme::muted(
                ui,
                "This effect covers the whole screen. Shakes, flips and fades show when you \
                 press play; the stage holds still while you edit.",
            );
        }
        if changed {
            self.mark_dirty();
        }
    }

    fn sound_fields(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some((s, n)) = edit::find_sound(&self.project, id) else {
            return;
        };
        let sound = &mut self.project.scenes[s].sounds[n];
        fields(ui, "sound", |ui| {
            number(ui, "Starts at", &mut sound.start, 0.05, TIME, " s");
            number(ui, "Length", &mut sound.duration, 0.05, 0.1..=3600.0, " s");
            number(ui, "Skip", &mut sound.trim, 0.05, 0.0..=3600.0, " s");
            number(ui, "Fade in", &mut sound.fade_in, 0.05, 0.0..=60.0, " s");
            number(ui, "Fade out", &mut sound.fade_out, 0.05, 0.0..=60.0, " s");
            ui.label("Volume");
            ui.add(slider(&mut sound.volume, 0.0..=2.0));
            ui.end_row();
        });
        ui.checkbox(&mut sound.looped, "Repeat until it ends");
        let sound = sound.clone();
        let key = format!("clip:{id}");
        let on = self.audition.is_playing(&key);
        if ui.button(if on { "Stop" } else { "Listen" }).clicked() {
            if on {
                self.audition.stop();
            } else {
                self.play_clip(ui.ctx(), &sound, 0.0);
            }
        }
        theme::muted(ui, "\"Starts at\" counts from the start of the scene the sound is in.");
    }

    // -- Scene and camera --------------------------------------------------

    fn scene_fields(&mut self, ui: &mut egui::Ui) {
        let count = self.project.scenes.len();
        let i = self.scene_index;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Name");
            let name = &mut self.scene_mut().name;
            ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
        });
        fields(ui, "scene", |ui| {
            let mut length = self.scene().duration;
            if number(ui, "Duration", &mut length, 0.05, SHORTEST_SCENE..=240.0, " s") {
                self.set_scene_length(i, length);
                changed = true;
            }
        });
        if changed {
            self.mark_dirty();
        }
        theme::section(ui, "Background");
        let background = self.scene().background.clone();
        if let Some(bg) = &background {
            let entry = self.find_entry(AssetKind::Background, &bg.asset_id);
            if let Some(texture) = entry.and_then(|e| self.background_thumb(&e)) {
                let size = texture.size_vec2();
                ui.add(egui::Image::new((texture.id(), size * (180.0 / size.x))));
            }
            ui.label(&bg.name);
        } else {
            theme::muted(ui, "None");
        }
        ui.horizontal(|ui| {
            if ui.button("Change…").clicked() {
                self.tray = TrayTab::Backgrounds;
                self.search.clear();
                self.selected = Selection::None;
            }
            if background.is_some() && ui.button("Remove").clicked() {
                self.scene_mut().set_background(None, 0);
                self.mark_dirty();
            }
        });
        theme::section(ui, "Camera");
        if ui.button("Camera settings…").clicked() {
            self.selected = Selection::Camera(0);
        }
        theme::section(ui, "Scene");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Duplicate").clicked() {
                self.duplicate_scene(i);
            }
            if ui.add_enabled(i > 0, egui::Button::new("Move earlier")).clicked() {
                self.move_scene(i, i - 1);
            }
            if ui.add_enabled(i + 1 < count, egui::Button::new("Move later")).clicked() {
                self.move_scene(i, i + 1);
            }
            let delete = egui::Button::new(RichText::new("Delete").color(DANGER));
            if ui.add_enabled(count > 1, delete).clicked() {
                self.delete_scene(i);
            }
        });
        // Effects without artwork cannot be clicked on the stage.
        let effects: Vec<(String, String)> = self
            .scene()
            .effects
            .iter()
            .map(|e| (e.id.clone(), e.scripted().map_or(e.name.clone(), |s| s.name().into())))
            .collect();
        if !effects.is_empty() {
            theme::section(ui, "Effects in this scene");
            for (id, name) in effects {
                if ui.button(name).clicked() {
                    self.selected = Selection::Effect(id);
                }
            }
        }
    }

    fn camera_fields(&mut self, ui: &mut egui::Ui, current: usize) {
        let length = self.scene().duration;
        let mut shots = edit::shots(&self.scene().camera);
        let count = shots.len();
        let mut changed = false;
        let mut remove = None;
        for (i, shot) in shots.iter_mut().enumerate() {
            let name = match i {
                0 if count == 1 => "The camera shows".to_string(),
                0 => "From".to_string(),
                i if i + 1 == count => "To".to_string(),
                i => format!("Shot {}", i + 1),
            };
            ui.horizontal(|ui| {
                let text = RichText::new(name).strong();
                if ui.selectable_label(current == i, text).clicked() {
                    self.selected = Selection::Camera(i);
                }
                if count > 1 && icons::sized_button(ui, Icon::Trash, true, "Remove this shot", 22.0).clicked() {
                    remove = Some(i);
                }
            });
            fields(ui, &format!("shot{i}"), |ui| {
                if count > 1 {
                    changed |= number(ui, "At", &mut shot.time, 0.05, TIME, " s");
                }
                ui.label("Zoom");
                changed |= ui.add(slider(&mut shot.zoom, 0.5..=8.0)).changed();
                ui.end_row();
                ui.label("Rotation");
                changed |= ui.add(slider(&mut shot.rotation, -45.0..=45.0).suffix("°")).changed();
                ui.end_row();
                changed |= number(ui, "Pan X", &mut shot.x, 1.0, ANYWHERE, "");
                changed |= number(ui, "Pan Y", &mut shot.y, 1.0, ANYWHERE, "");
            });
            ui.add_space(4.0);
        }
        if let Some(i) = remove {
            shots.remove(i);
            self.selected = Selection::Camera(i.saturating_sub(1));
            changed = true;
        }
        let tip = "Move the camera to another shot during the scene";
        if ui.add(theme::teal_button("ADD CAMERA MOVE")).on_hover_text(tip).clicked() {
            let last = shots[shots.len() - 1];
            let time = if count == 1 { length.min(1.0) } else { length.max(last.time + FRAME) };
            shots.push(CameraKey { time, zoom: last.zoom * 1.4, ..last });
            self.selected = Selection::Camera(shots.len() - 1);
            changed = true;
        }
        ui.horizontal(|ui| {
            let on = self.through_camera;
            if ui.selectable_label(on, "Look through the camera").clicked() {
                self.through_camera = !on;
                self.mark_dirty();
            }
            let moved = edit::has_camera(&self.scene().camera);
            if ui.add_enabled(moved, egui::Button::new("Reset")).clicked() {
                shots = Vec::new();
                self.selected = Selection::Camera(0);
                changed = true;
            }
        });
        theme::muted(ui, "Drag the frame on the stage to move the camera, or its corners to zoom.");
        if changed {
            edit::set_shots(&mut self.scene_mut().camera, shots);
            self.mark_dirty();
        }
    }

    pub(crate) fn selection_exists(&self) -> bool {
        let scene: &Scene = self.scene();
        match &self.selected {
            Selection::None => false,
            Selection::Scene => true,
            Selection::Backdrop => scene.background.is_some(),
            Selection::BackdropPart(depth) => scene
                .background
                .as_ref()
                .is_some_and(|b| !b.parts.get(depth).is_some_and(|p| p.removed)),
            Selection::Camera(i) => *i < edit::shots(&scene.camera).len(),
            Selection::Actor(id) => scene.actor(id).is_some(),
            Selection::Prop(id) => scene.props.iter().any(|p| p.id == *id),
            Selection::Bubble(id) => scene.bubbles.iter().any(|b| b.id == *id),
            Selection::Effect(id) => scene.effects.iter().any(|e| e.id == *id),
            Selection::Sound(id) => edit::find_sound(&self.project, id).is_some(),
        }
    }
}

fn standing(time: f32) -> ActionCue {
    ActionCue {
        time,
        action_id: "stand".into(),
        facial_id: None,
        looped: true,
        phase: 0.0,
        speed: 1.0,
    }
}

fn group_title(group: &str) -> String {
    if group.is_empty() {
        return "Actions".into();
    }
    let mut letters = group.chars();
    let first = letters.next().expect("not empty");
    first.to_uppercase().chain(letters).collect()
}

fn same_place(a: &MotionPoint, b: &MotionPoint) -> bool {
    MotionPoint { t: b.t, ..*a } == *b
}

fn motion_card(ui: &mut egui::Ui, name: &str, id: usize, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::default()
        .fill(theme::CARD)
        .corner_radius(4)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(name).color(TEXT).strong());
            fields(ui, &format!("motion{id}"), add);
        });
}
