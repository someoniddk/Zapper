//! The Layers window: everything in the open scene, front to back. Rows can be
//! dragged to restack, hidden from the video, and locked against the mouse.

use eframe::egui::{self, Align2, FontId, Id, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::app::{bubble_kind_name, truncate, Selection, ZapperApp};
use crate::edit;
use crate::icons::{self, Icon};
use crate::theme::{self, ACCENT, CARD, MUTED, TEXT, TRAY_ON};

const ROW: f32 = 30.0;

pub(crate) fn row_id(what: &Selection) -> Id {
    Id::new(("layers_row", format!("{what:?}")))
}

pub(crate) fn lock_id(what: &Selection) -> Id {
    Id::new(("layers_lock", format!("{what:?}")))
}

/// The row being dragged, while it is.
fn held_id() -> Id {
    Id::new("layers_held")
}

pub(crate) fn show_id(what: &Selection) -> Id {
    Id::new(("layers_show", format!("{what:?}")))
}

/// What a row shows of an object.
struct Row {
    icon: Icon,
    name: String,
    hidden: bool,
    locked: bool,
}

impl ZapperApp {
    pub(crate) fn layers_window(&mut self, ctx: &egui::Context) {
        if !self.prefs.show_layers {
            // A row being dragged when the window closed is forgotten.
            ctx.data_mut(|d| d.remove::<usize>(held_id()));
            return;
        }
        let mut open = true;
        let screen = ctx.screen_rect();
        egui::Window::new("Layers")
            .open(&mut open)
            .default_pos(egui::pos2(screen.right() - 290.0, 90.0))
            .default_size(Vec2::new(250.0, 360.0))
            .resizable(true)
            .show(ctx, |ui| self.layers_ui(ui));
        if !open {
            self.toggle_layers();
        }
    }

    pub(crate) fn toggle_layers(&mut self) {
        self.prefs.show_layers = !self.prefs.show_layers;
        let _ = self.prefs.save();
    }

    fn row(&self, what: &Selection) -> Option<Row> {
        let scene = self.scene();
        Some(match what {
            Selection::Actor(id) => {
                let a = scene.actor(id)?;
                Row { icon: Icon::Character, name: a.name.clone(), hidden: a.hidden, locked: a.locked }
            }
            Selection::Prop(id) => {
                let p = scene.props.iter().find(|p| p.id == *id)?;
                Row { icon: Icon::Prop, name: p.name.clone(), hidden: p.hidden, locked: p.locked }
            }
            Selection::Bubble(id) => {
                let b = scene.bubbles.iter().find(|b| b.id == *id)?;
                let text = b.text.replace('\n', " ");
                let name = if text.trim().is_empty() { bubble_kind_name(b.kind).to_string() } else { text };
                Row { icon: Icon::Text, name, hidden: b.hidden, locked: b.locked }
            }
            Selection::Effect(id) => {
                let e = scene.effects.iter().find(|e| e.id == *id)?;
                let name = e.scripted().map_or(e.name.clone(), |s| s.name().to_string());
                Row { icon: Icon::Effect, name, hidden: e.hidden, locked: e.locked }
            }
            _ => return None,
        })
    }

    fn set_hidden(&mut self, what: &Selection, hidden: bool) {
        let scene = self.scene_mut();
        match what {
            Selection::Actor(id) => scene.actors.iter_mut().filter(|a| a.id == *id).for_each(|a| a.hidden = hidden),
            Selection::Prop(id) => scene.props.iter_mut().filter(|p| p.id == *id).for_each(|p| p.hidden = hidden),
            Selection::Bubble(id) => scene.bubbles.iter_mut().filter(|b| b.id == *id).for_each(|b| b.hidden = hidden),
            Selection::Effect(id) => scene.effects.iter_mut().filter(|e| e.id == *id).for_each(|e| e.hidden = hidden),
            _ => {}
        }
        self.mark_dirty();
    }

    fn layers_ui(&mut self, ui: &mut egui::Ui) {
        let order = edit::layer_list(self.scene());
        if order.is_empty() {
            ui.ctx().data_mut(|d| d.remove::<usize>(held_id()));
            theme::muted(ui, "Nothing in this scene yet.");
            return;
        }
        theme::muted(ui, "In front at the top. Drag a row to restack.");
        ui.add_space(4.0);
        let held = held_id();
        let mut rows: Vec<Rect> = Vec::with_capacity(order.len());
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, what) in order.iter().enumerate() {
                let Some(row) = self.row(what) else { continue };
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::hover());
                rows.push(rect);
                let r = ui.interact(rect, row_id(what), Sense::click_and_drag());
                let painter = ui.painter();
                let fill = if self.selected == *what {
                    TRAY_ON
                } else if r.hovered() {
                    CARD.gamma_multiply(1.4)
                } else {
                    CARD
                };
                painter.rect_filled(rect, 3.0, fill);
                let color = if row.hidden { MUTED } else { TEXT };
                let icon = Rect::from_min_size(rect.min + Vec2::new(7.0, (ROW - 16.0) * 0.5), Vec2::splat(16.0));
                icons::paint(painter, row.icon, icon, color);
                painter.text(
                    rect.left_center() + Vec2::new(30.0, 0.0),
                    Align2::LEFT_CENTER,
                    truncate(&row.name, 22),
                    FontId::proportional(13.0),
                    color,
                );

                // Shown in the video: a tick box of our own, so tests can find it.
                let show = Rect::from_center_size(egui::pos2(rect.right() - 42.0, rect.center().y), Vec2::splat(16.0));
                let s = ui.interact(show, show_id(what), Sense::click());
                painter.rect_stroke(show, 2.0, Stroke::new(1.2_f32, if s.hovered() { TEXT } else { MUTED }), StrokeKind::Inside);
                if !row.hidden {
                    let at = |x: f32, y: f32| show.min + Vec2::new(x, y);
                    painter.line_segment([at(3.5, 8.5), at(6.8, 11.8)], Stroke::new(2.0_f32, ACCENT));
                    painter.line_segment([at(6.8, 11.8), at(12.8, 4.5)], Stroke::new(2.0_f32, ACCENT));
                }
                let tip = if row.hidden { "Hidden in the video. Click to show it" } else { "Shown in the video. Click to hide it" };
                if s.on_hover_text(tip).clicked() {
                    self.set_hidden(what, !row.hidden);
                }

                let lock = Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(20.0));
                let l = ui.interact(lock, lock_id(what), Sense::click());
                let (icon, color) = if row.locked { (Icon::Lock, ACCENT) } else { (Icon::Unlock, MUTED) };
                icons::paint(ui.painter(), icon, lock, if l.hovered() { TEXT } else { color });
                let tip = if row.locked { "Locked: the mouse cannot move it. Click to unlock" } else { "Lock it against the mouse" };
                if l.on_hover_text(tip).clicked() {
                    edit::set_locked(self.scene_mut(), what, !row.locked);
                    self.mark_dirty();
                }

                if r.clicked() {
                    self.selected = what.clone();
                }
                if r.drag_started() {
                    ui.ctx().data_mut(|d| d.insert_temp(held, i));
                }
            }
        });

        let Some(from) = ui.ctx().data(|d| d.get_temp::<usize>(held)) else { return };
        let Some(y) = ui.input(|i| i.pointer.latest_pos()).map(|p| p.y) else {
            ui.ctx().data_mut(|d| d.remove::<usize>(held));
            return;
        };
        // Where the row would go: before the first row whose middle is below.
        let to = rows.iter().position(|r| y < r.center().y).unwrap_or(rows.len());
        let line = rows.get(to).map_or_else(|| rows.last().map_or(y, |r| r.bottom() + 1.0), |r| r.top() - 1.0);
        if let Some(first) = rows.first() {
            let (left, right) = (first.left(), first.right());
            let layer = egui::LayerId::new(egui::Order::Tooltip, Id::new("layers_line"));
            ui.ctx().layer_painter(layer).line_segment(
                [egui::pos2(left, line), egui::pos2(right, line)],
                Stroke::new(2.0_f32, ACCENT),
            );
        }
        if !ui.input(|i| i.pointer.any_down()) {
            ui.ctx().data_mut(|d| d.remove::<usize>(held));
            if from < order.len() && to != from && to != from + 1 {
                let mut order = order;
                let moved = order.remove(from);
                order.insert(if to > from { to - 1 } else { to }, moved.clone());
                edit::restack(self.scene_mut(), &order);
                self.selected = moved;
                self.mark_dirty();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_have_their_own_ids() {
        let a = Selection::Actor("a".into());
        let b = Selection::Prop("a".into());
        assert_ne!(row_id(&a), row_id(&b));
        assert_ne!(row_id(&a), lock_id(&a));
        assert_ne!(lock_id(&a), show_id(&a));
    }
}
