//! The creator's stage: the character large, with parts that can be picked up,
//! resized and turned where they are.

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};
use zapper_assets::swf_import::Mat;
use zapper_core::ThemeCatalog;

use crate::app::ZapperApp;
use crate::creator::{category_label, FIGURE};
use crate::icons::{self, Icon};
use crate::theme::{self, ACCENT, MUTED, SELECT};

/// What the pointer is doing to the open tab's part.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Grab {
    /// Where the pointer and the part were when it began.
    Move { from: Pos2, at: (f32, f32) },
    /// Distance from the middle and the sizes when it began.
    Size { from: f32, size: (f32, f32) },
    Turn,
}

const HANDLE: f32 = 6.0;

/// From the character's scene to the window.
#[derive(Clone, Copy)]
struct Eye {
    rect: Rect,
    camera: Mat,
}

impl Eye {
    fn scale(&self) -> f32 {
        self.rect.width() / 550.0
    }

    fn to_window(self, x: f32, y: f32) -> Pos2 {
        let (x, y) = self.camera.apply(x, y);
        self.rect.min + Vec2::new(x, y) * self.scale()
    }

    fn rect(self, [x0, y0, x1, y1]: [f32; 4]) -> Rect {
        Rect::from_two_pos(self.to_window(x0, y0), self.to_window(x1, y1))
    }
}

/// A movement in the window in the units of something placed at `m`.
fn undo(m: Mat, by: Vec2) -> (f32, f32) {
    let still = Mat { tx: 0.0, ty: 0.0, ..m };
    still.inverse().map_or((0.0, 0.0), |m| m.apply(by.x, by.y))
}

impl ZapperApp {
    /// Box of a tab's part in the window.
    fn part_box(&self, eye: Eye, category: &str) -> Option<Rect> {
        let creator = &self.creator;
        let parts = creator.anatomy.parts.iter();
        let is_head = |k: &str| !k.contains("_body") && !k.starts_with("Go");
        if category == FIGURE {
            let head = parts.filter(|(k, _)| is_head(k)).map(|(_, b)| eye.rect(*b));
            return head.reduce(|a, b| a.union(b));
        }
        parts.clone().find(|(k, _)| k == category).map(|(_, b)| eye.rect(*b))
    }

    pub(crate) fn creator_stage(&mut self, ctx: &egui::Context, catalog: &ThemeCatalog) {
        let frame = egui::Frame::default().fill(theme::BG).inner_margin(egui::Margin::same(12));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("CHARACTER CREATOR").size(16.0).strong().color(ACCENT));
                theme::muted(ui, catalog.name.clone());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (forward, icon, tip) in
                        [(true, Icon::Redo, "Redo (Ctrl+Y)"), (false, Icon::Undo, "Undo (Ctrl+Z)")]
                    {
                        if icons::button(ui, icon, self.creator.can_step(forward), tip).clicked() {
                            self.creator.step(forward);
                        }
                    }
                    ui.separator();
                    for (close, name) in [(true, "Face"), (false, "Whole body")] {
                        if ui.selectable_label(self.creator.close_up == close, name).clicked() {
                            self.creator.close_up = close;
                        }
                    }
                });
            });
            ui.add_space(4.0);
            let (outer, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let width = outer.width().min((outer.height() - 22.0) * 550.0 / 360.0).max(160.0);
            let rect = Rect::from_center_size(outer.center(), Vec2::new(width, width * 360.0 / 550.0));
            let pixels = (width * ctx.pixels_per_point()).round().clamp(160.0, 1600.0) as u32;
            self.render_creator_preview(ctx, pixels);

            ui.painter().rect_filled(rect.expand(4.0), 8.0, Color32::from_rgb(9, 11, 15));
            if let Some(tex) = &self.creator.preview {
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
            }
            self.creator_handles(ui, rect);
            let hint = "Click a part to pick it. Drag to move, use the corner to resize, the dot to turn.";
            let at = rect.center_bottom() + Vec2::new(0.0, 8.0);
            ui.painter().text(at, Align2::CENTER_TOP, hint, FontId::proportional(12.0), MUTED);
        });
    }

    fn creator_handles(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let camera = self.creator_camera();
        let project = zapper_core::Project::default();
        let eye = Eye { rect, camera: zapper_render::camera_matrix(&project, &camera) };
        let area = ui.interact(rect, ui.id().with("creator_stage"), Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(rect);
        let category = self.creator.category.clone();
        let key = if category == FIGURE {
            Some(category.clone())
        } else {
            self.creator.active().map(str::to_string)
        };
        let shown = key.as_deref().and_then(|k| self.part_box(eye, k));
        let movable = self.creator.movable();
        // Tiny parts still need room for their handles.
        let frame = shown.map(|b| b.expand(4.0)).map(|b| {
            Rect::from_center_size(b.center(), b.size().max(Vec2::splat(18.0)))
        });
        #[cfg(test)]
        {
            self.creator.frame = frame;
        }
        let corner = frame.map(|b| b.right_bottom());
        let dot = frame.map(|b| b.center_top() - Vec2::new(0.0, 16.0));
        let near = |at: Option<Pos2>, p: Pos2| at.is_some_and(|a| a.distance(p) < HANDLE * 2.0);
        let turns = category != FIGURE;

        // The smallest part under the pointer, as faces cover everything.
        let under = |app: &Self, p: Pos2| {
            let parts = app.creator.anatomy.parts.iter();
            let hit = parts.map(|(k, b)| (k, eye.rect(*b).expand(2.0))).filter(|(_, b)| b.contains(p));
            let area = |b: &Rect| b.width() * b.height();
            hit.min_by(|a, b| area(&a.1).total_cmp(&area(&b.1))).map(|(k, b)| (k.clone(), b))
        };

        if let Some(p) = area.hover_pos() {
            if movable && (near(corner, p) || (turns && near(dot, p))) {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            } else if let Some((k, b)) = under(self, p).filter(|_| self.creator.grab.is_none()) {
                if Some(&k) != key.as_ref() {
                    let line = Stroke::new(1.0_f32, Color32::from_white_alpha(120));
                    painter.rect_stroke(b, 2.0, line, StrokeKind::Outside);
                    let at = b.left_top() - Vec2::new(0.0, 2.0);
                    let name = category_label(&k);
                    painter.text(at, Align2::LEFT_BOTTOM, name, FontId::proportional(11.0), Color32::WHITE);
                }
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }

        let press = ui.input(|i| i.pointer.press_origin());
        if let Some(p) = press.filter(|_| area.drag_started()) {
            let size = if category == FIGURE {
                Some(self.creator.character.figure.head)
            } else {
                self.creator.active_part().map(|p| (p.scale_x, p.scale_y))
            };
            let middle = frame.map(|b| b.center());
            self.creator.grab = if movable && near(corner, p) {
                let from = middle.map_or(1.0, |m| m.distance(p)).max(4.0);
                size.map(|size| Grab::Size { from, size })
            } else if movable && turns && near(dot, p) {
                Some(Grab::Turn)
            } else {
                let found = under(self, p);
                // Hair and face lie behind everything, but glasses should not
                // lose to the eyes behind them.
                let area = |b: Rect| b.width() * b.height();
                let keep = frame.filter(|b| b.contains(p)).is_some_and(|b| {
                    category == FIGURE || found.as_ref().is_none_or(|f| area(b) < area(f.1) * 3.0)
                });
                if let Some((k, _)) = found.filter(|_| !keep) {
                    self.open_part(&k);
                }
                let at = if self.creator.category == FIGURE {
                    Some(self.creator.character.figure.head_at)
                } else {
                    self.creator.active_part().map(|p| (p.x, p.y))
                };
                let movable = self.creator.movable();
                at.filter(|_| movable).map(|at| Grab::Move { from: p, at })
            };
        } else if area.clicked() {
            if let Some((k, _)) = area.interact_pointer_pos().and_then(|p| under(self, p)) {
                self.open_part(&k);
            }
        }
        if !area.dragged() {
            self.creator.grab = None;
        }
        if let (Some(grab), Some(p)) = (self.creator.grab, area.interact_pointer_pos()) {
            let middle = frame.map_or(p, |b| b.center());
            self.drag_part(eye, grab, middle, p, area.drag_delta());
        }
        self.nudge(ui);

        if let Some(b) = frame {
            painter.rect_stroke(b, 2.0, Stroke::new(1.5_f32, SELECT), StrokeKind::Outside);
            if movable {
                let (corner, dot) = (b.right_bottom(), b.center_top() - Vec2::new(0.0, 16.0));
                let grip = Rect::from_center_size(corner, Vec2::splat(HANDLE * 1.6));
                painter.rect_filled(grip, 2.0, SELECT);
                if turns {
                    painter.line_segment([b.center_top(), dot], Stroke::new(1.5_f32, SELECT));
                    painter.circle_filled(dot, HANDLE * 0.9, SELECT);
                }
            }
        }
    }

    /// Open the tab of a part that was clicked.
    fn open_part(&mut self, key: &str) {
        self.creator.piece = key.to_string();
        self.creator.category = match key.split_once('_') {
            Some(("facedecoration", _)) => "facedecoration".into(),
            _ if key == "GoHair" => "hair".into(),
            _ => key.to_string(),
        };
    }

    fn drag_part(&mut self, eye: Eye, grab: Grab, middle: Pos2, p: Pos2, delta: Vec2) {
        let neck = self.creator.anatomy.neck;
        let figure = self.creator.character.figure;
        let window = Mat { a: eye.scale(), d: eye.scale(), ..Mat::IDENTITY } * eye.camera;
        let head = Mat { a: figure.head.0, d: figure.head.1, ..Mat::IDENTITY };
        if self.creator.category == FIGURE {
            let figure = &mut self.creator.character.figure;
            match grab {
                Grab::Move { from, at } => {
                    let (x, y) = undo(window * neck, p - from);
                    figure.head_at.0 = (at.0 + x).clamp(-120.0, 120.0);
                    figure.head_at.1 = (at.1 + y).clamp(-120.0, 120.0);
                }
                Grab::Size { from, size } => {
                    let k = middle.distance(p) / from;
                    figure.head = (size.0 * k, size.1 * k);
                    figure.head.0 = figure.head.0.clamp(0.3, 3.0);
                    figure.head.1 = figure.head.1.clamp(0.3, 3.0);
                }
                Grab::Turn => {}
            }
            return;
        }
        let Some(part) = self.creator.active_part() else {
            return;
        };
        match grab {
            Grab::Move { from, at } => {
                let (x, y) = undo(window * neck * head, p - from);
                part.x = (at.0 + x).clamp(-120.0, 120.0);
                part.y = (at.1 + y).clamp(-120.0, 120.0);
            }
            Grab::Size { from, size } => {
                let k = middle.distance(p) / from;
                part.scale_x = (size.0 * k).clamp(0.2, 4.0);
                part.scale_y = (size.1 * k).clamp(0.2, 4.0);
            }
            Grab::Turn => {
                let was = p - delta;
                let turned = (p - middle).angle() - (was - middle).angle();
                let angle = part.rotation + turned.to_degrees();
                part.rotation = (angle + 180.0).rem_euclid(360.0) - 180.0;
            }
        }
    }

    /// Arrow keys move the part a little at a time.
    fn nudge(&mut self, ui: &egui::Ui) {
        if ui.ctx().wants_keyboard_input() || ui.memory(|m| m.focused().is_some()) {
            return;
        }
        let by = ui.input(|i| {
            let on = |k| i.num_presses(k) as f32;
            use egui::Key::*;
            let step = if i.modifiers.shift { 5.0 } else { 0.5 };
            Vec2::new(on(ArrowRight) - on(ArrowLeft), on(ArrowDown) - on(ArrowUp)) * step
        });
        if by == Vec2::ZERO || !self.creator.movable() {
            return;
        }
        if self.creator.category == FIGURE {
            let at = &mut self.creator.character.figure.head_at;
            (at.0, at.1) = (at.0 + by.x, at.1 + by.y);
        } else if let Some(part) = self.creator.active_part() {
            (part.x, part.y) = (part.x + by.x, part.y + by.y);
        }
    }
}
