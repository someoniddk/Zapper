//! The video maker timeline: scene strip, ruler and draggable object bars.
//!
//! The timeline edits the current scene in scene-local time. Objects with a
//! duration of `0` run to the end of the scene, matching the editor's model.

use eframe::egui::{
    self, Align, Color32, FontId, Layout, Rect, RichText, Sense, Stroke, Vec2,
};
use zapper_core::format_time;

use crate::app::{Selection, ZapperApp};
use crate::theme::{self, ACCENT, CARD, CYAN, MUTED, PANEL_ALT, TEXT};

const RULER_H: f32 = 24.0;
const ROW_H: f32 = 24.0;
const GUTTER: f32 = 152.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RowKind {
    Actor,
    Prop,
    Effect,
    Bubble,
    Sound,
}

impl RowKind {
    fn color(self) -> Color32 {
        match self {
            RowKind::Actor => Color32::from_rgb(196, 126, 46),
            RowKind::Prop => Color32::from_rgb(58, 140, 160),
            RowKind::Effect => Color32::from_rgb(126, 96, 192),
            RowKind::Bubble => Color32::from_rgb(74, 118, 176),
            RowKind::Sound => Color32::from_rgb(76, 152, 104),
        }
    }

    fn selection(self, id: String) -> Selection {
        match self {
            RowKind::Actor => Selection::Actor(id),
            RowKind::Prop => Selection::Prop(id),
            RowKind::Effect => Selection::Effect(id),
            RowKind::Bubble => Selection::Bubble(id),
            RowKind::Sound => Selection::None,
        }
    }
}

struct Row {
    kind: RowKind,
    id: String,
    name: String,
    start: f32,
    duration: f32,
    hidden: bool,
    cues: Vec<f32>,
    speech: Vec<f32>,
}

impl ZapperApp {
    fn timeline_rows(&self) -> Vec<Row> {
        let scene = self.scene();
        let mut rows = Vec::new();
        for a in &scene.actors {
            rows.push(Row {
                kind: RowKind::Actor,
                id: a.id.clone(),
                name: a.name.clone(),
                start: a.start,
                duration: a.duration,
                hidden: a.hidden,
                cues: a.cues.iter().map(|c| c.time).collect(),
                speech: a.speech.iter().map(|s| s.time).collect(),
            });
        }
        for p in &scene.props {
            rows.push(Row {
                kind: RowKind::Prop,
                id: p.id.clone(),
                name: p.name.clone(),
                start: p.start,
                duration: p.duration,
                hidden: p.hidden,
                cues: Vec::new(),
                speech: Vec::new(),
            });
        }
        for e in &scene.effects {
            rows.push(Row {
                kind: RowKind::Effect,
                id: e.id.clone(),
                name: e.name.clone(),
                start: e.start,
                duration: e.duration,
                hidden: e.hidden,
                cues: Vec::new(),
                speech: Vec::new(),
            });
        }
        for b in &scene.bubbles {
            rows.push(Row {
                kind: RowKind::Bubble,
                id: b.id.clone(),
                name: truncate(&b.text.replace('\n', " "), 22),
                start: b.start,
                duration: b.duration,
                hidden: b.hidden,
                cues: Vec::new(),
                speech: Vec::new(),
            });
        }
        for s in &scene.sounds {
            rows.push(Row {
                kind: RowKind::Sound,
                id: s.id.clone(),
                name: s.name.clone(),
                start: s.start,
                duration: s.duration,
                hidden: false,
                cues: Vec::new(),
                speech: Vec::new(),
            });
        }
        rows
    }

    fn set_object_start(&mut self, kind: RowKind, id: &str, start: f32) {
        let scene = self.scene_mut();
        match kind {
            RowKind::Actor => {
                if let Some(o) = scene.actor_mut(id) {
                    o.start = start;
                }
            }
            RowKind::Prop => {
                if let Some(o) = scene.props.iter_mut().find(|o| o.id == id) {
                    o.start = start;
                }
            }
            RowKind::Effect => {
                if let Some(o) = scene.effects.iter_mut().find(|o| o.id == id) {
                    o.start = start;
                }
            }
            RowKind::Bubble => {
                if let Some(o) = scene.bubbles.iter_mut().find(|o| o.id == id) {
                    o.start = start;
                }
            }
            RowKind::Sound => {
                if let Some(o) = scene.sounds.iter_mut().find(|o| o.id == id) {
                    o.start = start;
                }
            }
        }
        self.mark_dirty();
    }

    fn set_object_duration(&mut self, kind: RowKind, id: &str, duration: f32) {
        let scene = self.scene_mut();
        match kind {
            RowKind::Actor => {
                if let Some(o) = scene.actor_mut(id) {
                    o.duration = duration;
                }
            }
            RowKind::Prop => {
                if let Some(o) = scene.props.iter_mut().find(|o| o.id == id) {
                    o.duration = duration;
                }
            }
            RowKind::Effect => {
                if let Some(o) = scene.effects.iter_mut().find(|o| o.id == id) {
                    o.duration = duration;
                }
            }
            RowKind::Bubble => {
                if let Some(o) = scene.bubbles.iter_mut().find(|o| o.id == id) {
                    o.duration = duration;
                }
            }
            RowKind::Sound => {
                if let Some(o) = scene.sounds.iter_mut().find(|o| o.id == id) {
                    o.duration = duration;
                }
            }
        }
        self.mark_dirty();
    }

    pub(crate) fn timeline_ui(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        let scene_count = self.project.scenes.len();
        let scene_index = self.scene_index.min(scene_count.saturating_sub(1));
        let scene_start = self.project.scene_start(scene_index);
        let scene_duration = self
            .project
            .scenes
            .get(scene_index)
            .map(|s| s.duration.max(1.0))
            .unwrap_or(1.0);
        let local_time = (self.time - scene_start).clamp(0.0, scene_duration);

        // -- Toolbar -------------------------------------------------------
        ui.horizontal(|ui| {
            ui.label(RichText::new("TIMELINE").size(12.0).color(MUTED).strong());
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "{} / {}",
                    format_time(local_time),
                    format_time(scene_duration)
                ))
                .monospace()
                .color(TEXT)
                .size(12.0),
            );
            ui.separator();
            ui.label(RichText::new("Zoom").size(11.0).color(MUTED));
            ui.add(
                egui::Slider::new(&mut self.timeline_zoom, 24.0..=240.0)
                    .logarithmic(true)
                    .show_value(false),
            );
            if ui.small_button("Fit").clicked() {
                let width = (ui.available_width() - GUTTER - 20.0).max(80.0);
                self.timeline_zoom = (width / scene_duration).clamp(24.0, 240.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("+ Scene").clicked() {
                    let n = self.project.scenes.len() + 1;
                    self.project.scenes.push(zapper_core::Scene {
                        name: format!("Scene {n}"),
                        ..Default::default()
                    });
                    self.scene_index = self.project.scenes.len() - 1;
                    self.time = self.project.scene_start(self.scene_index);
                    self.stage_dirty = true;
                }
                theme::muted(ui, format!("{} tracks", self.timeline_rows().len()));
            });
        });

        // -- Scene strip ---------------------------------------------------
        ui.horizontal_wrapped(|ui| {
            for i in 0..scene_count {
                let selected = i == scene_index;
                let name = self.project.scenes[i].name.clone();
                let duration = self.project.scenes[i].duration;
                let label = if name.is_empty() {
                    format!("Scene {}", i + 1)
                } else {
                    name
                };
                let text = RichText::new(format!("{label} · {duration:.1}s")).size(11.0);
                if ui
                    .add(
                        egui::Button::new(text)
                            .fill(if selected { ACCENT } else { CARD })
                            .stroke(Stroke::new(
                                1.0,
                                if selected {
                                    ACCENT
                                } else {
                                    Color32::from_rgb(52, 60, 78)
                                },
                            ))
                            .corner_radius(5),
                    )
                    .clicked()
                {
                    self.scene_index = i;
                    self.time = self.project.scene_start(i);
                    self.stage_dirty = true;
                }
            }
        });
        ui.add_space(2.0);

        let rows = self.timeline_rows();
        let pps = self.timeline_zoom.max(8.0);
        let lane_w = (scene_duration * pps).max(160.0);
        let content_w = (GUTTER + lane_w + 24.0).max(ui.available_width());
        let content_h = (RULER_H + rows.len() as f32 * ROW_H + 10.0)
            .max(ui.available_height())
            .max(72.0);

        let mut scrub_to: Option<f32> = None;
        let mut select: Option<Selection> = None;
        let mut move_to: Option<(RowKind, String, f32)> = None;
        let mut resize_to: Option<(RowKind, String, f32)> = None;

        egui::ScrollArea::both()
            .id_salt("timeline_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (content_rect, _) =
                    ui.allocate_exact_size(Vec2::new(content_w, content_h), Sense::hover());
                let painter = ui.painter_at(content_rect);
                let origin = content_rect.min;
                let lane_left = origin.x + GUTTER;
                let lane_right = lane_left + lane_w;
                let lane_rect = Rect::from_min_max(
                    egui::pos2(lane_left, origin.y),
                    egui::pos2(lane_right, origin.y + content_h),
                );
                painter.rect_filled(
                    Rect::from_min_max(content_rect.min, egui::pos2(lane_left, content_rect.max.y)),
                    0.0,
                    Color32::from_rgb(22, 26, 35),
                );
                painter.rect_filled(lane_rect, 0.0, Color32::from_rgb(18, 21, 29));

                // Ruler background.
                let ruler_rect = Rect::from_min_max(
                    egui::pos2(origin.x, origin.y),
                    egui::pos2(content_rect.max.x, origin.y + RULER_H),
                );
                painter.rect_filled(ruler_rect, 0.0, PANEL_ALT);
                painter.line_segment(
                    [
                        egui::pos2(origin.x, origin.y + RULER_H),
                        egui::pos2(content_rect.max.x, origin.y + RULER_H),
                    ],
                    Stroke::new(1.0, Color32::from_rgb(52, 60, 78)),
                );

                // Ruler tick spacing adapts to zoom.
                let major = if pps >= 150.0 {
                    1.0
                } else if pps >= 70.0 {
                    2.0
                } else if pps >= 34.0 {
                    5.0
                } else {
                    10.0
                };
                let minor = major / (if pps >= 70.0 { 4.0 } else { 2.0 });
                let mut t = 0.0;
                while t <= scene_duration + 0.0001 {
                    let x = lane_left + t * pps;
                    if x > lane_right + 1.0 {
                        break;
                    }
                    let is_major = (t / major).fract().abs() < 0.001
                        || (major - (t / major).fract()).abs() < 0.001;
                    painter.line_segment(
                        [
                            egui::pos2(x, origin.y + if is_major { 8.0 } else { 14.0 }),
                            egui::pos2(x, origin.y + RULER_H),
                        ],
                        Stroke::new(1.0, if is_major { MUTED } else { Color32::from_rgb(70, 78, 96) }),
                    );
                    if is_major {
                        painter.text(
                            egui::pos2(x + 3.0, origin.y + 1.0),
                            egui::Align2::LEFT_TOP,
                            format_seconds(t),
                            FontId::proportional(9.5),
                            MUTED,
                        );
                    }
                    t += minor;
                }

                // Row backgrounds and labels.
                for (i, row) in rows.iter().enumerate() {
                    let y0 = origin.y + RULER_H + i as f32 * ROW_H;
                    let row_rect = Rect::from_min_max(
                        egui::pos2(origin.x, y0),
                        egui::pos2(content_rect.max.x, y0 + ROW_H),
                    );
                    painter.rect_filled(
                        row_rect,
                        0.0,
                        if i % 2 == 0 {
                            Color32::from_rgb(24, 28, 38)
                        } else {
                            Color32::from_rgb(21, 25, 34)
                        },
                    );

                    let label_rect = Rect::from_min_max(
                        egui::pos2(origin.x, y0),
                        egui::pos2(lane_left - 1.0, y0 + ROW_H),
                    );
                    let label_resp = ui.interact(
                        label_rect,
                        egui::Id::new(("tl_label", row.kind, &row.id)),
                        Sense::click(),
                    );
                    if label_resp.clicked() {
                        select = Some(row.kind.selection(row.id.clone()));
                    }
                    painter.rect_filled(
                        Rect::from_min_max(
                            egui::pos2(origin.x + 6.0, y0 + ROW_H * 0.5 - 3.0),
                            egui::pos2(origin.x + 12.0, y0 + ROW_H * 0.5 + 3.0),
                        ),
                        2.0,
                        row.kind.color(),
                    );
                    painter.text(
                        egui::pos2(origin.x + 18.0, y0 + ROW_H * 0.5),
                        egui::Align2::LEFT_CENTER,
                        truncate(&row.name, 19),
                        FontId::proportional(11.0),
                        if row.hidden { MUTED } else { TEXT },
                    );
                }

                // Object bars.
                for (i, row) in rows.iter().enumerate() {
                    let y0 = origin.y + RULER_H + i as f32 * ROW_H;
                    let start = row.start.clamp(0.0, scene_duration);
                    let duration = if row.duration > 0.0 {
                        row.duration
                    } else {
                        (scene_duration - start).max(0.2)
                    };
                    let x0 = lane_left + start * pps;
                    let x1 = (lane_left + (start + duration) * pps).min(lane_right);
                    let bar_rect = Rect::from_min_max(
                        egui::pos2(x0, y0 + 3.0),
                        egui::pos2(x1.max(x0 + 12.0), y0 + ROW_H - 3.0),
                    );
                    let selected = match (&self.selected, row.kind) {
                        (Selection::Actor(id), RowKind::Actor)
                        | (Selection::Prop(id), RowKind::Prop)
                        | (Selection::Effect(id), RowKind::Effect)
                        | (Selection::Bubble(id), RowKind::Bubble) => id == &row.id,
                        _ => false,
                    };
                    let fill = if row.hidden {
                        Color32::from_rgb(54, 59, 70)
                    } else if selected {
                        row.kind.color()
                    } else {
                        row.kind.color().gamma_multiply(0.72)
                    };
                    painter.rect_filled(bar_rect, 3.0, fill);
                    painter.rect_stroke(
                        bar_rect,
                        3.0,
                        Stroke::new(
                            if selected { 1.8 } else { 1.0 },
                            if selected {
                                Color32::WHITE
                            } else {
                                row.kind.color().gamma_multiply(1.35)
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );

                    // Cue and speech markers on actor bars.
                    if !row.cues.is_empty() || !row.speech.is_empty() {
                        let mark_top = bar_rect.top();
                        let mark_bottom = bar_rect.bottom();
                        for (idx, cue) in row.cues.iter().enumerate() {
                            let x = lane_left + cue * pps;
                            if x >= bar_rect.left() && x <= bar_rect.right() {
                                painter.line_segment(
                                    [
                                        egui::pos2(x, mark_top + 2.0),
                                        egui::pos2(x, mark_bottom - 2.0),
                                    ],
                                    Stroke::new(
                                        1.0,
                                        if idx == 0 {
                                            Color32::WHITE.gamma_multiply(0.6)
                                        } else {
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 90)
                                        },
                                    ),
                                );
                            }
                        }
                        for cue in &row.speech {
                            let x = lane_left + cue * pps;
                            if x >= bar_rect.left() && x <= bar_rect.right() {
                                painter.circle_filled(
                                    egui::pos2(x, mark_bottom - 3.0),
                                    2.0,
                                    CYAN,
                                );
                            }
                        }
                    }

                    if bar_rect.width() > 34.0 {
                        painter.text(
                            egui::pos2(bar_rect.left() + 5.0, bar_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            truncate(&row.name, ((bar_rect.width() / 6.0) as usize).max(4)),
                            FontId::proportional(10.5),
                            Color32::from_rgb(16, 18, 24),
                        );
                    }

                    let bar_resp = ui.interact(
                        bar_rect,
                        egui::Id::new(("tl_bar", row.kind, &row.id)),
                        Sense::click_and_drag(),
                    );
                    if bar_resp.clicked() || bar_resp.drag_started() {
                        select = Some(row.kind.selection(row.id.clone()));
                    }
                    let handle_rect = Rect::from_min_max(
                        egui::pos2((bar_rect.right() - 6.0).max(bar_rect.left()), bar_rect.top()),
                        bar_rect.right_bottom(),
                    );
                    let handle_resp = ui.interact(
                        handle_rect,
                        egui::Id::new(("tl_resize", row.kind, &row.id)),
                        Sense::click_and_drag(),
                    );
                    if handle_resp.dragged() {
                        let delta = handle_resp.drag_delta().x / pps;
                        let max = (scene_duration - start).max(0.2);
                        let new_duration = (duration + delta).clamp(0.2, max);
                        resize_to = Some((row.kind, row.id.clone(), new_duration));
                    } else if bar_resp.dragged() {
                        let delta = bar_resp.drag_delta().x / pps;
                        let max_start = (scene_duration - 0.2).max(0.0);
                        let new_start = (start + delta).clamp(0.0, max_start);
                        move_to = Some((row.kind, row.id.clone(), new_start));
                    }
                }

                // Empty lanes still scrub on click.
                let tracks_rect = Rect::from_min_max(
                    egui::pos2(lane_left, origin.y + RULER_H),
                    egui::pos2(lane_right, origin.y + content_h),
                );
                let tracks_resp = ui.interact(
                    tracks_rect,
                    egui::Id::new(("tl_tracks", self.scene_index)),
                    Sense::click_and_drag(),
                );
                if tracks_resp.clicked() || tracks_resp.dragged() {
                    if let Some(pos) = tracks_resp.interact_pointer_pos() {
                        scrub_to = Some(((pos.x - lane_left) / pps).clamp(0.0, scene_duration));
                    }
                }

                // Ruler scrub.
                let ruler_resp = ui.interact(
                    Rect::from_min_max(
                        egui::pos2(lane_left, origin.y),
                        egui::pos2(lane_right, origin.y + RULER_H),
                    ),
                    egui::Id::new("tl_ruler"),
                    Sense::click_and_drag(),
                );
                if (ruler_resp.clicked() || ruler_resp.dragged())
                    && tracks_resp.hovered() == false
                {
                    if let Some(pos) = ruler_resp.interact_pointer_pos() {
                        scrub_to = Some(((pos.x - lane_left) / pps).clamp(0.0, scene_duration));
                    }
                }

                // Playhead.
                let px = lane_left + local_time * pps;
                painter.line_segment(
                    [
                        egui::pos2(px, origin.y + 2.0),
                        egui::pos2(px, content_rect.max.y),
                    ],
                    Stroke::new(1.5, ACCENT),
                );
                let head = Rect::from_center_size(
                    egui::pos2(px, origin.y + 5.0),
                    Vec2::new(10.0, 9.0),
                );
                painter.rect_filled(head, 2.0, ACCENT);

                if rows.is_empty() {
                    painter.text(
                        egui::pos2(lane_left + 16.0, origin.y + RULER_H + 20.0),
                        egui::Align2::LEFT_TOP,
                        "Add characters, props and sounds to see tracks here.",
                        FontId::proportional(12.0),
                        MUTED,
                    );
                }
            });

        if let Some(t) = scrub_to {
            self.time = scene_start + t;
            self.playing = false;
            self.stage_dirty = true;
        }
        if let Some(sel) = select {
            self.selected = sel;
        }
        if let Some((kind, id, start)) = move_to {
            self.set_object_start(kind, &id, start);
        }
        if let Some((kind, id, duration)) = resize_to {
            self.set_object_duration(kind, &id, duration);
        }
    }
}

fn format_seconds(t: f32) -> String {
    if t >= 10.0 {
        format!("{t:.0}s")
    } else {
        format!("{t:.1}s")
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
