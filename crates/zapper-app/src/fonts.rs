//! Choosing the font of a bubble. Every font is shown in itself, drawn the same
//! way as on the stage.

use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Vec2};
use zapper_assets::fonts::{families, families_if_known, split_id, Home};
use zapper_assets::store::AssetStore;
use zapper_core::Bubble;
use zapper_render::fonts::{self as drawn, PLAIN_NAME};

use crate::app::{Selection, ZapperApp};
use crate::browser::FileBrowser;
use crate::theme::{self, MUTED, TEXT, TRAY_ON};

const ROW: f32 = 26.0;
const WIDTH: f32 = 230.0;
/// Names are drawn larger than shown, to stay sharp on fine screens.
const SHARPNESS: f32 = 2.0;
/// Names drawn in one go. The rest follows in the next frames, so a long list
/// never makes the editor wait for hundreds of files.
const AT_ONCE: usize = 6;

/// Where to look for more fonts than the list has.
#[derive(Clone, Copy, PartialEq)]
enum More {
    Installed,
    File,
}

pub struct FontUi {
    /// Names of fonts in themselves; `None` if a font cannot write its name.
    names: HashMap<(String, bool), Option<TextureHandle>>,
    drawn_now: usize,
    /// The open window, and the bubble it is for.
    more: Option<(More, String)>,
    search: String,
    looking: bool,
    browser: FileBrowser,
}

impl Default for FontUi {
    fn default() -> Self {
        Self {
            names: HashMap::new(),
            drawn_now: 0,
            more: None,
            search: String::new(),
            looking: false,
            browser: FileBrowser::new(&["ttf", "otf", "woff"]),
        }
    }
}

fn name_of(id: &str) -> &str {
    split_id(id).map_or(PLAIN_NAME, |(_, name)| name)
}

fn set_font(bubble: &mut Bubble, id: String) {
    if bubble.font.is_empty() && !id.is_empty() {
        // Only the built-in font starts out bold.
        bubble.bold = false;
    }
    bubble.font = id;
}

impl FontUi {
    fn picture(&mut self, ctx: &egui::Context, store: &AssetStore, id: &str, bold: bool) -> Option<TextureHandle> {
        let key = (id.to_string(), bold);
        if let Some(ready) = self.names.get(&key) {
            return ready.clone();
        }
        if self.drawn_now >= AT_ONCE {
            ctx.request_repaint();
            return None;
        }
        self.drawn_now += 1;
        let (height, most) = ((ROW * SHARPNESS) as usize, (WIDTH * 2.0 * SHARPNESS) as usize);
        let sample = drawn::find(store, id, bold).and_then(|f| drawn::sample(&f, name_of(id), height, most));
        let texture = sample.map(|s| {
            let image = egui::ColorImage {
                size: [s.width, s.height],
                pixels: s.ink.iter().map(|&i| Color32::from_white_alpha(i)).collect(),
            };
            ctx.load_texture(format!("font:{id}:{bold}"), image, TextureOptions::LINEAR)
        });
        self.names.insert(key, texture.clone());
        texture
    }

    /// Write a font's name in itself, cut off where it does not fit.
    fn write(&mut self, ui: &egui::Ui, store: &AssetStore, id: &str, bold: bool, rect: Rect) {
        let Some(texture) = self.picture(ui.ctx(), store, id, bold) else {
            let at = rect.left_center();
            ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).text(
                at,
                Align2::LEFT_CENTER,
                name_of(id),
                FontId::proportional(14.0),
                TEXT,
            );
            return;
        };
        let size = texture.size_vec2() / SHARPNESS;
        let shown = size.x.min(rect.width()).max(1.0);
        let place = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - size.y * 0.5), Vec2::new(shown, size.y));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(shown / size.x, 1.0));
        ui.painter().image(texture.id(), place, uv, TEXT);
    }

    fn row(&mut self, ui: &mut egui::Ui, store: &AssetStore, id: &str, on: bool) -> bool {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(WIDTH), ROW), Sense::click());
        // Only fonts that are looked at are loaded.
        if !ui.is_rect_visible(rect) {
            return false;
        }
        if on || response.hovered() {
            let fill = if on { TRAY_ON } else { TRAY_ON.gamma_multiply(0.5) };
            ui.painter().rect_filled(rect, 4.0, fill);
        }
        self.write(ui, store, id, false, rect.shrink2(Vec2::new(8.0, 0.0)));
        response.on_hover_text(name_of(id)).clicked()
    }

    /// The list of fonts and the button for bold.
    pub fn field(&mut self, ui: &mut egui::Ui, store: &AssetStore, bubble: &mut Bubble) -> bool {
        let mut chosen = None;
        ui.horizontal(|ui| {
            let button = egui::ComboBox::from_id_salt("bubble_font")
                .selected_text("")
                .width(WIDTH - 40.0)
                .height(360.0)
                .show_ui(ui, |ui| {
                    for (more, name) in [(More::Installed, "Installed fonts…"), (More::File, "Font file…")] {
                        if ui.selectable_label(false, name).clicked() {
                            self.more = Some((more, bubble.id.clone()));
                            self.search.clear();
                            self.browser.open(None);
                        }
                    }
                    ui.separator();
                    if self.row(ui, store, "", bubble.font.is_empty()) {
                        chosen = Some(String::new());
                    }
                    for (home, title) in [(Home::Own, "Your fonts"), (Home::Classic, "GoAnimate fonts")] {
                        let all = families(store, home);
                        if all.is_empty() {
                            continue;
                        }
                        ui.label(RichText::new(title).color(MUTED).size(12.0));
                        for family in all.iter() {
                            let id = home.id(&family.name);
                            if self.row(ui, store, &id, bubble.font == id) {
                                chosen = Some(id);
                            }
                        }
                    }
                })
                .response;
            let mut inside = button.rect.shrink2(Vec2::new(8.0, 0.0));
            // Room for the arrow.
            inside.max.x -= 20.0;
            self.write(ui, store, &bubble.font, bubble.bold, inside);
            button.on_hover_text(name_of(&bubble.font));

            let both = drawn::has_bold(store, &bubble.font);
            let bold = egui::Button::new(RichText::new("B").strong().size(15.0)).selected(bubble.bold && both);
            let tip = "This font has only one style";
            if ui.add_enabled(both, bold).on_hover_text("Bold").on_disabled_hover_text(tip).clicked() {
                bubble.bold = !bubble.bold;
                chosen.get_or_insert_with(|| bubble.font.clone());
            }
        });
        let changed = chosen.is_some();
        if let Some(id) = chosen.filter(|id| *id != bubble.font) {
            set_font(bubble, id);
        }
        changed
    }

    /// The installed fonts. Returns one the user chose.
    fn installed(&mut self, ui: &mut egui::Ui, store: &AssetStore, current: &str) -> Option<String> {
        let Some(all) = families_if_known(store, Home::Installed) else {
            if !std::mem::replace(&mut self.looking, true) {
                let (store, ctx) = (store.clone(), ui.ctx().clone());
                std::thread::spawn(move || {
                    families(&store, Home::Installed);
                    ctx.request_repaint();
                });
            }
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Looking for fonts…");
            });
            return None;
        };
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search…").desired_width(f32::INFINITY));
        let query = self.search.trim().to_lowercase();
        let found: Vec<_> = all.iter().filter(|f| f.name.to_lowercase().contains(&query)).collect();
        if found.is_empty() {
            theme::muted(ui, "No fonts found.");
        }
        let mut chosen = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW, found.len(), |ui, rows| {
            for family in &found[rows] {
                let id = Home::Installed.id(&family.name);
                if self.row(ui, store, &id, current == id) {
                    chosen = Some(id);
                }
            }
        });
        chosen
    }
}

impl ZapperApp {
    pub(crate) fn font_windows(&mut self, ctx: &egui::Context) {
        self.fonts.drawn_now = 0;
        let Some((more, id)) = self.fonts.more.clone() else {
            return;
        };
        let current = self.scene().bubbles.iter().find(|b| b.id == id).map(|b| b.font.clone());
        let selected = matches!(&self.selected, Selection::Bubble(b) if *b == id);
        let Some(current) = current.filter(|_| selected) else {
            self.fonts.more = None;
            return;
        };
        let (title, size) = match more {
            More::Installed => ("Installed fonts", [320.0, 460.0]),
            More::File => ("Open a font file", [520.0, 420.0]),
        };
        let (mut open, mut chosen, mut file) = (true, None, None);
        let store = self.store.clone();
        egui::Window::new(title).open(&mut open).collapsible(false).default_size(size).show(ctx, |ui| match more {
            More::Installed => chosen = self.fonts.installed(ui, &store, &current),
            More::File => file = self.fonts.browser.ui(ui),
        });
        if let Some(path) = file {
            open = false;
            match drawn::add_file(&path) {
                Ok(id) => {
                    // The family may have been without this style before.
                    self.fonts.names.retain(|key, _| key.0 != id);
                    chosen = Some(id);
                }
                Err(e) => self.set_status(format!("That font cannot be used: {e}")),
            }
        }
        if !open {
            self.fonts.more = None;
        }
        // The list stays open, to try one font after another.
        if let Some(font) = chosen {
            if let Some(b) = self.scene_mut().bubbles.iter_mut().find(|b| b.id == id) {
                set_font(b, font);
            }
            self.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_plain_font_starts_bold() {
        let mut b = Bubble::default();
        assert!(b.bold);
        set_font(&mut b, Home::Classic.id("Lato"));
        assert!(!b.bold);
        b.bold = true;
        set_font(&mut b, Home::Classic.id("Oswald"));
        assert!(b.bold && name_of(&b.font) == "Oswald");
    }
}
