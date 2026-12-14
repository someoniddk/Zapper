//! The creator's window around the character: the round buttons for the parts,
//! the parts to choose from, the colours and the pad that nudges a part.

use eframe::egui::{
    self, Align, Color32, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Vec2,
};
use zapper_core::{new_id, role_label, Character, CharacterKind, ThemeCatalog};

use crate::app::{Mode, Selection, TrayTab, ZapperApp};
use crate::creator::{
    category_label, choices, color_roles, creator_categories, BLANK, DECORATION, FIGURE, OPTIONAL,
};
use crate::icons::{self, Icon};
use crate::theme::{self, MUTED, TEAL, TEAL_LIGHT, TEXT};
use crate::thumbs::{Shot, Source};
use crate::tray::{Grid, Pick};

/// The original's orange for the open tab and the disk.
const ORANGE: Color32 = Color32::from_rgb(255, 125, 38);
/// Light enough for black outlines, far from bright.
const TILE: Color32 = Color32::from_rgb(98, 109, 134);

fn category_icon(category: &str) -> Icon {
    match category {
        FIGURE => Icon::Figure,
        "upper_body" | "GoUpper" => Icon::Shirt,
        "lower_body" | "GoLower" => Icon::Trousers,
        "GoHands" => Icon::Hand,
        "GoBehindBody" => Icon::Cape,
        "GoFeet" => Icon::Shoe,
        "faceshape" => Icon::Face,
        "hair" => Icon::Hair,
        "beard" => Icon::Beard,
        "mouth" => Icon::Lips,
        "ear" => Icon::Ear,
        "mustache" => Icon::Mustache,
        "eye" => Icon::Eye,
        "eyebrow" => Icon::Brow,
        "nose" => Icon::Nose,
        "glasses" => Icon::Glasses,
        _ => Icon::Extras,
    }
}

/// What one press of a button on the pad does: the original's steps.
#[derive(Clone, Copy)]
enum Nudge {
    Move(f32, f32),
    Size(f32, f32),
    Turn(f32),
    Apart(f32),
}

impl ZapperApp {
    /// The round teal buttons along the top.
    pub(crate) fn creator_bar(&mut self, ctx: &egui::Context, catalog: &ThemeCatalog) {
        let frame = egui::Frame::default().fill(theme::PANEL_ALT).inner_margin(egui::Margin::symmetric(12, 6));
        egui::TopBottomPanel::top("creator_bar").exact_height(64.0).frame(frame).show(ctx, |ui| {
            let mut categories = creator_categories(catalog);
            if self.creator.character.kind == CharacterKind::Prebuilt {
                categories.clear();
            }
            if !categories.is_empty() && !categories.contains(&self.creator.category) {
                let first = categories.iter().find(|c| *c != FIGURE).unwrap_or(&categories[0]);
                self.creator.category = first.clone();
            }
            ui.horizontal_centered(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.creator_actions(ui, catalog);
                    ui.add_space(10.0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        self.category_buttons(ui, &categories);
                    });
                });
            });
        });
    }

    fn category_buttons(&mut self, ui: &mut egui::Ui, categories: &[String]) {
        let Some(at) = categories.iter().position(|c| *c == self.creator.category) else {
            theme::muted(ui, "This character is ready-made. Its look cannot be changed.");
            return;
        };
        let mut open = None;
        if icons::sized_button(ui, Icon::Left, at > 0, "The part before", 34.0).clicked() {
            open = Some(at - 1);
        }
        let room = ui.available_width() - 40.0;
        let step = (room / categories.len() as f32).clamp(26.0, 46.0);
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, category) in categories.iter().enumerate() {
            let (cell, response) = ui.allocate_exact_size(Vec2::new(step, 50.0), Sense::click());
            let name = category_label(category);
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(format!("part:{category}")), cell));
            let on = i == at && !self.creator.trying;
            let radius = step * if on { 0.52 } else { 0.4 };
            let fill = match (on, response.hovered()) {
                (true, _) => ORANGE,
                (_, true) => TEAL_LIGHT,
                _ => TEAL,
            };
            ui.painter().circle_filled(cell.center(), radius, fill);
            let mark = Rect::from_center_size(cell.center(), Vec2::splat(radius * 1.25));
            icons::paint(ui.painter(), category_icon(category), mark, Color32::WHITE);
            if response.clicked() {
                open = Some(i);
            }
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
            response.on_hover_text(name);
        }
        if icons::sized_button(ui, Icon::Right, at + 1 < categories.len(), "The next part", 34.0).clicked() {
            open = Some(at + 1);
        }
        if let Some(i) = open {
            self.creator.category = categories[i].clone();
            self.creator.trying = false;
        }
    }

    /// Undo, options, preview and saving. Laid out from the right.
    fn creator_actions(&mut self, ui: &mut egui::Ui, catalog: &ThemeCatalog) {
        ui.menu_button(RichText::new("⏷").size(13.0), |ui| {
            if ui.button("Save and add to video").clicked() {
                ui.close_menu();
                self.save_creation(true);
            }
            let known = self.library.get(&self.creator.character.id).is_some();
            let new = ui.add_enabled(known, egui::Button::new("Save as a new character"));
            if new.on_hover_text("Keeps the one you started from").clicked() {
                ui.close_menu();
                self.creator.character.id = new_id("char");
                self.save_creation(false);
            }
        });
        let save = egui::Button::new(RichText::new("      SAVE").color(Color32::WHITE).strong())
            .fill(Color32::from_rgb(196, 88, 18))
            .min_size(Vec2::new(82.0, 30.0));
        let save = ui.add(save).on_hover_text("Keeps it in My characters, for every video");
        let disk = save.rect.left_center() + Vec2::new(18.0, 0.0);
        icons::paint(ui.painter(), Icon::Save, Rect::from_center_size(disk, Vec2::splat(17.0)), Color32::WHITE);
        if save.clicked() && self.save_creation(false) {
            // Straight to where it went.
            self.mode = Mode::Maker;
            self.selected = Selection::None;
            self.tray = TrayTab::Characters;
            self.tray_group[TrayTab::Characters as usize] = 0;
            self.search.clear();
        }
        let name = if self.creator.trying { "BACK TO PARTS" } else { "PREVIEW" };
        let tip = "See what the character can do";
        if ui.add(theme::teal_button(name)).on_hover_text(tip).clicked() {
            self.creator.trying = !self.creator.trying;
            self.creator.time = 0.0;
        }
        let gear = ui.menu_button(RichText::new("     ⏷").size(13.0), |ui| self.creator_options(ui, catalog));
        let gear = Rect::from_center_size(gear.response.rect.left_center() + Vec2::new(16.0, 0.0), Vec2::splat(16.0));
        icons::paint(ui.painter(), Icon::Gear, gear, TEXT);
        let redo = self.creator.can_step(true);
        if icons::button(ui, Icon::Redo, redo, "Redo (Ctrl+Y)").clicked() {
            self.creator.step(true);
        }
        let undo = self.creator.can_step(false);
        if icons::button(ui, Icon::Undo, undo, "Undo (Ctrl+Z)").clicked() {
            self.creator.step(false);
        }
    }

    fn creator_options(&mut self, ui: &mut egui::Ui, catalog: &ThemeCatalog) {
        ui.set_min_width(170.0);
        let modular = self.creator.character.kind == CharacterKind::Modular;
        if ui.add_enabled(modular, egui::Button::new("Surprise me")).clicked() {
            self.creator.surprise(catalog);
            ui.close_menu();
        }
        if ui.add_enabled(modular, egui::Button::new("Random colors")).clicked() {
            self.creator.randomize_colors(catalog);
            ui.close_menu();
        }
        if ui.add_enabled(modular, egui::Button::new("Start over")).clicked() {
            // Undo brings everything back, so the id stays too.
            let old = &self.creator.character;
            let shape = catalog.bodyshape(&old.bodyshape).or(catalog.bodyshapes.first());
            if let Some(bs) = shape {
                let (id, name) = (old.id.clone(), old.name.clone());
                self.creator.character = Character::from_bodyshape(catalog, bs, id, name);
            }
            ui.close_menu();
        }
        ui.separator();
        ui.checkbox(&mut self.creator.animating, "Let the character move");
    }

    /// The right side: the character, the pad and the colours.
    pub(crate) fn creator_person(&mut self, ctx: &egui::Context, catalog: &ThemeCatalog) {
        let window = ctx.screen_rect().width();
        egui::SidePanel::right("creator_person")
            .resizable(true)
            .default_width(window * 0.42)
            .width_range(360.0..=(window * 0.6).max(380.0))
            .frame(theme::panel_frame())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let name = &mut self.creator.character.name;
                    ui.add(egui::TextEdit::singleline(name).desired_width(ui.available_width()));
                });
                ui.add_space(4.0);
                self.creator_stage(ui);
                if self.creator.trying {
                    return;
                }
                if self.creator.pad && self.creator.movable() {
                    self.creator_pad(ui);
                }
                egui::ScrollArea::vertical()
                    .id_salt("cc_colors")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.creator_colors(ui, catalog);
                        if self.creator.movable() && self.creator.category != FIGURE {
                            self.placement_ui(ui);
                        }
                    });
            });
    }

    /// The dark pad with the six small buttons and the teal cross.
    fn creator_pad(&mut self, ui: &mut egui::Ui) {
        let (pad, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 84.0), Sense::hover());
        ui.painter().rect_filled(pad, 3.0, Color32::from_rgb(12, 14, 19));
        let mut press = None;
        let mut button = |ui: &mut egui::Ui, icon: Icon, at: Pos2, tip: &str, what: Nudge| {
            let rect = Rect::from_center_size(at, Vec2::splat(25.0));
            let r = ui.interact(rect, ui.id().with(("pad", tip)), Sense::click_and_drag()).on_hover_text(tip);
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(tip.to_string()), rect));
            ui.painter().rect_filled(rect, 3.0, if r.hovered() { TEAL_LIGHT } else { TEAL });
            icons::paint(ui.painter(), icon, rect.shrink(4.0), Color32::WHITE);
            if r.contains_pointer() && r.is_pointer_button_down_on() {
                press = Some((r.id, what));
            }
        };
        let left = pad.left_center() + Vec2::new((pad.width() * 0.5 - 170.0).max(24.0), 0.0);
        let spot = |x: f32, y: f32| left + Vec2::new(x, y);
        let figure = self.creator.category == FIGURE;
        button(ui, Icon::Wider, spot(0.0, -15.0), "Wider", Nudge::Size(0.01, 0.0));
        button(ui, Icon::Narrower, spot(0.0, 15.0), "Narrower", Nudge::Size(-0.01, 0.0));
        button(ui, Icon::Taller, spot(31.0, -15.0), "Taller", Nudge::Size(0.0, 0.01));
        button(ui, Icon::Shorter, spot(31.0, 15.0), "Shorter", Nudge::Size(0.0, -0.01));
        if !figure {
            button(ui, Icon::TurnLeft, spot(62.0, -15.0), "Turn left", Nudge::Turn(-1.0));
            button(ui, Icon::TurnRight, spot(62.0, 15.0), "Turn right", Nudge::Turn(1.0));
        }
        button(ui, Icon::Plus, spot(105.0, -15.0), "Bigger", Nudge::Size(0.01, 0.01));
        button(ui, Icon::Minus, spot(105.0, 15.0), "Smaller", Nudge::Size(-0.01, -0.01));
        if matches!(self.creator.category.as_str(), "eye" | "eyebrow" | "glasses") {
            button(ui, Icon::ArrowRight, spot(148.0, -15.0), "Further apart", Nudge::Apart(1.0));
            button(ui, Icon::ArrowLeft, spot(148.0, 15.0), "Closer together", Nudge::Apart(-1.0));
        }
        let cross = spot(230.0, 0.0);
        ui.painter().rect_filled(Rect::from_center_size(cross, Vec2::splat(26.0)), 0.0, TEAL);
        button(ui, Icon::ArrowUp, cross - Vec2::new(0.0, 25.0), "Up", Nudge::Move(0.0, -1.0));
        button(ui, Icon::ArrowDown, cross + Vec2::new(0.0, 25.0), "Down", Nudge::Move(0.0, 1.0));
        button(ui, Icon::ArrowLeft, cross - Vec2::new(25.0, 0.0), "Left", Nudge::Move(-1.0, 0.0));
        button(ui, Icon::ArrowRight, cross + Vec2::new(25.0, 0.0), "Right", Nudge::Move(1.0, 0.0));
        let close = Rect::from_center_size(pad.right_top() + Vec2::new(-13.0, 13.0), Vec2::splat(20.0));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(close));
        if icons::sized_button(&mut corner, Icon::Close, true, "Close", 20.0).clicked() {
            self.creator.pad = false;
        }
        // Once for a click, then over and over while the button is held.
        let held = ui.id().with("pad_held");
        let Some((id, what)) = press else {
            ui.data_mut(|d| d.remove::<(egui::Id, f64)>(held));
            return;
        };
        ui.ctx().request_repaint();
        let now = ui.input(|i| i.time);
        let next = ui.data(|d| d.get_temp::<(egui::Id, f64)>(held)).filter(|h| h.0 == id).map(|h| h.1);
        if next.is_none_or(|next| now >= next) {
            self.nudge_part(what);
            let wait = if next.is_none() { 0.35 } else { 0.033 };
            ui.data_mut(|d| d.insert_temp(held, (id, now + wait)));
        }
    }

    fn nudge_part(&mut self, what: Nudge) {
        if self.creator.category == FIGURE {
            let figure = &mut self.creator.character.figure;
            match what {
                Nudge::Move(x, y) => {
                    figure.head_at.0 = (figure.head_at.0 + x).clamp(-120.0, 120.0);
                    figure.head_at.1 = (figure.head_at.1 + y).clamp(-120.0, 120.0);
                }
                Nudge::Size(x, y) => {
                    figure.head.0 = (figure.head.0 + x).clamp(0.3, 3.0);
                    figure.head.1 = (figure.head.1 + y).clamp(0.3, 3.0);
                }
                Nudge::Turn(_) | Nudge::Apart(_) => {}
            }
            return;
        }
        let Some(part) = self.creator.active_part() else { return };
        match what {
            Nudge::Move(x, y) => {
                part.x = (part.x + x).clamp(-120.0, 120.0);
                part.y = (part.y + y).clamp(-120.0, 120.0);
            }
            Nudge::Size(x, y) => {
                part.scale_x = (part.scale_x + x).clamp(0.2, 4.0);
                part.scale_y = (part.scale_y + y).clamp(0.2, 4.0);
            }
            Nudge::Turn(by) => part.rotation = (part.rotation + by + 180.0).rem_euclid(360.0) - 180.0,
            Nudge::Apart(by) => part.offset = (part.offset + by).clamp(-100.0, 100.0),
        }
    }

    /// The colours of the open tab, and the others folded away.
    fn creator_colors(&mut self, ui: &mut egui::Ui, catalog: &ThemeCatalog) {
        let roles = color_roles(&self.creator.character, catalog, &self.creator.category);
        if roles.is_empty() {
            theme::muted(ui, "This character's colors come from its original artwork.");
            return;
        }
        let category = self.creator.category.clone();
        // Skin belongs to the face, and to the parts made of skin.
        let skin = matches!(category.as_str(), FIGURE | "faceshape" | "ear" | "nose");
        let component = |role: &str| catalog.color(role).map_or("", |c| c.component.as_str());
        let (own, rest): (Vec<_>, Vec<_>) = roles
            .iter()
            .partition(|r| component(r) == category || (skin && component(r) == "bodyshape"));
        for role in &own {
            self.color_row(ui, catalog, role);
        }
        if !rest.is_empty() {
            let title = if own.is_empty() { "Colors" } else { "Other colors" };
            egui::CollapsingHeader::new(RichText::new(title).size(12.5))
                .id_salt("cc_other_colors")
                .show(ui, |ui| rest.iter().for_each(|role| self.color_row(ui, catalog, role)));
        }
    }

    fn color_row(&mut self, ui: &mut egui::Ui, catalog: &ThemeCatalog, role: &str) {
        let chosen = self.creator.color(role).cloned();
        let mut c = chosen.as_deref().map_or(theme::BACKDROP, |h| theme::color32(h, Color32::GRAY));
        let entry = catalog.color(role);
        let icon = entry.map_or(Icon::Figure, |c| match c.component.as_str() {
            "bodyshape" => Icon::Figure,
            other => category_icon(other),
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            let (spot, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
            icons::paint(ui.painter(), icon, spot.shrink(1.0), ORANGE);
            let name = RichText::new(role_label(role)).size(12.0).color(MUTED);
            ui.allocate_ui_with_layout(Vec2::new(96.0, 20.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(96.0);
                ui.add(egui::Label::new(name).truncate());
            });
            let tip = "Any color you like";
            if ui.color_edit_button_srgba(&mut c).on_hover_text(tip).changed() {
                self.creator.set_color(catalog, role, &theme::hex(c));
            }
            for hex in entry.iter().flat_map(|c| &c.choices).take(24) {
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                let radius = if r.hovered() { 10.5 } else { 9.0 };
                ui.painter().circle_filled(rect.center(), radius, theme::color32(hex, Color32::GRAY));
                let line = if chosen.as_ref().is_some_and(|c| c.eq_ignore_ascii_case(hex)) {
                    Stroke::new(2.5_f32, theme::SELECT)
                } else {
                    Stroke::new(1.0_f32, Color32::from_white_alpha(60))
                };
                ui.painter().circle_stroke(rect.center(), radius, line);
                if r.clicked() {
                    self.creator.set_color(catalog, role, hex);
                }
            }
        });
        ui.add_space(3.0);
    }

    /// The left side: the parts to choose from, or what the character can do.
    pub(crate) fn creator_chooser(&mut self, ctx: &egui::Context, catalog: &ThemeCatalog) {
        let frame = egui::Frame::default().fill(theme::BG).inner_margin(egui::Margin::same(12));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            if self.creator.trying || self.creator.character.kind == CharacterKind::Prebuilt {
                self.tryout_page(ui);
                return;
            }
            let category = self.creator.category.clone();
            if category.is_empty() {
                theme::muted(ui, "This theme has no parts to build a character from.");
                return;
            }
            if category == FIGURE {
                egui::ScrollArea::vertical().id_salt("cc_figure_page").show(ui, |ui| self.figure_ui(ui, catalog));
                return;
            }
            if category == DECORATION {
                self.worn_decorations(ui);
            }
            egui::ScrollArea::vertical()
                .id_salt(("cc_choices", &category))
                .auto_shrink([false, false])
                .show(ui, |ui| self.part_grid(ui, catalog, &category));
        });
    }

    fn part_grid(&mut self, ui: &mut egui::Ui, catalog: &ThemeCatalog, category: &str) {
        const GAP: f32 = 10.0;
        let character = &self.creator.character;
        let current = character.part_id(category).filter(|id| *id != BLANK).unwrap_or("").to_string();
        let mut items: Vec<(String, String)> = choices(catalog, character, category)
            .into_iter()
            .map(|d| (d.id.clone(), if d.name.trim().is_empty() { &d.id } else { &d.name }.clone()))
            .collect();
        if items.is_empty() {
            theme::muted(ui, "Nothing to choose from here.");
            return;
        }
        if OPTIONAL.contains(&category) {
            items.insert(0, (String::new(), "None".into()));
        }
        // Five in a row, as in the original. More in a very wide window.
        let width = ui.available_width() - 10.0;
        let columns = ((width / 170.0) as usize).max(5);
        let side = (width - GAP * (columns - 1) as f32) / columns as f32;
        let rows = items.len().div_ceil(columns);
        let height = rows as f32 * (side + GAP);
        let (area, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let view = ui.clip_rect();
        let row_at = |y: f32| ((y - area.top()) / (side + GAP)).max(0.0);
        let first = row_at(view.top()).floor() as usize * columns;
        let last = (row_at(view.bottom()).ceil() as usize * columns).min(items.len());
        let mut wear = None;
        for (i, (id, name)) in items.iter().enumerate().take(last).skip(first) {
            let at = Vec2::new((i % columns) as f32, (i / columns) as f32) * (side + GAP);
            let cell = Rect::from_min_size(area.min + at, Vec2::splat(side));
            let r = ui.interact(cell, ui.id().with(("cc_part", category, id)), Sense::click());
            let on = category != DECORATION && *id == current;
            let fill = if r.hovered() || on { TILE.gamma_multiply(1.18) } else { TILE };
            ui.painter().rect_filled(cell, 4.0, fill);
            // Long tops hide the legs, so trousers have an empty one too.
            if id.is_empty() || id == BLANK {
                let sign = Rect::from_center_size(cell.center(), Vec2::splat(side * 0.5));
                icons::paint(ui.painter(), Icon::None, sign, Color32::from_rgb(190, 197, 212));
            } else if let Some(picture) = self.loose_part(ui.ctx(), catalog, category, id) {
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                ui.painter().image(picture.id(), cell, uv, Color32::WHITE);
            }
            if on {
                ui.painter().rect_stroke(cell, 4.0, Stroke::new(3.0_f32, TEAL_LIGHT), StrokeKind::Inside);
            }
            if r.clicked() {
                wear = Some(id.clone());
            }
            r.on_hover_text(name);
        }
        if let Some(id) = wear {
            self.creator.set_part(catalog, category, &id);
        }
    }

    /// The picture of a part, in the character's colours. Drawn in the
    /// background; until then the previous picture stays up.
    fn loose_part(
        &mut self,
        ctx: &egui::Context,
        catalog: &ThemeCatalog,
        category: &str,
        id: &str,
    ) -> Option<TextureHandle> {
        let slot = format!("{category}/{id}");
        let last = self.creator.thumbs.get(&slot).cloned();
        // Dragging a colour changes the character every frame. Wait for the
        // final colour instead of drawing every one on the way.
        if last.is_some() && ctx.input(|i| i.pointer.any_down()) {
            return last;
        }
        // Only what decides how this part looks, so its picture is kept while
        // other parts are changed.
        let worn = &self.creator.character;
        let mut plain = Character {
            kind: worn.kind,
            theme_id: worn.theme_id.clone(),
            bodyshape: worn.bodyshape.clone(),
            colors: worn.colors.clone(),
            ..Default::default()
        };
        for key in ["skeleton", "freeaction"] {
            if let Some(part) = worn.parts.get(key) {
                plain.parts.insert(key.into(), part.clone());
            }
        }
        let mine = (std::mem::replace(&mut self.creator.character, plain), self.creator.piece.clone());
        self.creator.set_part(catalog, category, id);
        let key = self.creator.active_key(category);
        let look = std::mem::replace(&mut self.creator.character, mine.0);
        self.creator.piece = mine.1;
        let text = serde_json::to_string(&look).unwrap_or_default();
        let (store, shared) = (&self.store, &self.catalog);
        let ready = self.thumbs.get(&format!("part:{category}:{text}"), || {
            Some(Source::Part(Box::new(look), key, store.clone(), shared.clone()))
        });
        match ready {
            Some(texture) => {
                self.creator.thumbs.insert(slot, texture.clone());
                Some(texture)
            }
            None => last,
        }
    }

    /// Everything the character can do, behind PREVIEW.
    fn tryout_page(&mut self, ui: &mut egui::Ui) {
        let character = self.creator.character.clone();
        let look = crate::tray::look(&character);
        let faces = self.facials_of(&character);
        if !faces.is_empty() {
            ui.horizontal(|ui| {
                ui.label("Expression");
                let mut chosen = self.creator.facial.clone();
                let name = faces.iter().find(|f| f.0 == chosen).map_or("Auto", |f| f.1.as_str());
                egui::ComboBox::from_id_salt("cc_facial").selected_text(name).width(180.0).height(420.0).show_ui(
                    ui,
                    |ui| {
                        ui.selectable_value(&mut chosen, String::new(), "Auto");
                        for (id, name) in &faces {
                            ui.selectable_value(&mut chosen, id.clone(), name);
                        }
                    },
                );
                self.creator.facial = chosen;
            });
            ui.add_space(6.0);
        }
        let actions = self.actions_of(&character);
        let names: Vec<String> = actions.iter().map(|a| a.1.clone()).collect();
        egui::ScrollArea::vertical().id_salt("cc_actions").auto_shrink([false, false]).show(ui, |ui| {
            let grid = Grid {
                id: "cc_action",
                columns: 5,
                shape: 1.28,
                labels: true,
                current: actions.iter().position(|a| a.0 == self.creator.action),
                plus: None,
            };
            let pick = self.picture_grid(ui, grid, &names, None, |app, i| {
                app.pose_thumb(&look, &actions[i].0, "", Shot::Action { flip: false }, || character.clone())
            });
            if let Some(Pick::Click(i)) = pick {
                self.creator.action = actions[i].0.clone();
                self.creator.time = 0.0;
                self.creator.animating = true;
            }
        });
    }
}
