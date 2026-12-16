//! The top bar and the asset tray: icon tabs, a blue list of groups and a grid
//! of pictures. Click a picture to add it, or drag it onto the stage.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, TextureHandle, UiBuilder, Vec2,
};
use std::path::PathBuf;
use zapper_core::{
    new_id, AssetEntry, AssetKind, Bubble, BubbleKind, Character, EffectObject, Project, Scene,
    ScriptedEffect,
};

use crate::app::{bubble_kind_name, truncate, Mode, Pending, Selection, TrayTab, ZapperApp};
use crate::icons::{self, Icon};
use crate::theme::{self, ACCENT, MUTED, NAVY, TEAL, TEAL_LIGHT, TEXT, TRAY, TRAY_ON};
use crate::thumbs::{Pose, Shot, Source};
use crate::voice::PickFor;

/// Something from the tray that can be put into the scene.
#[derive(Clone)]
pub(crate) enum TrayItem {
    Background(AssetEntry),
    Character(Box<Character>),
    Prop(AssetEntry),
    Effect(AssetEntry),
    Sound(AssetEntry),
    OwnSound(PathBuf),
    Bubble(BubbleKind),
}

/// What the user did in a picture grid.
pub(crate) enum Pick {
    Plus,
    Click(usize),
    /// Started dragging a picture out of the grid.
    Carry(usize, Option<TextureHandle>),
    /// The pointer is over a picture.
    Hover(usize),
}

pub(crate) struct Grid<'a> {
    pub id: &'a str,
    pub columns: usize,
    /// Height of a picture for a width of 1.
    pub shape: f32,
    pub labels: bool,
    pub current: Option<usize>,
    /// Explains the green plus tile at the front, if there is one.
    pub plus: Option<&'a str>,
}

pub(crate) const BUBBLES: [BubbleKind; 6] = [
    BubbleKind::Speech,
    BubbleKind::Thought,
    BubbleKind::Shout,
    BubbleKind::Caption,
    BubbleKind::Sign,
    BubbleKind::Blank,
];

/// Lay out a tray's blue list on the left and its content on the right.
pub(crate) fn split<R>(
    ui: &mut egui::Ui,
    side: f32,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let full = ui.available_rect_before_wrap();
    ui.advance_cursor_after_rect(full);
    let (list, rest) = full.split_left_right_at_x(full.left() + side);
    ui.painter().rect_filled(list, 0.0, TRAY);
    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
        ui.set_clip_rect(list.intersect(ui.clip_rect()));
        left(ui);
    });
    ui.scope_builder(UiBuilder::new().max_rect(rest.shrink2(Vec2::new(6.0, 6.0))), |ui| {
        ui.set_clip_rect(rest.intersect(ui.clip_rect()));
        right(ui)
    })
    .inner
}

/// The blue list: a search field and the groups. Returns a clicked group.
pub(crate) fn groups(
    ui: &mut egui::Ui,
    id: &str,
    search: &mut String,
    names: &[String],
    current: usize,
) -> Option<usize> {
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width();
    let searching = !search.is_empty();
    let row = ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.add_sized(
            [width - 30.0, 30.0],
            egui::TextEdit::singleline(search)
                .id_salt((id, "search"))
                .hint_text(RichText::new("Search…").color(Color32::from_rgb(150, 172, 220)))
                .frame(false)
                .vertical_align(Align::Center),
        );
        let icon = if searching { Icon::Close } else { Icon::Search };
        icons::sized_button(ui, icon, true, if searching { "Clear the search" } else { "Search" }, 20.0)
            .clicked()
    });
    if row.inner {
        search.clear();
    }
    let mut picked = None;
    egui::ScrollArea::vertical()
        .id_salt((id, "groups"))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (i, name) in names.iter().enumerate() {
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                let on = i == current && !searching;
                if on || response.hovered() {
                    let fill = if on { TRAY_ON } else { TRAY_ON.gamma_multiply(0.5) };
                    ui.painter().rect_filled(rect, 0.0, fill);
                }
                let fit = (rect.width() / 7.0) as usize;
                ui.painter().text(
                    rect.left_center() + Vec2::new(8.0, 0.0),
                    Align2::LEFT_CENTER,
                    truncate(name, fit.max(4)),
                    FontId::proportional(13.0),
                    if on { Color32::WHITE } else { Color32::from_rgb(205, 217, 243) },
                );
                if response.on_hover_text(name).clicked() {
                    picked = Some(i);
                    search.clear();
                }
            }
        });
    picked
}

/// Tabs with a coloured line on top of the open one. Returns a clicked tab.
pub(crate) fn tabs(ui: &mut egui::Ui, names: &[&str], current: usize) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
    let width = rect.width() / names.len() as f32;
    let mut clicked = None;
    for (i, name) in names.iter().enumerate() {
        let tab = Rect::from_min_size(
            rect.min + Vec2::new(i as f32 * width, 0.0),
            Vec2::new(width, rect.height()),
        );
        let response = ui.interact(tab, ui.id().with(("tab", *name)), Sense::click());
        let on = i == current;
        let hot = on || response.hovered();
        ui.painter()
            .rect_filled(tab, 0.0, if on { theme::PANEL } else { theme::PANEL_ALT });
        if on {
            let line = Rect::from_min_size(tab.min, Vec2::new(width, 3.0));
            ui.painter().rect_filled(line, 0.0, ACCENT);
        }
        ui.painter().text(
            tab.center(),
            Align2::CENTER_CENTER,
            *name,
            FontId::proportional(12.0),
            if on { ACCENT } else if hot { TEXT } else { MUTED },
        );
        if response.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

impl ZapperApp {
    // -- Top bar -----------------------------------------------------------

    pub(crate) fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("zapper_top")
            .exact_height(50.0)
            .frame(
                egui::Frame::default()
                    .fill(NAVY)
                    .inner_margin(egui::Margin::symmetric(12, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let size = self.logo.size_vec2();
                    let height = 40.0;
                    ui.add(egui::Image::new((
                        self.logo.id(),
                        Vec2::new(height * size.x / size.y, height),
                    )));
                    if self.mode == Mode::Creator {
                        ui.add_space(8.0);
                        if ui.add(theme::teal_button("BACK TO VIDEO")).clicked() {
                            self.mode = Mode::Maker;
                        }
                        ui.label(RichText::new("Character Creator").size(16.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.theme_menu(ui);
                        });
                        return;
                    }
                    ui.add_space(4.0);
                    self.theme_menu(ui);
                    let tip = "Import a classic movie ZIP (Ctrl+I)";
                    if icons::sized_button(ui, Icon::Import, true, tip, 34.0).clicked() {
                        self.show_import();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.project.title)
                            .desired_width(200.0)
                            .hint_text("Video title"),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.main_menu(ui, ctx);
                        if ui.add(theme::teal_button("EXPORT")).clicked() {
                            self.show_export = true;
                        }
                        if ui
                            .add(theme::teal_button("SAVE"))
                            .on_hover_text("Ctrl+S")
                            .clicked()
                        {
                            self.save_project();
                        }
                        if ui.add(theme::accent_button("▶  PREVIEW")).clicked() {
                            self.open_preview(self.time);
                        }
                        ui.add_space(6.0);
                        let (undo, redo) = self.history.steps();
                        if icons::button(ui, Icon::Redo, redo, "Redo (Ctrl+Y)").clicked() {
                            self.undo_redo(true);
                        }
                        if icons::button(ui, Icon::Undo, undo, "Undo (Ctrl+Z)").clicked() {
                            self.undo_redo(false);
                        }
                        let full = self.clipboard.is_some();
                        if icons::button(ui, Icon::Paste, full, "Paste (Ctrl+V)").clicked() {
                            self.paste();
                        }
                        if icons::button(ui, Icon::Copy, true, "Copy (Ctrl+C)").clicked() {
                            self.copy();
                        }
                    });
                });
            });
    }

    fn theme_menu(&mut self, ui: &mut egui::Ui) {
        let themes: Vec<(String, String)> = self
            .catalogs
            .summaries()
            .iter()
            .map(|s| (s.id.clone(), s.name.clone()))
            .collect();
        egui::ComboBox::from_id_salt("theme_picker")
            .selected_text(RichText::new(&self.shelf.name).size(14.0))
            .width(160.0)
            .height(420.0)
            .show_ui(ui, |ui| {
                for (id, name) in &themes {
                    let on = *id == self.shelf.id;
                    if ui.selectable_label(on, name).clicked() && !on {
                        self.show_theme(id);
                    }
                }
            })
            .response
            .on_hover_text("The theme the tray shows. One video can have things from many themes.");
    }

    fn main_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let menu = ui.menu_button(RichText::new("     ⏷").size(14.0), |ui| {
            ui.set_min_width(190.0);
            let item = |ui: &mut egui::Ui, name: &str, keys: &str| {
                let button = egui::Button::new(name).shortcut_text(keys).frame(false);
                let hit = ui.add(button.min_size(Vec2::new(190.0, 24.0))).clicked();
                if hit {
                    ui.close_menu();
                }
                hit
            };
            if item(ui, "New video", "") {
                self.request(Pending::New, ctx);
            }
            if item(ui, "Open…", "Ctrl+O") {
                self.show_open = true;
            }
            if item(ui, "Import a classic movie…", "Ctrl+I") {
                self.show_import();
            }
            if item(ui, "Export video…", "") {
                self.show_export = true;
            }
            ui.separator();
            if item(ui, "Character Creator", "") {
                self.new_character();
            }
            ui.separator();
            let mut snap = (self.prefs.snap_objects, self.prefs.snap_camera);
            ui.checkbox(&mut snap.0, "Snap to objects");
            ui.checkbox(&mut snap.1, "Snap to camera")
                .on_hover_text("The edges, middle and thirds of the picture. Hold Ctrl while dragging to move freely.");
            if snap != (self.prefs.snap_objects, self.prefs.snap_camera) {
                (self.prefs.snap_objects, self.prefs.snap_camera) = snap;
                let _ = self.prefs.save();
            }
            ui.separator();
            if item(ui, "Settings", "") {
                self.show_settings = true;
            }
            if item(ui, "Help & shortcuts", "") {
                self.show_help = true;
            }
        });
        let rect = menu.response.rect;
        let gear = Rect::from_center_size(rect.left_center() + Vec2::new(17.0, 0.0), Vec2::splat(17.0));
        icons::paint(ui.painter(), Icon::Gear, gear, TEXT);
    }

    // -- Tray --------------------------------------------------------------

    pub(crate) fn tray_ui(&mut self, ui: &mut egui::Ui) {
        const TABS: [(TrayTab, Icon, &str); 6] = [
            (TrayTab::Backgrounds, Icon::Background, "Backgrounds"),
            (TrayTab::Characters, Icon::Character, "Characters"),
            (TrayTab::Props, Icon::Prop, "Props"),
            (TrayTab::Text, Icon::Text, "Text"),
            (TrayTab::Sounds, Icon::Sound, "Sounds"),
            (TrayTab::Effects, Icon::Effect, "Effects"),
        ];
        let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::hover());
        let width = bar.width() / TABS.len() as f32;
        for (i, (tab, icon, name)) in TABS.into_iter().enumerate() {
            let rect = Rect::from_min_size(
                bar.min + Vec2::new(i as f32 * width, 0.0),
                Vec2::new(width, bar.height()),
            );
            let response = ui
                .interact(rect, ui.id().with(("tray_tab", i)), Sense::click())
                .on_hover_text(name);
            let on = self.tray == tab;
            ui.painter()
                .rect_filled(rect, 0.0, if on { theme::PANEL } else { theme::PANEL_ALT });
            if on {
                let line = Rect::from_min_size(rect.min, Vec2::new(width, 3.0));
                ui.painter().rect_filled(line, 0.0, ACCENT);
            }
            let color = if on {
                ACCENT
            } else if response.hovered() {
                Color32::WHITE
            } else {
                Color32::from_rgb(172, 186, 218)
            };
            let spot = Rect::from_center_size(rect.center(), Vec2::splat(25.0));
            icons::paint(ui.painter(), icon, spot, color);
            if response.clicked() && !on {
                self.tray = tab;
                self.search.clear();
            }
        }
        match self.tray {
            TrayTab::Backgrounds => self.backgrounds_tray(ui),
            TrayTab::Characters => self.characters_tray(ui),
            TrayTab::Props => self.props_tray(ui),
            TrayTab::Text => self.text_tray(ui),
            TrayTab::Sounds => self.sounds_tray(ui),
            TrayTab::Effects => self.effects_tray(ui),
        }
    }

    /// The blue list of the open tab. Returns the open group and search text.
    fn tray_groups(&mut self, ui: &mut egui::Ui, names: &[&str]) -> (usize, String) {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        let tab = self.tray as usize;
        let current = self.tray_group[tab].min(names.len().saturating_sub(1));
        if let Some(i) = groups(ui, "tray", &mut self.search, &names, current) {
            self.tray_group[tab] = i;
        }
        (self.tray_group[tab].min(names.len().saturating_sub(1)), self.search.to_lowercase())
    }

    fn with_groups(
        &mut self,
        ui: &mut egui::Ui,
        names: &[&str],
        content: impl FnOnce(&mut Self, &mut egui::Ui, usize, &str),
    ) {
        // Both halves need the app, one after the other.
        let full = ui.available_rect_before_wrap();
        let side = 112.0;
        let mut state = (0, String::new());
        split(ui, side, |ui| state = self.tray_groups(ui, names), |_| ());
        let rest = full.with_min_x(full.left() + side);
        ui.scope_builder(UiBuilder::new().max_rect(rest.shrink(6.0)), |ui| {
            ui.set_clip_rect(rest.intersect(ui.clip_rect()));
            content(self, ui, state.0, &state.1);
        });
    }

    /// A picture grid that only touches the cells on screen.
    pub(crate) fn picture_grid(
        &mut self,
        ui: &mut egui::Ui,
        grid: Grid,
        names: &[String],
        mut menu: Option<&mut dyn FnMut(&mut egui::Ui, usize)>,
        mut thumb: impl FnMut(&mut Self, usize) -> Option<TextureHandle>,
    ) -> Option<Pick> {
        const GAP: f32 = 6.0;
        let width = ui.available_width() - 6.0;
        let columns = grid.columns.max((width / 190.0) as usize).max(1);
        let cell_w = (width - GAP * (columns - 1) as f32) / columns as f32;
        let label_h = if grid.labels { 16.0 } else { 0.0 };
        let cell_h = cell_w * grid.shape + label_h;
        let plus = usize::from(grid.plus.is_some());
        let count = names.len() + plus;
        let rows = count.div_ceil(columns);
        let height = (rows as f32 * (cell_h + GAP)).max(1.0);
        let (area, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let view = ui.clip_rect();
        let row_at = |y: f32| ((y - area.top()) / (cell_h + GAP)).max(0.0);
        let first = row_at(view.top()).floor() as usize;
        let last = row_at(view.bottom()).ceil() as usize;
        let mut pick = None;
        for slot in (first * columns)..(last * columns).min(count) {
            let min = area.min
                + Vec2::new(
                    (slot % columns) as f32 * (cell_w + GAP),
                    (slot / columns) as f32 * (cell_h + GAP),
                );
            let cell = Rect::from_min_size(min, Vec2::new(cell_w, cell_h));
            if slot < plus {
                let response = ui
                    .interact(cell, ui.id().with((grid.id, "plus")), Sense::click())
                    .on_hover_text(grid.plus.unwrap_or_default());
                ui.painter().rect_filled(cell, 3.0, theme::CARD);
                let fill = if response.hovered() { TEAL_LIGHT } else { TEAL };
                let radius = (cell.width().min(cell.height()) * 0.28).min(20.0);
                ui.painter().circle_filled(cell.center(), radius, fill);
                let mark = Rect::from_center_size(cell.center(), Vec2::splat(radius * 1.1));
                icons::paint(ui.painter(), Icon::Plus, mark, Color32::WHITE);
                if response.clicked() {
                    pick = Some(Pick::Plus);
                }
                continue;
            }
            let i = slot - plus;
            let name = &names[i];
            let response = ui.interact(
                cell,
                ui.id().with((grid.id, name, i)),
                Sense::click_and_drag(),
            );
            let hovered = response.hovered();
            let on = grid.current == Some(i);
            let fill = if hovered { theme::BACKDROP } else { theme::CARD };
            ui.painter().rect_filled(cell, 3.0, fill);
            let picture = Rect::from_min_max(cell.min, cell.max - Vec2::new(0.0, label_h));
            let texture = thumb(self, i);
            match &texture {
                Some(texture) => {
                    let size = texture.size_vec2();
                    let scale = (picture.width() / size.x).min(picture.height() / size.y);
                    let shown = Rect::from_center_size(picture.center(), size * scale);
                    let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
                    ui.painter().image(texture.id(), shown, uv, Color32::WHITE);
                }
                None if !grid.labels => {
                    ui.painter().text(
                        picture.center(),
                        Align2::CENTER_CENTER,
                        truncate(name, ((cell_w / 6.5) as usize).max(4)),
                        FontId::proportional(10.0),
                        MUTED,
                    );
                }
                None => {}
            }
            if grid.labels {
                ui.painter().text(
                    cell.center_bottom() - Vec2::new(0.0, 9.0),
                    Align2::CENTER_CENTER,
                    truncate(name, ((cell_w / 6.0) as usize).max(4)),
                    FontId::proportional(11.0),
                    if on { Color32::WHITE } else { TEXT },
                );
            }
            if on || hovered {
                let stroke = if on {
                    Stroke::new(2.0_f32, TEAL_LIGHT)
                } else {
                    Stroke::new(1.5_f32, ACCENT)
                };
                ui.painter().rect_stroke(cell, 3.0, stroke, StrokeKind::Inside);
            }
            if response.clicked() {
                pick = Some(Pick::Click(i));
            } else if response.drag_started() {
                pick = Some(Pick::Carry(i, texture));
            } else if hovered && pick.is_none() {
                pick = Some(Pick::Hover(i));
            }
            if let Some(menu) = menu.as_mut() {
                response.context_menu(|ui| menu(ui, i));
            }
            response.on_hover_text(name);
        }
        pick
    }

    /// Add a clicked item, or start carrying a dragged one.
    fn take(&mut self, pick: Option<Pick>, item: impl FnOnce(usize) -> TrayItem) {
        match pick {
            Some(Pick::Click(i)) => self.add_item(item(i), None),
            Some(Pick::Carry(i, picture)) => self.carried = Some((item(i), picture)),
            Some(Pick::Plus | Pick::Hover(_)) | None => {}
        }
    }

    fn backgrounds_tray(&mut self, ui: &mut egui::Ui) {
        let catalog = self.shelf.clone();
        egui::Frame::default().inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search…")
                    .desired_width(f32::INFINITY),
            );
            let query = self.search.to_lowercase();
            let entries: Vec<&AssetEntry> = catalog
                .composites
                .iter()
                .chain(catalog.backgrounds.iter())
                .filter(|b| matches(&b.name, &query))
                .collect();
            let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
            scroll(ui, "backgrounds", |ui| {
                if names.is_empty() {
                    theme::muted(ui, "No backgrounds match that search.");
                }
                let grid = Grid {
                    id: "bg",
                    columns: 2,
                    shape: 0.63,
                    labels: false,
                    current: None,
                    plus: None,
                };
                let pick = self.picture_grid(ui, grid, &names, None, |app, i| {
                    app.background_thumb(entries[i])
                });
                self.take(pick, |i| TrayItem::Background(entries[i].clone()));
            });
        });
    }

    pub(crate) fn background_thumb(&mut self, entry: &AssetEntry) -> Option<TextureHandle> {
        let (store, theme_id) = (&self.store, &self.catalog.id);
        // Another theme's are named `theme.id`.
        let (theme, id) = entry
            .id
            .split_once('.')
            .filter(|(t, rest)| rest.contains('.') && store.theme_dir(t).is_dir())
            .unwrap_or((theme_id.as_str(), entry.id.as_str()));
        self.thumbs.get(&format!("bg:{}", entry.id), || {
            entry
                .thumb
                .as_ref()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .or_else(|| store.background_preview(theme, id))
                .map(Source::Image)
                .or_else(|| {
                    store
                        .resolve_theme_asset(theme_id, AssetKind::Background, &entry.file)
                        .map(Source::Clip)
                })
        })
    }

    /// A character standing, acting, or only its face.
    pub(crate) fn pose_thumb(
        &mut self,
        look: &str,
        action: &str,
        facial: &str,
        shot: Shot,
        character: impl FnOnce() -> Character,
    ) -> Option<TextureHandle> {
        let (store, renderer) = (self.project_store(), &self.renderer);
        self.thumbs.get(&format!("pose:{look}:{action}:{facial}:{shot:?}"), || {
            let character = character();
            // Drawn in its own theme.
            let catalog = renderer.catalog_for(&character);
            let pose = Pose {
                character,
                action: action.into(),
                facial: facial.into(),
                shot,
            };
            Some(Source::Character(Box::new(pose), store, catalog))
        })
    }

    fn characters_tray(&mut self, ui: &mut egui::Ui) {
        enum Act {
            Edit(Character),
            Copy(Character),
            Keep(Character),
            Delete(Character),
        }
        let names = ["My characters", "Stock characters", "This video"];
        self.with_groups(ui, &names, |app, ui, group, query| {
            let catalog = app.shelf.clone();
            let mut act = None;
            let portrait = |id, plus| Grid {
                id,
                columns: 3,
                shape: 1.28,
                labels: true,
                current: None,
                plus,
            };
            scroll(ui, "characters", |ui| {
                let all = !query.is_empty();
                if group == 0 || all {
                    let mine: Vec<Character> = app
                        .library
                        .of_theme(&catalog.id)
                        .filter(|c| matches(&c.name, query))
                        .cloned()
                        .collect();
                    let names: Vec<String> = mine.iter().map(|c| c.name.clone()).collect();
                    let mut menu = |ui: &mut egui::Ui, i: usize| {
                        if ui.button("Edit in Character Creator").clicked() {
                            act = Some(Act::Edit(mine[i].clone()));
                            ui.close_menu();
                        }
                        if ui.button("Make a copy").clicked() {
                            act = Some(Act::Copy(mine[i].clone()));
                            ui.close_menu();
                        }
                        if ui.button("Delete from My characters").clicked() {
                            act = Some(Act::Delete(mine[i].clone()));
                            ui.close_menu();
                        }
                    };
                    let plus = (!all).then_some("Create a character");
                    let grid = portrait("mine", plus);
                    let pick = app.picture_grid(ui, grid, &names, Some(&mut menu), |app, i| {
                        app.pose_thumb(&look(&mine[i]), "", "", Shot::Whole, || mine[i].clone())
                    });
                    if matches!(pick, Some(Pick::Plus)) {
                        app.new_character();
                    }
                    app.take(pick, |i| TrayItem::Character(Box::new(mine[i].clone())));
                    if !all {
                        ui.add_space(6.0);
                        theme::muted(
                            ui,
                            if mine.is_empty() {
                                "Characters you save in the Character Creator appear here, in every video."
                            } else {
                                "These are there in every video. Right-click one to edit, copy or delete it."
                            },
                        );
                    }
                }
                if group == 1 || all {
                    let ready: Vec<_> = catalog.prebuilt.iter().filter(|p| matches(&p.name, query)).collect();
                    let shapes: Vec<_> = catalog.bodyshapes.iter().filter(|b| matches(&b.name, query)).collect();
                    let names: Vec<String> = ready
                        .iter()
                        .map(|p| p.name.clone())
                        .chain(shapes.iter().map(|b| b.name.clone()))
                        .collect();
                    let make = |i: usize| match ready.get(i) {
                        Some(p) => Character::from_prebuilt(&catalog, p, new_id("char"), p.name.clone()),
                        None => {
                            let b = shapes[i - ready.len()];
                            Character::from_bodyshape(&catalog, b, new_id("char"), b.name.clone())
                        }
                    };
                    let key = |i: usize| match ready.get(i) {
                        Some(p) => format!("ready:{}:{}", catalog.id, p.id),
                        None => format!("shape:{}:{}", catalog.id, shapes[i - ready.len()].id),
                    };
                    let grid = portrait("stock", None);
                    let pick = app.picture_grid(ui, grid, &names, None, |app, i| {
                        app.pose_thumb(&key(i), "", "", Shot::Whole, || make(i))
                    });
                    app.take(pick, |i| TrayItem::Character(Box::new(make(i))));
                }
                if group == 2 || all {
                    let cast: Vec<Character> = app
                        .project
                        .cast
                        .iter()
                        .filter(|c| matches(&c.name, query))
                        .cloned()
                        .collect();
                    let names: Vec<String> = cast.iter().map(|c| c.name.clone()).collect();
                    let mut menu = |ui: &mut egui::Ui, i: usize| {
                        if ui.button("Keep in My characters").clicked() {
                            act = Some(Act::Keep(cast[i].clone()));
                            ui.close_menu();
                        }
                        if ui.button("Edit in Character Creator").clicked() {
                            act = Some(Act::Edit(cast[i].clone()));
                            ui.close_menu();
                        }
                    };
                    let grid = portrait("cast", None);
                    let pick = app.picture_grid(ui, grid, &names, Some(&mut menu), |app, i| {
                        app.pose_thumb(&look(&cast[i]), "", "", Shot::Whole, || cast[i].clone())
                    });
                    app.take(pick, |i| TrayItem::Character(Box::new(cast[i].clone())));
                    if !all {
                        ui.add_space(6.0);
                        theme::muted(ui, "Right-click a character to keep it for your other videos.");
                    }
                }
            });
            match act {
                Some(Act::Edit(c)) => app.edit_character(c),
                Some(Act::Copy(mut c)) => {
                    c.id = new_id("char");
                    c.name.push_str(" copy");
                    app.keep_character(&c);
                }
                Some(Act::Keep(c)) => app.keep_character(&c),
                Some(Act::Delete(c)) => app.forget = Some(c),
                None => {}
            }
        });
    }

    /// Whether an item has a picture. Some classic effects were pure Flash code.
    pub(crate) fn has_artwork(&self, entry: &AssetEntry, kind: AssetKind) -> bool {
        let found = self
            .store
            .resolve_theme_asset(&self.catalog.id, kind, &entry.file);
        found.is_some_and(|p| p.extension().is_some_and(|e| e == "swf"))
    }

    pub(crate) fn clip_thumb(&mut self, entry: &AssetEntry, kind: AssetKind) -> Option<TextureHandle> {
        let (store, theme_id) = (&self.store, &self.catalog.id);
        self.thumbs.get(&format!("{kind:?}:{}", entry.id), || {
            store
                .resolve_theme_asset(theme_id, kind, &entry.file)
                .map(Source::Clip)
        })
    }

    fn props_tray(&mut self, ui: &mut egui::Ui) {
        let names = ["Handheld", "Wearable", "Others"];
        self.with_groups(ui, &names, |app, ui, group, query| {
            let catalog = app.shelf.clone();
            let is = |p: &AssetEntry, tag: &str| p.tags.iter().any(|t| t == tag);
            let entries: Vec<&AssetEntry> = catalog
                .props
                .iter()
                .filter(|p| match (query, group) {
                    ("", 0) => is(p, "holdable"),
                    ("", 1) => is(p, "wearable"),
                    ("", _) => p.tags.is_empty(),
                    _ => matches(&p.name, query),
                })
                .collect();
            let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
            scroll(ui, "props", |ui| {
                if names.is_empty() {
                    theme::muted(ui, "This theme has nothing here.");
                } else if query.is_empty() && group == 0 {
                    theme::muted(ui, "Drop one on a character to put it in their hand.");
                } else if query.is_empty() && group == 1 {
                    theme::muted(ui, "Drop one on a character to put it on their head.");
                }
                let pick = app.picture_grid(ui, squares("prop"), &names, None, |app, i| {
                    app.clip_thumb(entries[i], AssetKind::Prop)
                });
                app.take(pick, |i| TrayItem::Prop(entries[i].clone()));
            });
        });
    }

    fn text_tray(&mut self, ui: &mut egui::Ui) {
        egui::Frame::default().inner_margin(egui::Margin::same(6)).show(ui, |ui| {
            let names: Vec<String> = BUBBLES.iter().map(|k| bubble_kind_name(*k).into()).collect();
            let grid = Grid {
                id: "bubble",
                columns: 2,
                shape: 0.7,
                labels: true,
                current: None,
                plus: None,
            };
            let pick = self.picture_grid(ui, grid, &names, None, |app, i| app.bubble_thumb(BUBBLES[i]));
            self.take(pick, |i| TrayItem::Bubble(BUBBLES[i]));
            theme::muted(ui, "A bubble appears at the playhead. Select it to change the words.");
        });
    }

    fn bubble_thumb(&mut self, kind: BubbleKind) -> Option<TextureHandle> {
        let (store, catalog) = (&self.store, &self.catalog);
        self.thumbs.get(&format!("bubble:{kind:?}"), || {
            let bubble = Bubble {
                kind,
                text: "Abc".into(),
                x: 30.0,
                y: 24.0,
                w: 160.0,
                h: 72.0,
                font_size: 26.0,
                tail_y: 26.0,
                ..Default::default()
            };
            let scene = Scene {
                bubbles: vec![bubble],
                background: Some(zapper_core::SceneBackground {
                    color: Some(theme::BACKDROP_HEX.into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let project = Project {
                theme_id: catalog.id.clone(),
                width: 220,
                height: 140,
                scenes: vec![scene],
                ..Default::default()
            };
            Some(Source::Moment(Box::new(project), 0.0, store.clone(), catalog.clone()))
        })
    }

    fn sounds_tray(&mut self, ui: &mut egui::Ui) {
        let names = ["Music", "Effects", "Your library"];
        self.with_groups(ui, &names, |app, ui, group, query| {
            if group == 2 && query.is_empty() {
                app.own_sounds(ui);
                return;
            }
            let catalog = app.shelf.clone();
            let entries: Vec<&AssetEntry> = catalog
                .sounds
                .iter()
                .filter(|s| match query {
                    "" => (s.subtype == "soundeffect") == (group == 1),
                    _ => matches(&s.name, query),
                })
                .collect();
            if entries.is_empty() {
                theme::muted(ui, "No sounds here.");
            }
            egui::ScrollArea::vertical()
                .id_salt(("sounds", group))
                .auto_shrink([false, false])
                .show_rows(ui, 30.0, entries.len(), |ui, rows| {
                    for entry in &entries[rows] {
                        let seconds = entry.duration_ms.map(|d| d as f32 / 1000.0);
                        let response = app.sound_row(ui, &entry.id, &entry.name, seconds, |app| {
                            zapper_audio::AudioMixer::resolve_sound(&app.store, &app.catalog, &entry.id, None)
                        });
                        if response.clicked() {
                            app.add_item(TrayItem::Sound((*entry).clone()), None);
                        } else if response.drag_started() {
                            app.carried = Some((TrayItem::Sound((*entry).clone()), None));
                        }
                    }
                });
        });
    }

    /// One sound with a button to hear it. Returns the response of the rest.
    pub(crate) fn sound_row(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        name: &str,
        seconds: Option<f32>,
        file: impl FnOnce(&Self) -> Option<PathBuf>,
    ) -> egui::Response {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
        let (listen, body) = rect.split_left_right_at_x(rect.left() + 28.0);
        let response = ui.interact(body, ui.id().with(("sound", key)), Sense::click_and_drag());
        let play = ui.interact(listen, ui.id().with(("listen", key)), Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(body, 3.0, theme::CARD);
        }
        let on = self.audition.is_playing(key);
        let color = if play.hovered() { TEAL_LIGHT } else { TEAL };
        ui.painter().circle_filled(listen.center(), 10.0, color);
        let spot = Rect::from_center_size(listen.center(), Vec2::splat(11.0));
        icons::paint(ui.painter(), if on { Icon::Pause } else { Icon::Play }, spot, Color32::WHITE);
        if play.on_hover_text(if on { "Stop" } else { "Listen" }).clicked() {
            if on {
                self.audition.stop();
            } else if let Some(path) = file(self) {
                self.audition.play_file(key, path, 1.0, ui.ctx());
            } else {
                self.set_status(format!("The file for {name} is missing."));
            }
        }
        ui.painter().text(
            body.left_center() + Vec2::new(6.0, 0.0),
            Align2::LEFT_CENTER,
            truncate(name, (((body.width() - 50.0) / 6.6) as usize).max(6)),
            FontId::proportional(12.5),
            TEXT,
        );
        if let Some(s) = seconds {
            ui.painter().text(
                body.right_center() - Vec2::new(6.0, 0.0),
                Align2::RIGHT_CENTER,
                clock(s),
                FontId::proportional(11.0),
                MUTED,
            );
        }
        response.on_hover_text(name)
    }

    fn own_sounds(&mut self, ui: &mut egui::Ui) {
        if ui.add(theme::teal_button("UPLOAD SOUND…")).clicked() {
            self.voice.pick_file(PickFor::Sound);
        }
        let files = self.voice.library("sounds");
        if files.is_empty() {
            theme::muted(ui, "Your own music and sounds. They are there in every video.");
        }
        scroll(ui, "own_sounds", |ui| {
            for (path, seconds) in files {
                let key = path.display().to_string();
                let name = crate::voice::file_title(&path);
                let response = self.sound_row(ui, &key, &name, seconds, |_| Some(path.clone()));
                if response.clicked() {
                    self.add_item(TrayItem::OwnSound(path), None);
                } else if response.drag_started() {
                    self.carried = Some((TrayItem::OwnSound(path), None));
                }
            }
        });
    }

    fn effects_tray(&mut self, ui: &mut egui::Ui) {
        let names = ["Screen", "Camera", "Overlays"];
        self.with_groups(ui, &names, |app, ui, group, query| {
            if group == 1 && query.is_empty() {
                app.camera_tray(ui);
                return;
            }
            let catalog = app.shelf.clone();
            let entries: Vec<&AssetEntry> = catalog
                .effects
                .iter()
                .filter(|e| {
                    let scripted = ScriptedEffect::from_id(&e.id).is_some();
                    let wanted = match query {
                        "" => scripted == (group == 0),
                        _ => matches(effect_name(e), query),
                    };
                    wanted && (scripted || app.has_artwork(e, AssetKind::Effect))
                })
                .collect();
            let names: Vec<String> = entries.iter().map(|e| effect_name(e).to_string()).collect();
            scroll(ui, "effects", |ui| {
                let grid = Grid {
                    columns: 2,
                    shape: 0.66,
                    labels: true,
                    ..squares("effect")
                };
                let pick = app.picture_grid(ui, grid, &names, None, |app, i| {
                    match ScriptedEffect::from_id(&entries[i].id) {
                        Some(effect) => app.scripted_thumb(effect),
                        None => app.clip_thumb(entries[i], AssetKind::Effect),
                    }
                });
                app.take(pick, |i| TrayItem::Effect(entries[i].clone()));
            });
        });
    }

    /// What an effect does to the theme's own default scene.
    fn scripted_thumb(&mut self, effect: ScriptedEffect) -> Option<TextureHandle> {
        let (store, catalog) = (&self.store, &self.catalog);
        self.thumbs.get(&format!("scripted:{}", effect.id()), || {
            let mut project = crate::app::new_project(catalog);
            let scene = &mut project.scenes[0];
            let at = match effect {
                ScriptedEffect::FadeIn => 0.4,
                ScriptedEffect::FadeOut => 0.6,
                _ => 1.2,
            };
            scene.duration = 4.0;
            scene.effects.push(EffectObject {
                asset_id: effect.id().into(),
                duration: if matches!(effect, ScriptedEffect::FadeIn | ScriptedEffect::FadeOut) {
                    1.0
                } else {
                    0.0
                },
                ..blank_effect()
            });
            Some(Source::Moment(Box::new(project), at, store.clone(), catalog.clone()))
        })
    }

    fn camera_tray(&mut self, ui: &mut egui::Ui) {
        for (kind, name, tip) in [
            (CameraMove::Zoom, "Zoom", "Moves in from the whole scene to a part of it"),
            (CameraMove::Cut, "Cut", "Shows only a part of the scene"),
            (CameraMove::Pan, "Pan", "Slides from one side to the other"),
        ] {
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::click());
            let fill = if response.hovered() { theme::BACKDROP } else { theme::CARD };
            ui.painter().rect_filled(rect, 3.0, fill);
            let spot = Rect::from_center_size(rect.left_center() + Vec2::new(26.0, 0.0), Vec2::splat(26.0));
            icons::paint(ui.painter(), Icon::Film, spot, TEAL_LIGHT);
            ui.painter().text(
                rect.left_center() + Vec2::new(52.0, 0.0),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(15.0),
                TEXT,
            );
            if response.on_hover_text(tip).clicked() {
                self.add_camera_move(kind);
            }
        }
        ui.add_space(6.0);
        theme::muted(ui, "Drag the camera's frame on the stage to choose what it films.");
    }

    // -- Carrying a picture to the stage -----------------------------------

    pub(crate) fn carry(&mut self, ctx: &egui::Context) {
        let Some((item, picture)) = &self.carried else {
            return;
        };
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        if ctx.input(|i| i.pointer.any_down()) {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("carried"),
            ));
            if let Some(pos) = pointer {
                match picture {
                    Some(texture) => {
                        let size = texture.size_vec2() * (90.0 / texture.size_vec2().max_elem());
                        painter.image(
                            texture.id(),
                            Rect::from_center_size(pos, size),
                            Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            Color32::from_white_alpha(210),
                        );
                    }
                    None => {
                        let spot = Rect::from_center_size(pos, Vec2::splat(28.0));
                        painter.rect_filled(spot.expand(6.0), CornerRadius::same(4), TEAL);
                        icons::paint(&painter, Icon::Sound, spot, Color32::WHITE);
                    }
                }
            }
            ctx.request_repaint();
            return;
        }
        let item = item.clone();
        self.carried = None;
        let Some(pos) = pointer else { return };
        let is_sound = matches!(item, TrayItem::Sound(_) | TrayItem::OwnSound(_));
        if let Some(time) = self.timeline_time_at(pos).filter(|_| is_sound) {
            self.add_item(item, None);
            if let Selection::Sound(id) = self.selected.clone() {
                crate::edit::move_sound(&mut self.project, &id, time);
            }
        } else if self.stage_area.contains(pos) {
            let at = self.stage_point(pos);
            self.add_item(item, Some(at));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CameraMove {
    Zoom,
    Cut,
    Pan,
}

/// The classic name of a scripted effect, or the catalog's.
pub(crate) fn effect_name(entry: &AssetEntry) -> &str {
    ScriptedEffect::from_id(&entry.id).map_or(entry.name.as_str(), |e| e.name())
}

pub(crate) fn blank_effect() -> EffectObject {
    EffectObject {
        id: new_id("effect"),
        asset_id: String::new(),
        name: String::new(),
        x: 0.0,
        y: 0.0,
        scale: 1.0,
        rotation: 0.0,
        opacity: 1.0,
        layer: 0,
        start: 0.0,
        duration: 0.0,
        hidden: false,
        locked: false,
        inside_camera: false,
    }
}

/// Identifies how a character looks, so an edited one gets new pictures.
pub(crate) fn look(character: &Character) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    serde_json::to_string(character).unwrap_or_default().hash(&mut h);
    format!("{:016x}", h.finish())
}

fn squares(id: &str) -> Grid<'_> {
    Grid {
        id,
        columns: 3,
        shape: 1.0,
        labels: false,
        current: None,
        plus: None,
    }
}

fn matches(name: &str, query: &str) -> bool {
    query.is_empty() || name.to_lowercase().contains(query)
}

pub(crate) fn scroll(ui: &mut egui::Ui, id: &str, content: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, content);
}

/// Minutes and seconds, the way the sound list shows lengths.
pub(crate) fn clock(seconds: f32) -> String {
    let s = seconds.round().max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}
