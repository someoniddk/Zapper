//! The timeline: the whole movie with its scenes, voices and sounds, all to
//! the same scale. The objects of the open scene can be listed underneath.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, Vec2,
};
use zapper_audio::AudioMixer;
use zapper_core::{Project, Scene, SoundClip, SpeechCue};

use crate::app::{bubble_kind_name, truncate, Selection, ZapperApp};
use crate::edit::{self, Edge, FRAME, SHORTEST_SCENE};
use crate::icons::{self, Icon};
use crate::stage_ui::AddScene;
use crate::theme::{self, CARD, MUTED, PANEL, PANEL_ALT, TEAL, TEAL_LIGHT, TEXT};
use crate::thumbs::Source;
use crate::waves::{WaveSource, RATE};

const GUTTER: f32 = 46.0;
const LONGEST_SCENE: f32 = 240.0;
const RULER_H: f32 = 22.0;
const SCENE_H: f32 = 66.0;
const VOICE_H: f32 = 26.0;
const ROW_H: f32 = 24.0;
/// Sound rows that are always there.
const SOUND_ROWS: usize = 3;

pub(crate) const PANEL_HEIGHT: f32 =
    RULER_H + SCENE_H + VOICE_H + ROW_H * (SOUND_ROWS + 1) as f32 + 16.0;

const VOICE: Color32 = Color32::from_rgb(86, 140, 52);
const SOUND: Color32 = Color32::from_rgb(34, 112, 146);
/// Sound effects are purple, music is blue.
const EFFECT_SOUND: Color32 = Color32::from_rgb(112, 78, 160);

/// Pictures of the scenes, redrawn shortly after a scene changes.
#[derive(Default)]
pub(crate) struct SceneCards {
    /// What each scene looked like when last checked.
    keys: Vec<String>,
    checked: Option<Instant>,
    /// The last finished picture of each scene, by scene id.
    shown: HashMap<String, (String, TextureHandle)>,
}

/// A drag on the timeline, with the value it started from.
pub(crate) struct Grabbed {
    id: egui::Id,
    value: f32,
    x: f32,
    held: Held,
}

/// What is dragged, as it was before. Every step starts from it again, so a
/// long drag loses nothing.
#[derive(Clone, Default)]
pub(crate) enum Held {
    #[default]
    Nothing,
    Scene(Box<Scene>),
    Sound(Box<SoundClip>),
    Line(Box<SpeechCue>),
}

/// Where the timeline is in the window.
#[derive(Clone, Copy)]
pub(crate) struct Lanes {
    rect: Rect,
    left: f32,
    zoom: f32,
}

impl Default for Lanes {
    fn default() -> Self {
        Self {
            rect: Rect::NOTHING,
            left: 0.0,
            zoom: 1.0,
        }
    }
}

/// A bar of an object in the open scene.
struct ObjectBar {
    what: Selection,
    name: String,
    start: f32,
    duration: f32,
    color: Color32,
}

#[cfg(test)]
pub(crate) fn object_bar_id(what: &Selection) -> egui::Id {
    bar_id("object", &format!("{what:?}"))
}

/// The diamond of keyframe `i` of an object.
pub(crate) fn key_diamond_id(what: &Selection, i: usize) -> egui::Id {
    bar_id("key", &format!("{i} {what:?}"))
}

pub(crate) fn bar_id(kind: &str, id: &str) -> egui::Id {
    egui::Id::new(("timeline", kind, id))
}

impl ZapperApp {
    /// The moment under a point of the window, if it is on the timeline.
    pub(crate) fn timeline_time_at(&self, pos: Pos2) -> Option<f32> {
        let l = self.lanes;
        (l.rect.contains(pos) && pos.x >= l.rect.left() + GUTTER)
            .then(|| edit::snapped(((pos.x - l.left) / l.zoom).max(0.0)))
    }

    /// `value` plus however far the pointer dragged since the press.
    fn dragged_value(&mut self, ui: &egui::Ui, r: &egui::Response, value: f32) -> Option<f32> {
        self.dragged(ui, r, value, |_| Held::Nothing).map(|(now, _)| now)
    }

    fn dragged(
        &mut self,
        ui: &egui::Ui,
        r: &egui::Response,
        value: f32,
        hold: impl FnOnce(&Project) -> Held,
    ) -> Option<(f32, Held)> {
        let zoom = self.timeline_zoom;
        let pointer = ui.input(|i| i.pointer.latest_pos())?.x;
        if r.drag_started_by(egui::PointerButton::Primary) {
            let x = ui.input(|i| i.pointer.press_origin()).map_or(pointer, |p| p.x);
            let held = hold(&self.project);
            self.grabbed = Some(Grabbed { id: r.id, value, x, held });
        }
        let grabbed = self.grabbed.as_ref().filter(|g| g.id == r.id)?;
        let now = grabbed.value + (pointer - grabbed.x) / zoom;
        let held = grabbed.held.clone();
        if r.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
            self.grabbed = None;
        }
        Some((edit::snapped(now), held))
    }

    /// Whether a sound belongs to its scene. Music just plays along.
    pub(crate) fn belongs_to_scene(&self, s: &SoundClip) -> bool {
        const SHORT: f32 = 10.0;
        !s.looped && (self.is_effect_sound(&s.asset_id) || s.file.is_some() && s.duration <= SHORT)
    }

    /// A scene with another length, everything in it as fast as before.
    fn resized(&self, mut scene: Scene, length: f32) -> Scene {
        edit::resize(&mut scene, length.min(LONGEST_SCENE), self.stage_size(), |actor, cue| {
            edit::resting_action(&self.project, &self.catalog, actor, cue)
        });
        scene
    }

    /// The shortest a scene can be without cutting something off that is now
    /// heard or seen to its end.
    fn shortest(&self, scene: &Scene) -> f32 {
        let needed = edit::content_end(scene, self.stage_size(), scene.duration, |s| self.belongs_to_scene(s));
        needed.min(scene.duration).max(SHORTEST_SCENE)
    }

    /// Give a scene a length, but not less than what is in it needs.
    pub(crate) fn set_scene_length(&mut self, i: usize, length: f32) {
        let before = self.project.scenes[i].clone();
        let shortest = self.shortest(&before);
        if length < shortest - 0.001 {
            self.set_status(format!(
                "This scene needs {shortest:.2} s for what is in it. Hold Shift and drag its end to cut things off."
            ));
        }
        self.project.scenes[i] = self.resized(before, length.max(shortest));
        self.mark_dirty();
    }

    /// Make a scene longer if something in it ends at `end` seconds.
    pub(crate) fn make_room(&mut self, i: usize, end: f32) {
        let end = (end / edit::SNAP - 0.01).ceil() * edit::SNAP;
        if end > self.project.scenes[i].duration + 0.001 {
            let scene = self.project.scenes[i].clone();
            self.project.scenes[i] = self.resized(scene, end);
            self.mark_dirty();
        }
    }

    /// A sound may go on into the next scene, but not be cut off by the end of
    /// the movie.
    fn make_room_for_sound(&mut self, id: &str) {
        let Some((s, n)) = edit::find_sound(&self.project, id) else { return };
        let sound = &self.project.scenes[s].sounds[n];
        if self.belongs_to_scene(sound) {
            let last = self.project.scenes.len() - 1;
            let end = self.project.scene_start(s) + sound.start + sound.duration;
            self.make_room(last, end - self.project.scene_start(last));
        }
    }

    /// The two edges of a bar, if it is long enough to have them.
    fn edges(&self, ui: &egui::Ui, bar: Rect, kind: &str, id: &str) -> [(Edge, egui::Response); 2] {
        let reach = (bar.width() * 0.3).min(7.0);
        let left = bar.with_max_x(bar.left() + reach);
        let right = bar.with_min_x(bar.right() - reach);
        let grips = [(Edge::Left, left, "start"), (Edge::Right, right, "end")];
        grips.map(|(edge, spot, name)| {
            let r = ui.interact(spot, bar_id(&format!("{kind}_{name}"), id), Sense::drag());
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                ui.painter().rect_filled(spot.intersect(bar.shrink(1.0)), 1.0, Color32::from_white_alpha(150));
            }
            (edge, r)
        })
    }

    /// The classic bubble with the times of what is being changed.
    fn time_bubble(&self, ui: &egui::Ui, x: f32, top: f32, start: f32, duration: f32, note: &str) {
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("time_bubble"));
        let painter = ui.ctx().layer_painter(layer);
        let clock = zapper_core::format_time;
        let mut text = format!(
            "Start time: {}\nDuration: {}\nEnd time: {}",
            clock(start),
            clock(duration),
            clock(start + duration)
        );
        if !note.is_empty() {
            text = format!("{text}\n{note}");
        }
        let text = painter.layout_no_wrap(text, FontId::proportional(12.0), TEXT);
        let size = text.size() + Vec2::splat(12.0);
        let window = ui.ctx().screen_rect();
        let left = (x - size.x * 0.5).clamp(window.left() + 4.0, (window.right() - size.x - 4.0).max(4.0));
        let rect = Rect::from_min_size(egui::pos2(left, top - size.y - 8.0), size);
        painter.rect_filled(rect, 3.0, theme::TRAY_ON);
        painter.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, TEAL_LIGHT), StrokeKind::Inside);
        painter.galley(rect.min + Vec2::splat(6.0), text, TEXT);
        let line = [egui::pos2(x, top - 8.0), egui::pos2(x, self.lanes.rect.bottom())];
        painter.line_segment(line, Stroke::new(1.0_f32, TEAL_LIGHT));
    }

    /// Length of a sound's file, once its waveform has been measured.
    fn wave_length(&mut self, key: &str) -> Option<f32> {
        self.waves.ready(key).map(|w| w.len() as f32 / RATE)
    }

    pub(crate) fn timeline_ui(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let total = self.duration();
        let full = ui.available_rect_before_wrap();
        // An imported movie can be minutes long; leave room to add to it.
        let zoom = self.timeline_zoom;
        let sounds = self.sound_rows();
        let objects = self.object_bars();
        let sound_rows = sounds.iter().map(|s| s.row + 1).max().unwrap_or(0).max(SOUND_ROWS);
        let width = (total * zoom + SCENE_H * 2.5).max(full.width() - GUTTER);
        let height = (RULER_H + SCENE_H + VOICE_H + ROW_H * (sound_rows + objects.len()) as f32)
            .max(full.height() - 12.0);

        let follow = self.playing && self.play_clock.is_some();
        let mut area = egui::ScrollArea::both()
            .id_salt("timeline")
            .auto_shrink([false, false]);
        if follow {
            // Keep the playhead in sight.
            let x = self.time * zoom;
            let shown = full.width() - GUTTER - 60.0;
            let from = (self.lanes.rect.left() + GUTTER - self.lanes.left).max(0.0);
            if x < from || x > from + shown {
                area = area.horizontal_scroll_offset((x - 40.0).max(0.0));
            }
        }
        area.show(ui, |ui| {
            let (content, _) =
                ui.allocate_exact_size(Vec2::new(GUTTER + width, height), Sense::hover());
            let clip = ui.clip_rect();
            let left = content.left() + GUTTER;
            self.lanes = Lanes {
                rect: clip,
                left,
                zoom,
            };
            let lanes_clip = clip.with_min_x(clip.left() + GUTTER);
            let y_scene = content.top() + RULER_H;
            let y_voice = y_scene + SCENE_H;
            let y_sound = y_voice + VOICE_H;
            let y_object = y_sound + ROW_H * sound_rows as f32;

            let painter = ui.painter().clone();
            painter.rect_filled(clip, 0.0, PANEL);
            let mut rows = vec![(y_scene, SCENE_H), (y_voice, VOICE_H)];
            rows.extend((0..sound_rows).map(|i| (y_sound + ROW_H * i as f32, ROW_H)));
            rows.extend((0..objects.len()).map(|i| (y_object + ROW_H * i as f32, ROW_H)));
            for (y, h) in &rows {
                let row = Rect::from_min_max(
                    egui::pos2(clip.left(), *y),
                    egui::pos2(clip.right(), y + h - 1.0),
                );
                painter.rect_filled(row, 0.0, Color32::from_rgb(20, 25, 37));
            }

            // Clicking anything empty moves the playhead. Bars come later, so
            // they are on top and keep their own clicks.
            let lanes = Rect::from_min_max(
                egui::pos2(lanes_clip.left(), content.top()),
                egui::pos2(clip.right(), content.bottom()),
            );
            let scrub = ui.interact(lanes, bar_id("scrub", ""), Sense::click_and_drag());
            if scrub.clicked() || scrub.dragged_by(egui::PointerButton::Primary) {
                if let Some(pos) = scrub.interact_pointer_pos() {
                    let time = ((pos.x - left) / zoom).clamp(0.0, (total - FRAME * 0.5).max(0.0));
                    if scrub.clicked() && pos.y > y_scene {
                        self.selected = Selection::None;
                    }
                    self.scrub_to(time);
                }
            }

            ui.scope(|ui| {
                ui.set_clip_rect(lanes_clip);
                let painter = ui.painter().clone();
                self.ruler(&painter, content.top(), left, lanes_clip);
                // Scene borders run through all the tracks.
                let mut x = left;
                for scene in &self.project.scenes {
                    x += scene.duration * zoom;
                    let line = [egui::pos2(x, y_voice), egui::pos2(x, content.bottom())];
                    painter.line_segment(line, Stroke::new(1.0_f32, Color32::from_rgb(46, 56, 80)));
                }
                self.scene_tiles(ui, left, y_scene, lanes_clip);
                self.voice_bars(ui, left, y_voice, lanes_clip);
                self.sound_bars(ui, left, y_sound, lanes_clip, &sounds);
                self.object_rows(ui, left, y_object, &objects);
                let x = left + self.time * zoom;
                let line = [egui::pos2(x, content.top()), egui::pos2(x, content.bottom())];
                painter.line_segment(line, Stroke::new(1.5_f32, theme::ACCENT));
                let top = egui::pos2(x, content.top());
                let head = [(-6.0, 0.0), (6.0, 0.0), (6.0, 8.0), (0.0, 14.0), (-6.0, 8.0)];
                painter.add(egui::Shape::convex_polygon(
                    head.iter().map(|(dx, dy)| top + Vec2::new(*dx, *dy)).collect(),
                    theme::ACCENT,
                    Stroke::NONE,
                ));
            });

            // The icons stay put while the lanes scroll.
            let gutter = clip.with_max_x(clip.left() + GUTTER);
            painter.rect_filled(gutter, 0.0, PANEL_ALT);
            let icon = |icon: Icon, y: f32, h: f32| {
                let center = egui::pos2(gutter.center().x, y + h * 0.5);
                icons::paint(&painter, icon, Rect::from_center_size(center, Vec2::splat(15.0)), MUTED);
            };
            icon(Icon::Film, y_scene, SCENE_H);
            icon(Icon::Mic, y_voice, VOICE_H);
            for i in 0..sound_rows {
                icon(Icon::Sound, y_sound + ROW_H * i as f32, ROW_H);
            }
            for (i, bar) in objects.iter().enumerate() {
                let kind = match bar.what {
                    Selection::Actor(_) => Icon::Character,
                    Selection::Bubble(_) => Icon::Text,
                    Selection::Effect(_) => Icon::Effect,
                    _ => Icon::Prop,
                };
                icon(kind, y_object + ROW_H * i as f32, ROW_H);
            }
            let gear = Rect::from_min_size(gutter.min, Vec2::new(GUTTER, RULER_H));
            ui.scope_builder(egui::UiBuilder::new().max_rect(gear), |ui| self.timeline_menu(ui, full));
        });
    }

    fn timeline_menu(&mut self, ui: &mut egui::Ui, full: Rect) {
        let menu = ui.menu_button("       ", |ui| {
            ui.set_min_width(210.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(RichText::new("Zoom").color(MUTED));
            ui.add(
                egui::Slider::new(&mut self.timeline_zoom, 4.0..=240.0)
                    .logarithmic(true)
                    .show_value(false),
            );
            if ui.button("Show the whole video").clicked() {
                let room = full.width() - GUTTER - SCENE_H * 1.6;
                self.timeline_zoom = (room / self.duration()).clamp(4.0, 240.0);
                ui.close_menu();
            }
            ui.separator();
            ui.checkbox(&mut self.timeline_objects, "List every object of the scene");
            ui.separator();
            let help = "A scene stays long enough for its sounds, effects and lines. \
                        Hold Shift while dragging its end to cut them off.";
            ui.label(RichText::new(help).size(11.0).color(MUTED));
        });
        let rect = menu.response.rect;
        ui.painter().rect_filled(rect, 0.0, PANEL_ALT);
        let gear = Rect::from_center_size(rect.center() - Vec2::new(5.0, 0.0), Vec2::splat(15.0));
        icons::paint(ui.painter(), Icon::Gear, gear, TEXT);
        let down = Rect::from_center_size(rect.center() + Vec2::new(10.0, 0.0), Vec2::splat(9.0));
        icons::paint(ui.painter(), Icon::Down, down, MUTED);
        menu.response.on_hover_text("Timeline options");
    }

    fn scrub_to(&mut self, time: f32) {
        if (time - self.time).abs() < 0.0005 {
            return;
        }
        let scene = self.project.scene_at(time).map_or(0, |(i, _)| i);
        if scene != self.scene_index {
            self.scene_index = scene;
            self.selected = Selection::None;
        }
        self.seek(time);
    }

    fn ruler(&self, painter: &Painter, top: f32, left: f32, clip: Rect) {
        let band = Rect::from_min_size(egui::pos2(clip.left(), top), Vec2::new(clip.width(), RULER_H));
        painter.rect_filled(band, 0.0, PANEL_ALT);
        let zoom = self.timeline_zoom;
        let major = [1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 300.0]
            .into_iter()
            .find(|s| s * zoom >= 60.0)
            .unwrap_or(600.0);
        let small = major / 5.0;
        let first = (((clip.left() - left) / zoom / small).floor()).max(0.0) as usize;
        let last = ((clip.right() - left) / zoom / small).ceil().max(0.0) as usize;
        for i in first..=last {
            let x = left + i as f32 * small * zoom;
            let big = i % 5 == 0;
            let height = if big { 8.0 } else { 4.0 };
            let line = [egui::pos2(x, band.bottom() - height), egui::pos2(x, band.bottom())];
            painter.line_segment(line, Stroke::new(1.0_f32, Color32::from_rgb(74, 86, 112)));
            if big && i > 0 {
                let t = i as f32 * small;
                let text = if t >= 60.0 {
                    crate::tray::clock(t)
                } else {
                    format!("{t:.0}s")
                };
                painter.text(
                    egui::pos2(x, band.top() + 1.0),
                    Align2::CENTER_TOP,
                    text,
                    FontId::proportional(10.5),
                    MUTED,
                );
            }
        }
    }

    // -- Scenes ------------------------------------------------------------

    /// A picture of a scene. While a new one is drawn the last one stays.
    fn scene_card(&mut self, index: usize) -> Option<TextureHandle> {
        let id = self.project.scenes[index].id.clone();
        let key = self.scene_cards.keys.get(index)?.clone();
        if let Some((shown, texture)) = self.scene_cards.shown.get(&id) {
            if *shown == key {
                return Some(texture.clone());
            }
        }
        let (store, catalog) = (self.project_store(), self.catalog.clone());
        let project = &self.project;
        let ready = self.thumbs.get(&key, || {
            let one = Project {
                scenes: vec![project.scenes[index].clone()],
                ..project.clone()
            };
            Some(Source::Scene(Box::new(one), store, catalog))
        });
        if let Some(texture) = ready {
            self.thumbs.forget(&key);
            self.scene_cards.shown.insert(id, (key, texture.clone()));
            return Some(texture);
        }
        self.scene_cards.shown.get(&id).map(|(_, t)| t.clone())
    }

    /// Notice scenes that changed, a few times a second at most.
    fn check_scene_cards(&mut self, ctx: &egui::Context) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        const EVERY: Duration = Duration::from_millis(300);
        let scenes = self.project.scenes.len();
        let fresh = self.scene_cards.keys.len() == scenes
            && self.scene_cards.checked.is_some_and(|t| t.elapsed() < EVERY);
        if fresh {
            // Look once more after the last change.
            if ctx.input(|i| !i.events.is_empty()) {
                ctx.request_repaint_after(EVERY);
            }
            return;
        }
        let mut cast = DefaultHasher::new();
        serde_json::to_string(&self.project.cast).unwrap_or_default().hash(&mut cast);
        (&self.project.theme_id, &self.project.assets_root).hash(&mut cast);
        let cast = cast.finish();
        self.scene_cards.keys = self
            .project
            .scenes
            .iter()
            .map(|s| {
                let mut h = DefaultHasher::new();
                let look = (&s.background, &s.camera, &s.actors, &s.props, &s.bubbles, &s.effects);
                serde_json::to_string(&look).unwrap_or_default().hash(&mut h);
                format!("scene:{cast:x}:{:016x}", h.finish())
            })
            .collect();
        self.scene_cards.checked = Some(Instant::now());
        let project = &self.project;
        self.scene_cards
            .shown
            .retain(|id, _| project.scenes.iter().any(|s| s.id == *id));
    }

    fn scene_tiles(&mut self, ui: &mut egui::Ui, left: f32, top: f32, clip: Rect) {
        self.check_scene_cards(ui.ctx());
        let zoom = self.timeline_zoom;
        let mut start = 0.0;
        let mut resize = None;
        let mut drop_at = None;
        let count = self.project.scenes.len();
        for i in 0..count {
            let (id, duration) = {
                let s = &self.project.scenes[i];
                (s.id.clone(), s.duration)
            };
            let tile = Rect::from_min_size(
                egui::pos2(left + start * zoom, top + 2.0),
                Vec2::new((duration * zoom - 1.0).max(3.0), SCENE_H - 5.0),
            );
            start += duration;
            if tile.right() < clip.left() || tile.left() > clip.right() {
                continue;
            }
            let body = ui.interact(tile, bar_id("scene", &id), Sense::click_and_drag());
            let edge = Rect::from_min_max(
                egui::pos2((tile.right() - 7.0).max(tile.center().x), tile.top()),
                tile.right_bottom() + Vec2::new(3.0, 0.0),
            );
            let end = ui.interact(edge, bar_id("scene_end", &id), Sense::drag());
            let on = i == self.scene_index;
            let painter = ui.painter().clone();
            painter.rect_filled(tile, 2.0, CARD);
            if let Some(texture) = self.scene_card(i) {
                let size = texture.size_vec2();
                let picture = Vec2::new(tile.height() * size.x / size.y, tile.height());
                let inner = painter.with_clip_rect(tile.intersect(clip));
                let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
                let center = if picture.x > tile.width() {
                    tile.left_center() + Vec2::new(picture.x * 0.5, 0.0)
                } else {
                    // In sight even when a long scene is scrolled.
                    let half = picture.x * 0.5;
                    let seen = tile.intersect(clip).center().x;
                    egui::pos2(seen.clamp(tile.left() + half, tile.right() - half), tile.center().y)
                };
                inner.image(texture.id(), Rect::from_center_size(center, picture), uv, Color32::WHITE);
            }
            let (color, width) = match (on, body.hovered()) {
                (true, _) => (TEAL_LIGHT, 2.5_f32),
                (_, true) => (theme::ACCENT, 1.5),
                _ => (Color32::from_rgb(58, 68, 92), 1.0),
            };
            painter.rect_stroke(tile, 2.0, Stroke::new(width, color), StrokeKind::Inside);
            if tile.width() > 15.0 {
                let number = format!("{}", i + 1);
                let badge = Vec2::new(8.0 + 6.5 * number.len() as f32, 14.0);
                let badge = Rect::from_min_size(tile.min, badge);
                painter.rect_filled(badge, 2.0, if on { TEAL } else { Color32::from_rgb(58, 68, 92) });
                painter.text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    number,
                    FontId::proportional(10.5),
                    Color32::WHITE,
                );
            }
            if end.hovered() || end.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                let grip = Rect::from_min_max(egui::pos2(tile.right() - 4.0, tile.top()), tile.max);
                painter.rect_filled(grip, 1.0, TEAL_LIGHT);
            }
            let hold = |p: &Project| Held::Scene(Box::new(p.scenes[i].clone()));
            if let Some((length, Held::Scene(before))) = self.dragged(ui, &end, duration, hold) {
                resize = Some((i, length.clamp(SHORTEST_SCENE, LONGEST_SCENE), before));
            }
            if body.clicked() {
                self.go_to_scene(i);
            }
            if body.double_clicked() {
                self.selected = Selection::Scene;
            }
            if body.secondary_clicked() && !on {
                self.go_to_scene(i);
            }
            if body.dragged_by(egui::PointerButton::Primary) || body.drag_stopped_by(egui::PointerButton::Primary) {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    drop_at = Some((i, pos.x, body.drag_stopped()));
                }
            }
            body.context_menu(|ui| self.scene_menu(ui, i));
            if self.project.scenes.len() != count {
                // The menu added or deleted a scene: the rest has moved.
                ui.ctx().request_repaint();
                return;
            }
            let name = self.project.scenes.get(i).map(|s| s.name.clone()).unwrap_or_default();
            if !end.hovered() && !end.dragged() {
                body.on_hover_text(format!("{name} · {duration:.2} s"));
            }
        }
        // The classic green plus after the last scene.
        let plus = Rect::from_min_size(
            egui::pos2(left + start * zoom + 4.0, top + 2.0),
            Vec2::new(SCENE_H, SCENE_H - 5.0),
        );
        let add = ui
            .interact(plus, bar_id("add_scene", ""), Sense::click())
            .on_hover_text("Add a scene");
        ui.painter().rect_filled(plus, 2.0, PANEL_ALT);
        let hatch = ui.painter().with_clip_rect(plus.intersect(ui.clip_rect()));
        let faint = Stroke::new(1.0_f32, Color32::from_rgb(52, 60, 80));
        for i in 0..(2.0 * plus.width() / 7.0) as usize + 1 {
            let x = plus.left() + i as f32 * 7.0;
            hatch.line_segment([egui::pos2(x, plus.top()), egui::pos2(x - plus.height(), plus.bottom())], faint);
        }
        let fill = if add.hovered() { TEAL_LIGHT } else { TEAL };
        ui.painter().circle_filled(plus.center(), 15.0, fill);
        let mark = Rect::from_center_size(plus.center(), Vec2::splat(17.0));
        icons::paint(ui.painter(), Icon::Plus, mark, Color32::WHITE);
        if add.clicked() {
            self.add_scene(self.project.scenes.len() - 1, AddScene::Continue);
        }
        if let Some((from, x, dropped)) = drop_at {
            // The gap closest to the pointer.
            let mut gap = 0;
            let mut at = left;
            let mut edge = left;
            for (i, s) in self.project.scenes.iter().enumerate() {
                if x > at + s.duration * zoom * 0.5 {
                    gap = i + 1;
                    edge = at + s.duration * zoom;
                }
                at += s.duration * zoom;
            }
            let line = Rect::from_center_size(egui::pos2(edge, top + SCENE_H * 0.5), Vec2::new(4.0, SCENE_H));
            ui.painter().rect_filled(line, 1.0, theme::ACCENT);
            if dropped {
                let to = if gap > from { gap - 1 } else { gap };
                self.move_scene(from, to);
            }
        }
        if let Some((i, length, before)) = resize {
            let crop = ui.input(|i| i.modifiers.shift);
            let shortest = self.shortest(&before);
            let held_back = !crop && length < shortest - 0.001;
            let length = if crop { length } else { length.max(shortest) };
            let changed = (self.project.scenes[i].duration - length).abs() > 0.001;
            if changed || crop && self.grabbed.is_some() {
                self.project.scenes[i] = self.resized(*before, length);
                self.scene_index = i;
                self.seek(self.project.scene_start(i));
            }
            if self.grabbed.is_some() {
                let from = self.project.scene_start(i);
                let note = match (crop, held_back) {
                    (true, _) => "Cut off",
                    (_, true) => "Shift: shorter, cut things off",
                    _ => "",
                };
                self.time_bubble(ui, left + (from + length) * zoom, top, from, length, note);
            }
        }
    }

    /// The classic right-click menu of a scene.
    pub(crate) fn scene_menu(&mut self, ui: &mut egui::Ui, i: usize) {
        ui.set_min_width(170.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        let scenes = self.project.scenes.len();
        if i >= scenes {
            ui.close_menu();
            return;
        }
        let scene_copied = matches!(self.clipboard, Some(edit::Copied::Scene(_)));
        let item = |ui: &mut egui::Ui, name: &str, enabled: bool| {
            let hit = ui
                .add_enabled(enabled, egui::Button::new(name).frame(false).min_size(Vec2::new(160.0, 22.0)))
                .clicked();
            if hit {
                ui.close_menu();
            }
            hit
        };
        if item(ui, "Copy", true) {
            self.clipboard = Some(edit::Copied::Scene(Box::new(self.project.scenes[i].clone())));
            ui.ctx().copy_text(crate::app::CLIP_TEXT.into());
            self.set_status("Scene copied.");
        }
        if item(ui, "Insert Before", scene_copied) {
            self.insert_copied_scene(i);
        }
        if item(ui, "Insert After", scene_copied) {
            self.insert_copied_scene(i + 1);
        }
        if item(ui, "Delete", scenes > 1) {
            self.delete_scene(i);
            return;
        }
        if item(ui, "Clear", true) {
            self.clear_scene(i);
        }
        ui.separator();
        if item(ui, "Scene Settings", true) {
            self.go_to_scene(i);
            self.selected = Selection::Scene;
        }
        ui.menu_button("Duration", |ui| {
            let mut pick = None;
            let scene = &self.project.scenes[i];
            let everything =
                edit::content_end(scene, self.stage_size(), f32::INFINITY, |s| self.belongs_to_scene(s));
            for (name, end) in [
                ("Fit to all scene content", everything),
                ("Fit to speech duration", edit::speech_end(scene)),
            ] {
                if ui.add_enabled(end > 0.0, egui::Button::new(name)).clicked() {
                    pick = Some((end, true));
                    ui.close_menu();
                }
            }
            ui.separator();
            for seconds in [1.0, 2.0, 4.0, 6.0, 10.0, 20.0] {
                let name = if seconds == 1.0 { "1 sec".to_string() } else { format!("{seconds} secs") };
                if ui.button(name).clicked() {
                    pick = Some((seconds, false));
                    ui.close_menu();
                }
            }
            if let Some((seconds, exactly)) = pick {
                if exactly {
                    self.project.scenes[i] = self.resized(self.project.scenes[i].clone(), seconds);
                } else {
                    self.set_scene_length(i, seconds);
                }
                self.go_to_scene(i);
            }
        });
        if edit::has_speeds(&self.project.scenes[i]) && item(ui, "Normal animation speed", true) {
            edit::normal_speeds(&mut self.project.scenes[i]);
            self.go_to_scene(i);
        }
        if item(ui, "Preview from here", true) {
            self.open_preview(self.project.scene_start(i));
        }
    }

    // -- Voices and sounds -------------------------------------------------

    fn voice_bars(&mut self, ui: &mut egui::Ui, left: f32, top: f32, clip: Rect) {
        let zoom = self.timeline_zoom;
        let mut moved = None;
        let mut cropped = None;
        let mut pick = None;
        let mut menu = None;
        let mut start = 0.0;
        for (s, scene) in self.project.scenes.clone().iter().enumerate() {
            for actor in &scene.actors {
                for (n, cue) in actor.speech.iter().enumerate() {
                    let at = start + actor.start + cue.time;
                    let bar = Rect::from_min_size(
                        egui::pos2(left + at * zoom, top + 2.0),
                        Vec2::new((cue.duration * zoom).max(5.0), VOICE_H - 5.0),
                    );
                    if bar.right() < clip.left() || bar.left() > clip.right() {
                        continue;
                    }
                    let id = bar_id("voice", &format!("{}:{}:{n}", scene.id, actor.id));
                    let r = ui.interact(bar, id, Sense::click_and_drag());
                    let on = s == self.scene_index && self.selected == Selection::Actor(actor.id.clone());
                    let wave = self.waves.get(&cue.voice_key(), || {
                        Some(match &cue.audio_file {
                            Some(file) => WaveSource::File(file.into()),
                            None => WaveSource::Speech(Box::new(cue.clone())),
                        })
                    });
                    let whole = wave.as_ref().map(|w| w.len() as f32 / RATE);
                    let wave = wave.as_deref().map(|w| (from_second(w, cue.trim), false));
                    paint_bar(&ui.painter().with_clip_rect(clip), bar, VOICE, on, &cue.text, wave, zoom);
                    let key = format!("{}:{}:{n}", scene.id, actor.id);
                    for (edge, grip) in self.edges(ui, bar, "voice", &key) {
                        let value = cue.time + if edge == Edge::Right { cue.duration } else { 0.0 };
                        let hold = |_: &Project| Held::Line(Box::new(cue.clone()));
                        if let Some((at, Held::Line(before))) = self.dragged(ui, &grip, value, hold) {
                            let line = cropped_line(*before, edge, at, whole);
                            let from = start + actor.start + line.time;
                            let x = if edge == Edge::Left { from } else { from + line.duration };
                            self.time_bubble(ui, left + x * zoom, top, from, line.duration, "Crop");
                            cropped = Some((s, actor.id.clone(), n, line));
                        }
                    }
                    if r.clicked() {
                        pick = Some((s, actor.id.clone()));
                    }
                    if let Some(time) = self.dragged_value(ui, &r, cue.time) {
                        moved = Some((s, actor.id.clone(), n, time.max(0.0)));
                    }
                    r.context_menu(|ui| {
                        if let Some(choice) = line_menu(ui, cue) {
                            menu = Some((s, actor.id.clone(), n, choice));
                            ui.close_menu();
                        }
                    });
                    r.on_hover_text(format!("{}: {}", actor.name, cue.text));
                }
            }
            start += scene.duration;
        }
        if let Some((s, id)) = pick {
            self.go_to_scene(s);
            self.selected = Selection::Actor(id);
            self.panel_tab = crate::app::PanelTab::Voice;
        }
        if let Some((s, id, n, line)) = cropped {
            if let Some(cue) = self.project.scenes[s].actor_mut(&id).and_then(|a| a.speech.get_mut(n)) {
                *cue = line;
            }
            self.mark_dirty();
            if self.grabbed.is_none() {
                self.make_room(s, edit::speech_end(&self.project.scenes[s]));
            }
        }
        if let Some((s, id, n, choice)) = menu {
            self.do_to_line(ui.ctx(), s, &id, n, choice);
        }
        if let Some((s, id, n, time)) = moved {
            if let Some(cue) = self.project.scenes[s].actor_mut(&id).and_then(|a| a.speech.get_mut(n)) {
                cue.time = time;
            }
            self.mark_dirty();
            if self.grabbed.is_none() {
                self.make_room(s, edit::speech_end(&self.project.scenes[s]));
            }
        }
    }

    /// Every sound of the movie with the row it fits in.
    fn sound_rows(&self) -> Vec<SoundBar> {
        let mut out: Vec<SoundBar> = Vec::new();
        let mut start = 0.0;
        for scene in &self.project.scenes {
            for s in &scene.sounds {
                out.push(SoundBar {
                    id: s.id.clone(),
                    start: start + s.start,
                    duration: s.duration.max(FRAME),
                    row: 0,
                });
            }
            start += scene.duration;
        }
        assign_rows(&mut out);
        out
    }

    fn sound_bars(&mut self, ui: &mut egui::Ui, left: f32, top: f32, clip: Rect, bars: &[SoundBar]) {
        let zoom = self.timeline_zoom;
        for bar in bars {
            let Some((s, n)) = edit::find_sound(&self.project, &bar.id) else {
                continue;
            };
            let sound = self.project.scenes[s].sounds[n].clone();
            let rect = Rect::from_min_size(
                egui::pos2(left + bar.start * zoom, top + bar.row as f32 * ROW_H + 2.0),
                Vec2::new((bar.duration * zoom).max(6.0), ROW_H - 5.0),
            );
            if rect.right() < clip.left() || rect.left() > clip.right() {
                continue;
            }
            let body = ui.interact(rect, bar_id("sound", &bar.id), Sense::click_and_drag());
            let on = self.selected == Selection::Sound(bar.id.clone());
            let key = sound_key(&sound);
            let (store, catalog) = (self.project_store(), self.catalog.clone());
            let wave = self.waves.get(&key, || {
                let file = sound.file.as_deref();
                AudioMixer::resolve_sound(&store, &catalog, &sound.asset_id, file).map(WaveSource::File)
            });
            let whole = wave.as_ref().map(|w| w.len() as f32 / RATE);
            // A repeating sound goes back to the beginning of its file.
            let turned: Option<Vec<f32>> = wave.as_deref().filter(|_| sound.looped).map(|w| {
                let mut w = w.clone();
                let by = ((sound.trim * RATE) as usize) % w.len().max(1);
                w.rotate_left(by);
                w
            });
            let wave = match (&turned, wave.as_deref()) {
                (Some(w), _) => Some((w.as_slice(), true)),
                (None, Some(w)) => Some((from_second(w, sound.trim), false)),
                _ => None,
            };
            let color = if self.is_effect_sound(&sound.asset_id) { EFFECT_SOUND } else { SOUND };
            paint_bar(&ui.painter().with_clip_rect(clip), rect, color, on, &sound.name, wave, zoom);
            let scene_start = self.project.scene_start(s);
            if body.clicked() {
                self.selected = Selection::Sound(bar.id.clone());
            }
            if let Some(time) = self.dragged_value(ui, &body, bar.start) {
                self.selected = Selection::Sound(bar.id.clone());
                edit::move_sound(&mut self.project, &bar.id, time);
                if self.grabbed.is_none() {
                    self.make_room_for_sound(&bar.id);
                }
            }
            for (edge, grip) in self.edges(ui, rect, "sound", &bar.id) {
                let value = bar.start + if edge == Edge::Right { sound.duration } else { 0.0 };
                let hold = |_: &Project| {
                    let mut before = sound.clone();
                    // Counted from the start of the movie: the beginning may
                    // move into another scene.
                    before.start += scene_start;
                    Held::Sound(Box::new(before))
                };
                if let Some((at, Held::Sound(mut now))) = self.dragged(ui, &grip, value, hold) {
                    edit::crop_sound(&mut now, edge, at, whole);
                    let x = if edge == Edge::Left { now.start } else { now.start + now.duration };
                    self.time_bubble(ui, left + x * zoom, rect.top(), now.start, now.duration, "Crop");
                    if let Some((s, n)) = edit::find_sound(&self.project, &bar.id) {
                        let start = now.start;
                        self.project.scenes[s].sounds[n] = *now;
                        edit::move_sound(&mut self.project, &bar.id, start);
                    }
                    if self.grabbed.is_none() {
                        self.make_room_for_sound(&bar.id);
                    }
                    self.selected = Selection::Sound(bar.id.clone());
                }
            }
            let mut choice = None;
            // Where the menu was opened is where "Play @" and "Split" mean.
            let spot = bar_id("sound_menu_at", &bar.id);
            if body.secondary_clicked() {
                let x = body.interact_pointer_pos().map_or(rect.left(), |p| p.x);
                ui.data_mut(|d| d.insert_temp(spot, ((x - left) / zoom - bar.start).max(0.0)));
            }
            let at = ui.data(|d| d.get_temp::<f32>(spot)).unwrap_or(0.0);
            let playing = self.audition.is_playing(&format!("clip:{}", bar.id));
            body.context_menu(|ui| choice = sound_menu(ui, &sound, at, playing));
            if let Some(choice) = choice {
                self.do_to_sound(ui.ctx(), &bar.id, at, choice);
                return;
            }
            body.on_hover_text(&sound.name);
        }
    }

    // -- Objects of the open scene -----------------------------------------

    /// The selected object, or all of them if the user wants the list.
    fn object_bars(&self) -> Vec<ObjectBar> {
        let scene = self.scene();
        let mut out = Vec::new();
        let mut add = |what: Selection, name: String, start: f32, duration: f32, color: Color32| {
            if self.timeline_objects || self.selected == what {
                out.push(ObjectBar {
                    what,
                    name,
                    start,
                    duration,
                    color,
                });
            }
        };
        for a in &scene.actors {
            let color = Color32::from_rgb(150, 74, 62);
            add(Selection::Actor(a.id.clone()), a.name.clone(), a.start, a.duration, color);
        }
        // The furniture of a background is part of it until it gets a time of
        // its own.
        let own = |p: &&zapper_core::PropObject| {
            !p.attached || p.start > 0.0 || p.duration > 0.0 || p.motion.is_some()
        };
        for p in scene.props.iter().filter(own) {
            let color = Color32::from_rgb(52, 118, 136);
            add(Selection::Prop(p.id.clone()), p.name.clone(), p.start, p.duration, color);
        }
        for b in &scene.bubbles {
            let text = b.text.replace('\n', " ");
            let name = if text.is_empty() { bubble_kind_name(b.kind).to_string() } else { text };
            let color = Color32::from_rgb(78, 104, 150);
            add(Selection::Bubble(b.id.clone()), name, b.start, b.duration, color);
        }
        for e in &scene.effects {
            let name = e.scripted().map_or(e.name.clone(), |s| s.name().to_string());
            let color = Color32::from_rgb(112, 86, 168);
            add(Selection::Effect(e.id.clone()), name, e.start, e.duration, color);
        }
        out
    }

    fn object_rows(&mut self, ui: &mut egui::Ui, left: f32, top: f32, bars: &[ObjectBar]) {
        let zoom = self.timeline_zoom;
        let start = self.project.scene_start(self.scene_index);
        let length = self.scene().duration;
        let clip = ui.clip_rect();
        for (i, bar) in bars.iter().enumerate() {
            let duration = if bar.duration > 0.0 { bar.duration } else { (length - bar.start).max(0.2) };
            let rect = Rect::from_min_size(
                egui::pos2(left + (start + bar.start) * zoom, top + i as f32 * ROW_H + 2.0),
                Vec2::new((duration * zoom).max(8.0), ROW_H - 5.0),
            );
            let key = format!("{:?}", bar.what);
            let body = ui.interact(rect, bar_id("object", &key), Sense::click_and_drag());
            let on = self.selected == bar.what;
            paint_bar(&ui.painter().with_clip_rect(clip), rect, bar.color, on, &bar.name, None, zoom);
            if body.clicked() {
                self.selected = bar.what.clone();
            }
            if let Some(at) = self.dragged_value(ui, &body, bar.start) {
                let at = at.clamp(0.0, (length - FRAME).max(0.0));
                self.set_start(&bar.what, at);
                if self.grabbed.is_none() && bar.duration > 0.0 {
                    self.make_room(self.scene_index, at + bar.duration);
                }
            }
            for (edge, grip) in self.edges(ui, rect, "object", &key) {
                let value = bar.start + if edge == Edge::Right { duration } else { 0.0 };
                let hold = |p: &Project| Held::Scene(Box::new(p.scenes[self.scene_index].clone()));
                let hold = hold(&self.project);
                if let Some((at, Held::Scene(mut scene))) = self.dragged(ui, &grip, value, |_| hold) {
                    let end = scene.duration;
                    if edge == Edge::Right && at > end + 8.0 / zoom {
                        // Pulled past the end of the scene, it takes the end along.
                        *scene = self.resized(*scene, at);
                    }
                    let at = at.min(scene.duration);
                    edit::drag_edge(&mut scene, &bar.what, edge, at);
                    *self.scene_mut() = *scene;
                    self.selected = bar.what.clone();
                    self.mark_dirty();
                    let (from, to) = self.times_of(&bar.what).unwrap_or((0.0, length));
                    let x = if edge == Edge::Left { from } else { to };
                    let note = if to > length + 0.001 { "The scene gets longer" } else { "" };
                    self.time_bubble(ui, left + (start + x) * zoom, rect.top(), start + from, to - from, note);
                }
            }
            if matches!(bar.what, Selection::Actor(_) | Selection::Prop(_)) {
                // Right-click the bar: a keyframe where it was clicked.
                let spot = body.id.with("menu_time");
                if body.secondary_clicked() {
                    let at = body.interact_pointer_pos().map_or(self.time, |p| (p.x - left) / zoom);
                    ui.ctx().data_mut(|d| d.insert_temp(spot, at));
                }
                let what = bar.what.clone();
                body.context_menu(|ui| {
                    if ui.button("Add keyframe here").clicked() {
                        let at = ui.ctx().data(|d| d.get_temp::<f32>(spot)).unwrap_or(self.time);
                        let clock = start + self.clock_start(&what);
                        edit::add_key(self.scene_mut(), &what, edit::frame_of(at - clock));
                        self.selected = what.clone();
                        self.mark_dirty();
                        ui.close_menu();
                    }
                });
            }
            if on {
                self.key_diamonds(ui, left, start, rect, &bar.what);
            }
            body.on_hover_text(&bar.name);
        }
    }

    /// When the clock of an object's keyframes starts, in the scene.
    pub(crate) fn clock_start(&self, what: &Selection) -> f32 {
        match what {
            Selection::Actor(id) => self.scene().actor(id).map_or(0.0, |a| a.start),
            _ => 0.0,
        }
    }

    /// Keyframes of the selected character or prop, as diamonds on its bar.
    fn key_diamonds(&mut self, ui: &mut egui::Ui, left: f32, scene_start: f32, bar: Rect, what: &Selection) {
        let Some(path) = edit::motion(self.scene(), what).cloned() else { return };
        let zoom = self.timeline_zoom;
        let clock = scene_start + self.clock_start(what);
        for (i, key) in path.keys.iter().enumerate() {
            let center = egui::pos2(left + (clock + key.t) * zoom, bar.center().y);
            let r = ui.interact(Rect::from_center_size(center, Vec2::splat(14.0)), key_diamond_id(what, i), Sense::click_and_drag());
            let size = if r.hovered() || r.dragged() { 6.5 } else { 5.0 };
            let points = [(0.0, -size), (size, 0.0), (0.0, size), (-size, 0.0)];
            ui.painter().with_clip_rect(ui.clip_rect()).add(egui::Shape::convex_polygon(
                points.iter().map(|(x, y)| center + Vec2::new(*x, *y)).collect(),
                theme::ACCENT,
                Stroke::new(1.0_f32, Color32::WHITE),
            ));
            if let Some(t) = self.dragged_value(ui, &r, key.t) {
                let used = edit::move_key(self.scene_mut(), what, i, t);
                self.mark_dirty();
                let text = format!("Keyframe at {}", zapper_core::format_time(clock + used));
                egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), r.id.with("time"), |ui| ui.label(text));
            }
            if r.clicked() {
                self.scrub_to(clock + key.t);
            }
            r.on_hover_text("Keyframe: drag to change when, right-click for more")
                .context_menu(|ui| {
                    if ui.button("Go to").clicked() {
                        self.scrub_to(clock + key.t);
                        ui.close_menu();
                    }
                    ui.separator();
                    for ease in zapper_core::Ease::ALL {
                        if ui.radio(key.ease == ease, ease.name()).clicked() {
                            edit::set_ease(self.scene_mut(), what, i, ease);
                            self.mark_dirty();
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                    if ui.button("Delete keyframe").clicked() {
                        edit::delete_key(self.scene_mut(), what, i);
                        self.mark_dirty();
                        ui.close_menu();
                    }
                });
        }
    }

    /// When an object of the open scene comes and goes.
    fn times_of(&self, what: &Selection) -> Option<(f32, f32)> {
        let scene = self.scene();
        let (start, duration) = match what {
            Selection::Actor(id) => scene.actor(id).map(|o| (o.start, o.duration)),
            Selection::Prop(id) => scene.props.iter().find(|o| o.id == *id).map(|o| (o.start, o.duration)),
            Selection::Bubble(id) => scene.bubbles.iter().find(|o| o.id == *id).map(|o| (o.start, o.duration)),
            Selection::Effect(id) => scene.effects.iter().find(|o| o.id == *id).map(|o| (o.start, o.duration)),
            _ => None,
        }?;
        Some((start, if duration > 0.0 { start + duration } else { scene.duration }))
    }

    fn set_start(&mut self, what: &Selection, value: f32) {
        let scene = self.scene_mut();
        match what {
            Selection::Actor(id) => {
                if let Some(o) = scene.actor_mut(id) {
                    o.start = value;
                }
            }
            Selection::Prop(id) => {
                if let Some(o) = scene.props.iter_mut().find(|o| o.id == *id) {
                    // Its movement counts from the start of the scene.
                    let by = value - o.start;
                    o.motion.iter_mut().flat_map(|m| &mut m.keys).for_each(|k| k.t += by);
                    o.start = value;
                }
            }
            Selection::Bubble(id) => {
                if let Some(o) = scene.bubbles.iter_mut().find(|o| o.id == *id) {
                    o.start = value;
                }
            }
            Selection::Effect(id) => {
                if let Some(o) = scene.effects.iter_mut().find(|o| o.id == *id) {
                    o.start = value;
                }
            }
            _ => {}
        }
        self.mark_dirty();
    }

    fn is_effect_sound(&self, asset_id: &str) -> bool {
        let found = self.catalog.sounds.iter().find(|s| s.id == asset_id || s.file == asset_id);
        found.is_some_and(|s| s.subtype == "soundeffect")
    }

    fn do_to_sound(&mut self, ctx: &egui::Context, id: &str, at: f32, choice: SoundChoice) {
        let Some((s, n)) = edit::find_sound(&self.project, id) else { return };
        self.selected = Selection::Sound(id.to_string());
        let whole = self.wave_length(&sound_key(&self.project.scenes[s].sounds[n]));
        let movie = self.duration();
        let sound = &mut self.project.scenes[s].sounds[n];
        match choice {
            SoundChoice::Play(from) => {
                let sound = sound.clone();
                self.play_clip(ctx, &sound, from);
                return;
            }
            SoundChoice::Pause => {
                self.audition.stop();
                return;
            }
            SoundChoice::Length(seconds) => {
                let end = sound.start + seconds;
                edit::crop_sound(sound, Edge::Right, end, whole);
            }
            SoundChoice::AllScenes => {
                edit::move_sound(&mut self.project, id, 0.0);
                if let Some((s, n)) = edit::find_sound(&self.project, id) {
                    let sound = &mut self.project.scenes[s].sounds[n];
                    sound.trim = 0.0;
                    edit::crop_sound(sound, Edge::Right, movie, whole);
                }
            }
            SoundChoice::Reset => {
                (sound.trim, sound.looped) = (0.0, false);
                if let Some(whole) = whole {
                    sound.duration = whole;
                }
            }
            SoundChoice::Volume(v) => sound.volume = v,
            SoundChoice::Fade(seconds) => {
                let seconds = seconds.min(sound.duration * 0.5);
                (sound.fade_in, sound.fade_out) = (seconds, seconds);
            }
            SoundChoice::Duplicate => {
                let mut copy = sound.clone();
                copy.id = zapper_core::new_id("sound");
                let id = copy.id.clone();
                self.project.scenes[s].sounds.push(copy);
                self.selected = Selection::Sound(id);
            }
            SoundChoice::Split => {
                let at = sound.start + edit::snapped(at);
                match edit::split_sound(&mut self.project.scenes[s], n, at) {
                    Some(id) => {
                        // The second half belongs to the scene it starts in.
                        let start = self.project.scene_start(s) + at;
                        edit::move_sound(&mut self.project, &id, start);
                    }
                    None => self.set_status("Right-click further from the ends of the sound to split it."),
                }
            }
            SoundChoice::Remove => self.delete_selected(),
        }
        self.mark_dirty();
    }

    /// Listen to a sound as it is cut, starting `from` seconds into it.
    pub(crate) fn play_clip(&mut self, ctx: &egui::Context, sound: &SoundClip, from: f32) {
        let store = self.project_store();
        let file = sound.file.as_deref();
        match AudioMixer::resolve_sound(&store, &self.catalog, &sound.asset_id, file) {
            Some(path) => self.audition.play_clip(&format!("clip:{}", sound.id), path, sound, from, ctx),
            None => self.set_status(format!("The file for {} is missing.", sound.name)),
        }
    }

    fn do_to_line(&mut self, ctx: &egui::Context, s: usize, id: &str, n: usize, choice: LineChoice) {
        let Some(cue) = self.project.scenes[s].actor_mut(id).and_then(|a| a.speech.get_mut(n)) else {
            return;
        };
        match choice {
            LineChoice::Play => {
                let cue = cue.clone();
                self.audition.play_line(&format!("line:{id}:{n}"), &cue, ctx);
                return;
            }
            LineChoice::Change => {
                self.go_to_scene(s);
                self.selected = Selection::Actor(id.to_string());
                self.panel_tab = crate::app::PanelTab::Voice;
                return;
            }
            LineChoice::Volume(v) => cue.volume = v,
            LineChoice::Remove => {
                if let Some(a) = self.project.scenes[s].actor_mut(id) {
                    a.speech.remove(n);
                }
            }
        }
        self.mark_dirty();
    }
}

/// A line of speech with one edge dragged to `at`. Its words stay in place.
fn cropped_line(mut cue: SpeechCue, edge: Edge, at: f32, whole: Option<f32>) -> SpeechCue {
    const SHORTEST: f32 = 3.0 * FRAME;
    let end = cue.time + cue.duration;
    match edge {
        Edge::Left => {
            let first = (cue.time - cue.trim).max(0.0);
            let start = at.clamp(first, (end - SHORTEST).max(first));
            let cut = start - cue.time;
            cue.crop(cut, end - start);
            cue.time = start;
        }
        Edge::Right => {
            let most = whole.map_or(cue.duration, |w| (w - cue.trim).max(SHORTEST));
            let length = (at - cue.time).clamp(SHORTEST, most.max(SHORTEST));
            cue.crop(0.0, length);
        }
    }
    cue
}

/// What is left of a waveform after its first seconds.
fn from_second(wave: &[f32], seconds: f32) -> &[f32] {
    &wave[((seconds.max(0.0) * RATE) as usize).min(wave.len())..]
}

fn sound_key(sound: &SoundClip) -> String {
    format!("sound:{}:{}", sound.asset_id, sound.file.as_deref().unwrap_or(""))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SoundChoice {
    Play(f32),
    Pause,
    Length(f32),
    AllScenes,
    Reset,
    Volume(f32),
    Fade(f32),
    Duplicate,
    Split,
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum LineChoice {
    Play,
    Change,
    Volume(f32),
    Remove,
}

fn volumes(ui: &mut egui::Ui, now: f32) -> Option<f32> {
    let mut pick = None;
    ui.label(RichText::new(format!("Volume level ({:.0}%)", now * 100.0)).color(MUTED));
    for v in [0.1, 0.25, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0] {
        if ui.radio((now - v).abs() < 0.005, format!("{:.0}%", v * 100.0)).clicked() {
            pick = Some(v);
            ui.close_menu();
        }
    }
    pick
}

/// The classic right-click menu of a sound.
fn sound_menu(ui: &mut egui::Ui, sound: &SoundClip, at: f32, playing: bool) -> Option<SoundChoice> {
    ui.set_min_width(170.0);
    let mut pick = None;
    let mut item = |ui: &mut egui::Ui, name: &str, enabled: bool, choice: SoundChoice| {
        if ui.add_enabled(enabled, egui::Button::new(name)).clicked() {
            pick = Some(choice);
            ui.close_menu();
        }
    };
    item(ui, "Play from start", true, SoundChoice::Play(0.0));
    item(ui, &format!("Play @ {at:.1}s"), true, SoundChoice::Play(at));
    item(ui, "Pause", playing, SoundChoice::Pause);
    ui.separator();
    ui.menu_button("Duration", |ui| {
        for s in [1.0, 2.0, 5.0, 10.0, 20.0, 30.0] {
            let name = if s == 1.0 { "1 sec".to_string() } else { format!("{s} secs") };
            item(ui, &name, true, SoundChoice::Length(s));
        }
        ui.separator();
        item(ui, "All scenes", true, SoundChoice::AllScenes);
        item(ui, "Reset", true, SoundChoice::Reset);
    });
    let mut volume = None;
    ui.menu_button("Volume", |ui| {
        volume = volumes(ui, sound.volume);
        ui.separator();
        if sound.fade_in > 0.0 || sound.fade_out > 0.0 {
            item(ui, "Remove Fading", true, SoundChoice::Fade(0.0));
        } else {
            item(ui, "Add Default Fading", true, SoundChoice::Fade(1.0));
        }
    });
    ui.separator();
    item(ui, "Duplicate", true, SoundChoice::Duplicate);
    item(ui, "Split", !sound.looped, SoundChoice::Split);
    item(ui, "Remove", true, SoundChoice::Remove);
    pick.or(volume.map(SoundChoice::Volume))
}

fn line_menu(ui: &mut egui::Ui, cue: &SpeechCue) -> Option<LineChoice> {
    ui.set_min_width(150.0);
    let mut pick = None;
    if ui.button("Play").clicked() {
        pick = Some(LineChoice::Play);
    }
    if ui.button("Voice settings").clicked() {
        pick = Some(LineChoice::Change);
    }
    ui.menu_button("Volume", |ui| {
        if let Some(v) = volumes(ui, cue.volume) {
            pick = Some(LineChoice::Volume(v));
        }
    });
    ui.separator();
    if ui.button("Remove").clicked() {
        pick = Some(LineChoice::Remove);
    }
    pick
}

struct SoundBar {
    id: String,
    start: f32,
    duration: f32,
    row: usize,
}

/// Put every sound in the first row where nothing else plays.
fn assign_rows(bars: &mut [SoundBar]) {
    bars.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut ends: Vec<f32> = Vec::new();
    for bar in bars {
        let row = ends.iter().position(|end| *end <= bar.start + 0.001);
        bar.row = row.unwrap_or(ends.len());
        let end = bar.start + bar.duration;
        match ends.get_mut(bar.row) {
            Some(e) => *e = end,
            None => ends.push(end),
        }
    }
}

/// A coloured bar with a name, and a waveform (and whether it repeats).
fn paint_bar(
    painter: &Painter,
    rect: Rect,
    color: Color32,
    on: bool,
    name: &str,
    wave: Option<(&[f32], bool)>,
    zoom: f32,
) {
    painter.rect_filled(rect, 2.0, color.gamma_multiply(if on { 1.0 } else { 0.75 }));
    if let Some((wave, looped)) = wave.filter(|(w, _)| !w.is_empty()) {
        let seen = rect.intersect(painter.clip_rect());
        let light = Color32::from_white_alpha(105);
        let mut x = seen.left().ceil();
        while x < seen.right() {
            // The loudest moment this column covers.
            let at = |x: f32| ((x - rect.left()) / zoom * RATE) as usize;
            let (from, to) = (at(x), at(x + 2.0).max(at(x) + 1));
            let level = (from..to)
                .filter_map(|i| if looped { wave.get(i % wave.len()) } else { wave.get(i) })
                .fold(0.0_f32, |m, v| m.max(*v));
            let half = (level * (rect.height() * 0.5 - 1.5)).max(0.5);
            let line = [
                egui::pos2(x, rect.center().y - half),
                egui::pos2(x, rect.center().y + half),
            ];
            painter.line_segment(line, Stroke::new(1.0_f32, light));
            x += 2.0;
        }
    }
    let seen = rect.intersect(painter.clip_rect());
    if seen.width() > 26.0 {
        let painter = painter.with_clip_rect(seen);
        let name = truncate(name, ((seen.width() / 6.0) as usize).max(3));
        let text = painter.layout_no_wrap(name, FontId::proportional(11.0), Color32::WHITE);
        let at = seen.left_center() + Vec2::new(6.0, -text.size().y * 0.5);
        if wave.is_some() {
            // Keeps the name readable on top of a busy waveform.
            let plate = Rect::from_min_size(at, text.size()).expand2(Vec2::new(4.0, 1.0));
            painter.rect_filled(plate, 2.0, color.lerp_to_gamma(Color32::BLACK, 0.35));
        }
        painter.galley(at, text, Color32::WHITE);
    }
    let stroke = if on {
        Stroke::new(1.5_f32, Color32::WHITE)
    } else {
        Stroke::new(1.0_f32, Color32::from_black_alpha(110))
    };
    painter.rect_stroke(rect, 2.0, stroke, StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_at_the_same_time_get_their_own_rows() {
        let bar = |id: &str, start, duration| SoundBar {
            id: id.into(),
            start,
            duration,
            row: 9,
        };
        let mut bars = [bar("c", 5.0, 2.0), bar("a", 0.0, 4.0), bar("b", 1.0, 10.0)];
        assign_rows(&mut bars);
        let rows: Vec<(&str, usize)> = bars.iter().map(|b| (b.id.as_str(), b.row)).collect();
        assert_eq!(rows, [("a", 0), ("b", 1), ("c", 0)]);
    }
}
