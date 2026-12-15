//! Windows over the editor: the preview player, opening, exporting, settings,
//! help and questions.

use std::path::PathBuf;

use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Vec2};
use zapper_assets::catalog::CatalogCache;
use zapper_assets::store::AssetStore;
use zapper_core::format_time;

use crate::app::{fit_size, projects_dir, Pending, ZapperApp};
use crate::icons::{self, Icon};
use crate::theme::{self, slider, CYAN, DANGER, MUTED, NAVY, TEAL_LIGHT};

impl ZapperApp {
    pub(crate) fn modals(&mut self, ctx: &egui::Context) {
        self.preview_window(ctx);
        self.forget_modal(ctx);
        self.open_modal(ctx);
        self.export_modal(ctx);
        self.help_modal(ctx);
        self.settings_modal(ctx);

        if let Some(action) = self.pending.clone() {
            self.unsaved_modal(ctx, action);
        }
        if !self.import_notes.is_empty() {
            let mut open = true;
            egui::Window::new("Import notes")
                .open(&mut open)
                .collapsible(false)
                .default_width(460.0)
                .show(ctx, |ui| {
                    ui.label("The movie was imported. A few things could not be carried over:");
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for note in &self.import_notes {
                            theme::muted(ui, format!("• {note}"));
                        }
                    });
                });
            if !open {
                self.import_notes.clear();
            }
        }
        if let Some(path) = self.import_ui.window(ctx) {
            self.request(Pending::Import(path), ctx);
        }

        if let Some(err) = self.startup_error.clone() {
            egui::Window::new("Asset store not found")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(RichText::new(&err).color(DANGER));
                    ui.add_space(6.0);
                    ui.label("Set ZAPPER_ASSETS to the Wrapper: Offline store folder.");
                    ui.label("Example:");
                    ui.code("/path/to/wrapper-offline/resources/static/store/<id>");
                    ui.add_space(6.0);
                    if ui.button("Retry").clicked() {
                        if let Ok(store) = AssetStore::require_default() {
                            self.startup_error = None;
                            self.store = store.clone();
                            self.catalogs = CatalogCache::new(store);
                            if let Some(s) = self.catalogs.summaries().first() {
                                let id = s.id.clone();
                                self.load_theme(&id);
                            }
                        }
                    }
                });
        }
    }

    fn unsaved_modal(&mut self, ctx: &egui::Context, action: Pending) {
        egui::Window::new("Save your changes?")
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!(
                    "\"{}\" has changes that are not saved yet.",
                    self.project.title
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::accent_button("Save and continue")).clicked()
                        && self.save_project()
                    {
                        self.pending = None;
                        self.run_pending(action.clone(), ctx);
                    }
                    if ui.button("Don't save").clicked() {
                        self.pending = None;
                        self.run_pending(action.clone(), ctx);
                    }
                    if ui.button("Cancel").clicked() {
                        self.pending = None;
                    }
                });
            });
    }

    fn open_modal(&mut self, ctx: &egui::Context) {
        if !self.show_open {
            return;
        }
        let mut open = true;
        let mut chosen: Option<PathBuf> = None;
        egui::Window::new("Open project")
            .open(&mut open)
            .default_width(460.0)
            .collapsible(false)
            .show(ctx, |ui| {
                let dir = projects_dir();
                let mut files = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        let path = e.path();
                        if path.extension().map(|x| x == "json").unwrap_or(false) {
                            files.push(path);
                        }
                    }
                }
                files.sort_by_key(|p| {
                    std::fs::metadata(p)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(u64::MAX)
                });
                if files.is_empty() {
                    theme::muted(ui, "No saved projects yet. Press SAVE to make one.");
                }
                for path in files {
                    let label = path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if ui
                        .add_sized([ui.available_width(), 28.0], egui::Button::new(label))
                        .clicked()
                    {
                        chosen = Some(path);
                    }
                }
            });
        if let Some(path) = chosen {
            self.show_open = false;
            self.request(Pending::Open(path), ctx);
            return;
        }
        if !open {
            self.show_open = false;
        }
    }

    fn export_modal(&mut self, ctx: &egui::Context) {
        if !self.show_export {
            return;
        }
        let mut open = true;
        egui::Window::new("Export video")
            .open(&mut open)
            .default_width(430.0)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(RichText::new("MP4 · H.264 + AAC").color(MUTED).size(12.0));
                ui.add_space(6.0);
                if !self.export_ui.running {
                    ui.horizontal(|ui| {
                        for (label, height) in [("1080p", 1080), ("720p", 720), ("Classic", 360)] {
                            if ui
                                .selectable_label(self.export_ui.height == height, label)
                                .clicked()
                            {
                                self.set_export_height(height);
                            }
                        }
                    });
                    egui::Grid::new("export_grid")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Width");
                            ui.add(egui::DragValue::new(&mut self.export_ui.width).range(64..=3840).clamp_existing_to_range(false));
                            ui.end_row();
                            ui.label("Height");
                            ui.add(egui::DragValue::new(&mut self.export_ui.height).range(64..=2160).clamp_existing_to_range(false));
                            ui.end_row();
                            ui.label("FPS");
                            ui.add(egui::DragValue::new(&mut self.export_ui.fps).range(1..=60).clamp_existing_to_range(false));
                            ui.end_row();
                            ui.label("Quality");
                            ui.add(slider(&mut self.export_ui.crf, 12..=32).text("CRF"));
                            ui.end_row();
                            ui.label("Preset");
                            egui::ComboBox::from_id_salt("x264_preset")
                                .selected_text(&self.export_ui.preset)
                                .show_ui(ui, |ui| {
                                    for p in [
                                        "ultrafast", "superfast", "veryfast", "faster", "fast",
                                        "medium", "slow", "slower",
                                    ] {
                                        if ui
                                            .selectable_label(self.export_ui.preset == p, p)
                                            .clicked()
                                        {
                                            self.export_ui.preset = p.into();
                                        }
                                    }
                                });
                            ui.end_row();
                        });
                    ui.checkbox(&mut self.export_ui.include_audio, "Include audio track");
                    ui.horizontal(|ui| {
                        ui.label("File");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.export_ui.path)
                                .desired_width(300.0),
                        );
                    });
                    ui.add_space(8.0);
                    if ui.add(theme::accent_button("Start export")).clicked() {
                        self.start_export();
                    }
                } else {
                    ui.label("Rendering frames…");
                    ui.add(
                        egui::ProgressBar::new(self.export_ui.progress)
                            .show_percentage()
                            .desired_width(380.0),
                    );
                    theme::muted(
                        ui,
                        "Zapper is piping RGBA frames into FFmpeg. This stays offline.",
                    );
                }
                if let Some(result) = &self.export_ui.result {
                    ui.add_space(6.0);
                    match result {
                        Ok(path) => {
                            ui.label(RichText::new(format!("Exported {path}")).color(CYAN));
                        }
                        Err(e) => {
                            ui.label(RichText::new(e).color(DANGER));
                        }
                    }
                }
            });
        if !open {
            self.show_export = false;
        }
    }

    fn help_modal(&mut self, ctx: &egui::Context) {
        if !self.show_help {
            return;
        }
        let mut open = true;
        egui::Window::new("Zapper help")
            .open(&mut open)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.label(RichText::new("A Flash-free GoAnimate studio").strong());
                ui.add_space(4.0);
                ui.label(
                    "Zapper imports classic Wrapper: Offline assets, rebuilds characters and \
                     scenes with its own Rust engine, and exports with FFmpeg.",
                );
                ui.add_space(8.0);
                theme::section(ui, "Shortcuts");
                egui::Grid::new("help_shortcuts")
                    .num_columns(2)
                    .show(ui, |ui| {
                        for (keys, what) in [
                            ("Space", "Play / pause"),
                            ("Ctrl+S / Ctrl+O", "Save / open a project"),
                            ("Ctrl+I", "Import a classic movie ZIP"),
                            ("Ctrl+Z / Ctrl+Y", "Undo / redo"),
                            ("Ctrl+C / X / V", "Copy, cut, paste"),
                            ("Arrow keys", "Nudge the selected object (Shift for bigger steps)"),
                            ("Delete", "Remove the selected object"),
                            ("K", "Keyframe: keep how the selected object looks now"),
                            ("L", "Show or hide the Layers window"),
                            ("Esc", "Deselect, back to the tray"),
                            ("Ctrl+wheel", "Zoom the stage"),
                            ("Ctrl + drag", "Move an object without snapping"),
                            ("Shift + scene end", "Make a scene shorter than what is in it"),
                            ("Shift + corner", "Resize freely"),
                            ("Shift + turn", "Turn in steps of 15°"),
                        ] {
                            ui.label(keys);
                            ui.label(what);
                            ui.end_row();
                        }
                    });
                ui.add_space(8.0);
                theme::section(ui, "Making a video");
                ui.label("1. Click a background, then characters and props, or drag them in.");
                ui.label("2. Click a character for its actions, voice and entrances.");
                ui.label("3. ADD SCENE goes on from where this one ends.");
                ui.label("4. Add music and bubbles; drag their bars on the timeline.");
                ui.label("5. PREVIEW, then EXPORT an MP4.");
                ui.add_space(8.0);
                ui.label(
                    RichText::new("No Adobe Flash, Flash Player, ActionScript or Ruffle is used.")
                        .color(CYAN)
                        .size(12.0),
                );
            });
        if !open {
            self.show_help = false;
        }
    }

    fn settings_modal(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        egui::Window::new("Settings")
            .open(&mut open)
            .default_width(420.0)
            .default_height(620.0)
            .vscroll(true)
            .max_height(ctx.screen_rect().height() - 110.0)
            .show(ctx, |ui| {
                theme::section(ui, "Eye comfort");
                let mut changed = ui
                    .add(
                        slider(&mut self.prefs.stage_brightness, 0.4..=1.0)
                            .text("Preview brightness"),
                    )
                    .changed();
                theme::muted(
                    ui,
                    "Dims bright scenes while you work. Exported videos keep their real colours.",
                );
                let size = ui.add(
                    slider(&mut self.prefs.ui_scale, 0.8..=1.6)
                        .step_by(0.1)
                        .text("Interface size"),
                );
                // Resizing mid-drag would move the slider from under the pointer.
                if size.drag_stopped() || (size.changed() && !size.dragged()) {
                    ctx.set_zoom_factor(self.prefs.ui_scale);
                    changed = true;
                }
                theme::section(ui, "Voices");
                let voices = ui.checkbox(&mut self.prefs.original_voices, "Use the original online voices");
                if voices.changed() {
                    zapper_audio::online::allow(self.prefs.original_voices && !cfg!(test));
                    self.soundtrack.remix();
                    changed = true;
                }
                theme::muted(
                    ui,
                    "Sends the words of such lines to the voice's website the first time. When it cannot be reached, or with this switched off, espeak-ng speaks instead.",
                );
                egui::CollapsingHeader::new("Your own voice accounts").show(ui, |ui| self.voice_accounts(ui));
                theme::section(ui, "Editing");
                changed |= ui
                    .checkbox(&mut self.prefs.live_backdrops, "Animate backgrounds while editing")
                    .changed();
                if changed {
                    if let Err(e) = self.prefs.save() {
                        self.set_status(format!("Could not save settings: {e}"));
                    }
                }
                theme::section(ui, "Asset store");
                ui.label(self.store.root().display().to_string());
                ui.horizontal(|ui| {
                    if ui.button("Clear render caches").clicked() {
                        self.renderer.clear_caches();
                        self.thumbs.clear();
                        self.stage_dirty = true;
                    }
                    if ui.button("Clear audio cache").clicked() {
                        let dir = AssetStore::cache_dir().join("audio");
                        let _ = std::fs::remove_dir_all(&dir);
                    }
                });
                theme::section(ui, "About");
                let size = self.logo.size_vec2();
                ui.add(egui::Image::new((self.logo.id(), size * (180.0 / size.x))));
                ui.label(format!(
                    "{} characters in your library: {}",
                    self.library.len(),
                    self.library.dir().display()
                ));
                ui.label("Zapper 0.1 · Rust + egui + tiny-skia");
                ui.label(format!(
                    "{} themes found · {} cast · {} scenes",
                    self.catalogs.summaries().len(),
                    self.project.cast.len(),
                    self.project.scenes.len()
                ));
            });
        if !open {
            self.show_settings = false;
        }
    }

    /// The classic "Preview Video" player.
    fn preview_window(&mut self, ctx: &egui::Context) {
        if !self.preview_open {
            return;
        }
        let window = ctx.screen_rect();
        egui::Area::new(egui::Id::new("preview"))
            .order(egui::Order::Middle)
            .fixed_pos(window.min)
            .show(ctx, |ui| {
                // Covers the editor, so nothing behind it can be clicked.
                let (all, _) = ui.allocate_exact_size(window.size(), Sense::click_and_drag());
                ui.painter().rect_filled(all, 0.0, Color32::from_black_alpha(190));
                let (w, h) = self.stage_size();
                let bars = 44.0 + 44.0 + 58.0;
                let room = all.size() * 0.86 - Vec2::new(0.0, bars);
                let picture = fit_size(room, w / h);
                let card = Rect::from_center_size(all.center(), picture + Vec2::new(0.0, bars));
                ui.painter().rect_filled(card.expand(1.0), 4.0, theme::PANEL);
                let title = card.with_max_y(card.top() + 44.0);
                ui.painter().rect_filled(title, 4.0, NAVY);
                ui.painter().text(
                    title.left_center() + Vec2::new(16.0, 0.0),
                    Align2::LEFT_CENTER,
                    "Preview Video",
                    FontId::proportional(17.0),
                    Color32::WHITE,
                );
                let shown = Rect::from_min_size(title.left_bottom(), picture);
                self.set_stage_pixels(picture * ctx.pixels_per_point());
                ui.painter().rect_filled(shown, 0.0, Color32::BLACK);
                if let Some(texture) = self.stage_texture.as_ref().filter(|_| self.stage_margin == 0.0) {
                    let light = Color32::from_gray((self.prefs.stage_brightness * 255.0) as u8);
                    let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
                    ui.painter().image(texture.id(), shown, uv, light);
                }
                if ui.interact(shown, ui.id().with("picture"), Sense::click()).clicked() {
                    self.playing = !self.playing;
                }
                if self.playing && self.play_clock.is_none() {
                    let text = "Preparing sound…";
                    ui.painter().text(shown.center(), Align2::CENTER_CENTER, text, FontId::proportional(16.0), Color32::WHITE);
                }

                let controls = Rect::from_min_size(shown.left_bottom(), Vec2::new(picture.x, 44.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(controls.shrink2(Vec2::new(10.0, 4.0))), |ui| {
                    ui.horizontal_centered(|ui| self.player_controls(ui));
                });
                let foot = Rect::from_min_max(controls.left_bottom(), card.max).shrink2(Vec2::new(14.0, 8.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
                    ui.horizontal_centered(|ui| {
                        if ui.add(theme::teal_button("BACK TO EDITING")).clicked() {
                            self.close_preview();
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(theme::accent_button("SAVE NOW")).clicked() {
                                self.save_project();
                            }
                            theme::muted(ui, &self.status);
                        });
                    });
                });
            });
    }

    fn player_controls(&mut self, ui: &mut egui::Ui) {
        let icon = if self.playing { Icon::Pause } else { Icon::Play };
        if icons::button(ui, icon, true, "Play or pause (Space)").clicked() {
            self.playing = !self.playing;
        }
        let total = self.duration();
        let width = (ui.available_width() - 170.0).max(60.0);
        let (bar, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click_and_drag());
        let line = Rect::from_center_size(bar.center(), Vec2::new(bar.width(), 5.0));
        let done = (self.time / total).clamp(0.0, 1.0);
        ui.painter().rect_filled(line, 2.0, theme::CARD);
        let played = line.with_max_x(line.left() + line.width() * done);
        ui.painter().rect_filled(played, 2.0, TEAL_LIGHT);
        ui.painter().circle_filled(egui::pos2(played.right(), line.center().y), 7.0, Color32::WHITE);
        if response.clicked() || response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.seek_movie((pos.x - bar.left()) / bar.width() * total);
            }
        }
        ui.label(
            RichText::new(format!("{} / {}", format_time(self.time), format_time(total)))
                .monospace()
                .size(12.0)
                .color(MUTED),
        );
        let sound = if self.prefs.muted { Icon::Muted } else { Icon::Volume };
        if icons::button(ui, sound, true, "Sound on or off").clicked() {
            self.prefs.muted = !self.prefs.muted;
            let _ = self.prefs.save();
            self.seek(self.time);
        }
    }

    /// Deleting from the library cannot be undone, so ask first.
    fn forget_modal(&mut self, ctx: &egui::Context) {
        let Some(character) = self.forget.clone() else {
            return;
        };
        egui::Window::new("Delete this character?")
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!("\"{}\" will be gone from My characters.", character.name));
                theme::muted(ui, "Videos that already use this character keep it.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::accent_button("Delete")).clicked() {
                        let done = self.library.remove(&character.id);
                        self.forget = None;
                        self.set_status(match done {
                            Ok(()) => format!("Deleted {}.", character.name),
                            Err(e) => format!("{} could not be deleted: {e}", character.name),
                        });
                    }
                    if ui.button("Cancel").clicked() {
                        self.forget = None;
                    }
                });
            });
    }
}
