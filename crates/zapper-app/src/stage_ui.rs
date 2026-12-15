//! The stage: the picture, the green box around the selected object, the faded
//! copy where a movement ends, and the camera's frame.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Painter, Pos2, Rect, RichText, Sense, Shape,
    Stroke, TextureHandle, TextureOptions, UiBuilder, Vec2,
};
use zapper_assets::swf_import::Mat;
use zapper_core::{Project, Scene};
use zapper_render::{BackdropSpot, camera_matrix, StageObject, StageRenderer, StageView, BLEED};

use crate::app::{fit_size, Selection, ZapperApp};
use crate::edit::{self, End, Placement};
use crate::icons::{self, Icon};
use crate::snap::{self, Kind, Snapped, Targets};
use crate::theme::{self, ACCENT, BG, MUTED, SELECT, TEAL_LIGHT};

type Corners = [(f32, f32); 4];

/// What the pointer has hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    Move,
    /// A handle of the box: -1, 0 or 1 across and down.
    Size(f32, f32),
    Turn,
    CameraMove(usize),
    CameraSize(usize),
}

/// A drag in progress. Every frame starts again from the scene as it was, so
/// nothing drifts.
pub(crate) struct StageDrag {
    scene: Scene,
    what: Selection,
    end: End,
    grip: Grip,
    corners: Corners,
    from: (f32, f32),
    targets: Targets,
    snapped: Snapped,
}

/// The faded copy of a moving object.
pub(crate) struct Ghost {
    key: u64,
    texture: TextureHandle,
}

/// Converts between the window and the scene.
#[derive(Clone, Copy)]
pub(crate) struct View {
    /// Where the screen is in the window.
    pub screen: Rect,
    pub scale: f32,
    camera: Mat,
}

impl Default for View {
    fn default() -> Self {
        Self {
            screen: Rect::NOTHING,
            scale: 1.0,
            camera: Mat::IDENTITY,
        }
    }
}

impl View {
    fn to_window(self, (x, y): (f32, f32)) -> Pos2 {
        let (x, y) = self.camera.apply(x, y);
        self.screen.min + Vec2::new(x, y) * self.scale
    }

    fn to_scene(self, p: Pos2) -> (f32, f32) {
        let v = (p - self.screen.min) / self.scale;
        let back = self.camera.inverse().unwrap_or(Mat::IDENTITY);
        back.apply(v.x, v.y)
    }
}

fn object<'a>(scene: &'a Scene, what: &Selection) -> Option<StageObject<'a>> {
    Some(match what {
        Selection::Actor(id) => StageObject::Actor(scene.actor(id)?),
        Selection::Prop(id) => StageObject::Prop(scene.props.iter().find(|p| p.id == *id)?),
        Selection::Bubble(id) => StageObject::Bubble(scene.bubbles.iter().find(|b| b.id == *id)?),
        Selection::Effect(id) => StageObject::Effect(scene.effects.iter().find(|e| e.id == *id)?),
        Selection::Backdrop => StageObject::Backdrop,
        Selection::BackdropPart(depth) => StageObject::BackdropPart(*depth),
        _ => return None,
    })
}

/// Corners of an object. `None` if it has no artwork, like an earthquake.
fn corners_of(
    renderer: &mut StageRenderer,
    project: &Project,
    scene: &Scene,
    what: &Selection,
    t: f32,
) -> Option<Corners> {
    if let Selection::Effect(id) = what {
        let effect = scene.effects.iter().find(|e| e.id == *id)?;
        if effect.scripted().is_some() {
            return None;
        }
    }
    renderer.object_corners(project, scene, object(scene, what)?, t)
}

fn inside(corners: &Corners, (x, y): (f32, f32)) -> bool {
    (0..4).all(|i| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0) >= 0.0
    })
}

fn middle(corners: &Corners) -> (f32, f32) {
    let sum = corners.iter().fold((0.0, 0.0), |s, c| (s.0 + c.0, s.1 + c.1));
    (sum.0 / 4.0, sum.1 / 4.0)
}

fn camera_corners(shot: &zapper_core::CameraKey, stage: (f32, f32)) -> Corners {
    let (x, y, w, h) = edit::shot_frame(shot, stage);
    let (sin, cos) = (-shot.rotation.to_radians()).sin_cos();
    [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(i, j)| {
        let (dx, dy) = (i * w, j * h);
        (x + dx * cos - dy * sin, y + dx * sin + dy * cos)
    })
}

/// Resize a box by dragging one of its handles. The opposite side stays put.
fn resize(at: &mut Placement, corners: &Corners, (sx, sy): (f32, f32), by: (f32, f32), free: bool) {
    let side = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0, b.1 - a.1);
    let (across, down) = (side(corners[0], corners[1]), side(corners[0], corners[3]));
    let w = across.0.hypot(across.1).max(1.0);
    let h = down.0.hypot(down.1).max(1.0);
    let u = (across.0 / w, across.1 / w);
    let v = (down.0 / h, down.1 / h);
    let along = |a: (f32, f32)| by.0 * a.0 + by.1 * a.1;
    let (mut kx, mut ky) = (1.0 + sx * along(u) / w, 1.0 + sy * along(v) / h);
    if sx != 0.0 && sy != 0.0 && !free {
        let diagonal = (sx * w * u.0 + sy * h * v.0, sx * w * u.1 + sy * h * v.1);
        kx = 1.0 + along(diagonal) / (w * w + h * h);
        ky = kx;
    }
    // Never smaller than a few units, and never turned inside out.
    let (kx, ky) = (kx.max((6.0 / w).min(1.0)), ky.max((6.0 / h).min(1.0)));
    let c = middle(corners);
    let fixed = (
        c.0 - sx * w * 0.5 * u.0 - sy * h * 0.5 * v.0,
        c.1 - sx * w * 0.5 * u.1 - sy * h * 0.5 * v.1,
    );
    let (dx, dy) = (at.x - fixed.0, at.y - fixed.1);
    let (a, b) = ((dx * u.0 + dy * u.1) * kx, (dx * v.0 + dy * v.1) * ky);
    at.x = fixed.0 + a * u.0 + b * v.0;
    at.y = fixed.1 + a * u.1 + b * v.1;
    at.scale_x *= kx;
    at.scale_y *= ky;
}

fn turn(at: &mut Placement, corners: &Corners, from: (f32, f32), to: (f32, f32), snap: bool) {
    let c = middle(corners);
    let angle = |p: (f32, f32)| (p.1 - c.1).atan2(p.0 - c.0);
    let mut by = (angle(to) - angle(from)).to_degrees();
    if snap {
        by = ((at.rotation + by) / 15.0).round() * 15.0 - at.rotation;
    }
    let (sin, cos) = by.to_radians().sin_cos();
    let (dx, dy) = (at.x - c.0, at.y - c.1);
    at.x = c.0 + dx * cos - dy * sin;
    at.y = c.1 + dx * sin + dy * cos;
    at.rotation = (at.rotation + by + 180.0).rem_euclid(360.0) - 180.0;
}

impl ZapperApp {
    /// Whether the stage shows the scene for editing instead of the movie.
    fn is_editing(&self) -> bool {
        !self.playing && !self.preview_open
    }

    pub(crate) fn stage_point(&self, pos: Pos2) -> (f32, f32) {
        self.view.to_scene(pos)
    }

    /// Which end of a movement the object on the stage stands for.
    pub(crate) fn active_end(&self) -> End {
        let Some(path) = edit::motion(self.scene(), &self.selected) else {
            return End::Both;
        };
        let t = self.object_time();
        match (path.keys.first(), path.keys.last()) {
            (Some(a), _) if t <= a.t + 0.02 => End::Start,
            (_, Some(b)) if t >= b.t - 0.02 => End::Finish,
            // On a keyframe in the middle, only that keyframe changes.
            _ => edit::key_at(path, t).map_or(End::Both, End::Key),
        }
    }

    /// The clock of the selected object. A character's counts from when it
    /// appears.
    fn object_time(&self) -> f32 {
        let start = match &self.selected {
            Selection::Actor(id) => self.scene().actor(id).map_or(0.0, |a| a.start),
            _ => 0.0,
        };
        (self.local_time() - start).max(0.0)
    }

    pub(crate) fn stage_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(BG))
            .show(ctx, |ui| {
                egui::TopBottomPanel::bottom("stage_bar")
                    .exact_height(44.0)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::default()
                            .fill(BG)
                            .inner_margin(egui::Margin::symmetric(12, 6)),
                    )
                    .show_inside(ui, |ui| self.stage_bar(ui));
                egui::CentralPanel::default()
                    .frame(egui::Frame::default().fill(BG))
                    .show_inside(ui, |ui| self.stage(ui));
            });
    }

    /// Camera and zoom on the left, scene buttons on the right.
    fn stage_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            let tip = if self.through_camera {
                "Looking through the camera. Click to see the whole scene"
            } else {
                "Look through the camera"
            };
            let camera = icons::sized_button(ui, Icon::Camera, true, tip, 32.0);
            if self.through_camera {
                ui.painter().rect_stroke(
                    camera.rect,
                    4.0,
                    Stroke::new(1.5_f32, TEAL_LIGHT),
                    egui::StrokeKind::Inside,
                );
            }
            if camera.clicked() {
                self.through_camera = !self.through_camera;
                self.mark_dirty();
            }
            ui.spacing_mut().slider_width = 90.0;
            let zoom = egui::Slider::new(&mut self.stage_zoom, 1.0..=3.0).show_value(false);
            if ui
                .add(zoom)
                .on_hover_text(format!("Zoom {:.0}%", self.stage_zoom * 100.0))
                .double_clicked()
            {
                self.stage_zoom = 1.0;
            }
            ui.separator();
            let play = if self.playing { Icon::Pause } else { Icon::Play };
            if icons::button(ui, play, true, "Play here (Space)").clicked() {
                self.playing = !self.playing;
                self.mark_dirty();
            }
            let (sound, tip) = if self.prefs.muted {
                (Icon::Muted, "Sound is off")
            } else {
                (Icon::Volume, "Sound is on")
            };
            if icons::button(ui, sound, true, tip).clicked() {
                self.prefs.muted = !self.prefs.muted;
                let _ = self.prefs.save();
                self.seek(self.time);
            }
            let layers = icons::button(ui, Icon::Layers, true, "Layers: what is in front (L)");
            if self.prefs.show_layers {
                ui.painter().rect_stroke(layers.rect, 4.0, Stroke::new(1.5_f32, TEAL_LIGHT), egui::StrokeKind::Inside);
            }
            if layers.clicked() {
                self.toggle_layers();
            }
            if self.playing && self.play_clock.is_none() {
                ui.spinner();
            }
            let clock = |t: f32| zapper_core::format_time(t);
            ui.label(
                RichText::new(format!("{} / {}", clock(self.time), clock(self.duration())))
                    .monospace()
                    .size(12.0)
                    .color(MUTED),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                let mut add = None;
                ui.menu_button(RichText::new("⏷").color(Color32::WHITE), |ui| {
                    for (name, kind) in [
                        ("Add scene", AddScene::Continue),
                        ("Add blank scene", AddScene::Blank),
                        ("Duplicate this scene", AddScene::Copy),
                    ] {
                        if ui.button(name).clicked() {
                            add = Some(kind);
                            ui.close_menu();
                        }
                    }
                });
                let tip = "The next scene starts where this one ends";
                if ui.add(theme::teal_button("ADD SCENE")).on_hover_text(tip).clicked() {
                    add = Some(AddScene::Continue);
                }
                ui.add_space(8.0);
                if ui.add(theme::teal_button("SCENE SETTINGS")).clicked() {
                    self.selected = Selection::Scene;
                }
                if let Some(kind) = add {
                    self.add_scene(self.scene_index, kind);
                }
            });
        });
    }

    fn stage(&mut self, ui: &mut egui::Ui) {
        const ROOM: f32 = 34.0;
        let ctx = ui.ctx().clone();
        let area = ui.available_rect_before_wrap();
        self.stage_area = area;
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        let (stage_w, stage_h) = self.stage_size();
        let fit = fit_size(area.size() - Vec2::splat(2.0 * ROOM), stage_w / stage_h);
        let size = fit * self.stage_zoom;
        self.look_around(&ctx, &response, size - fit);
        let screen = Rect::from_center_size(area.center() + self.stage_pan, size);
        let t = self.local_time();
        let camera = if self.is_editing() && self.through_camera {
            camera_matrix(&self.project, &self.scene().camera.sampled(t))
        } else {
            Mat::IDENTITY
        };
        let view = View {
            screen,
            scale: screen.width() / stage_w,
            camera,
        };
        self.view = view;
        if !self.preview_open {
            self.set_stage_pixels(size * ctx.pixels_per_point());
        }
        let painter = ui.painter().with_clip_rect(area);
        self.paint_stage(&painter, area);
        if !self.is_editing() {
            if response.clicked() {
                self.playing = false;
                self.mark_dirty();
            }
            return;
        }

        self.follow_drag(&ctx);
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let pressed = ctx.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos());
        let primary = egui::PointerButton::Primary;
        if response.drag_started_by(primary) || response.clicked_by(primary) {
            if let Some(pos) = pressed {
                self.grab(view.to_scene(pos), response.drag_started_by(primary));
                self.follow_drag(&ctx);
            }
        }
        if response.secondary_clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                let (x, y) = view.to_scene(pos);
                self.selected = self.hit_test(x, y);
            }
        }
        if self.selected == Selection::None {
            response.context_menu(|ui| self.scene_menu(ui, self.scene_index));
        } else {
            response.context_menu(|ui| self.object_menu(ui));
        }

        if self.stage_drag.is_none() && response.hovered() {
            if let Some((x, y)) = pointer.map(|p| view.to_scene(p)) {
                let over = self.hit_test(x, y);
                if over != self.selected {
                    if let Some(c) = self.corners(&over, t) {
                        outline(&painter, view, &c, Stroke::new(2.0_f32, ACCENT));
                    }
                }
            }
        }
        if let Selection::Camera(i) = self.selected {
            self.paint_camera(ui, &painter, i);
        } else {
            self.paint_selection(ui, &painter, t);
        }
        let scene = self.scene();
        if scene.actors.is_empty() && scene.props.is_empty() && scene.background.is_none() {
            painter.text(
                screen.center(),
                Align2::CENTER_CENTER,
                "Choose a background or a character on the left",
                FontId::proportional(15.0),
                Color32::from_rgb(96, 104, 122),
            );
        }
    }

    /// Zoom with Ctrl and the wheel; move around with the wheel or the middle
    /// button once zoomed in.
    fn look_around(&mut self, ctx: &egui::Context, response: &egui::Response, spare: Vec2) {
        if response.hovered() {
            let (scroll, zoom) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            if zoom != 1.0 {
                self.stage_zoom = (self.stage_zoom * zoom).clamp(1.0, 3.0);
            }
            self.stage_pan += scroll;
        }
        if response.dragged_by(egui::PointerButton::Middle) {
            self.stage_pan += response.drag_delta();
        }
        let most = spare.max(Vec2::ZERO) * 0.5;
        self.stage_pan = self.stage_pan.clamp(-most, most);
    }

    fn paint_stage(&self, painter: &Painter, area: Rect) {
        let screen = self.view.screen;
        if let Some(texture) = &self.stage_texture {
            let grow = self.stage_margin * self.view.scale;
            // Dims the preview for tired eyes; exports are untouched.
            let light = Color32::from_gray((self.prefs.stage_brightness * 255.0) as u8);
            let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
            painter.image(texture.id(), screen.expand(grow), uv, light);
        }
        // What is outside the screen is there, but faded.
        let veil = BG.gamma_multiply(0.62);
        for part in [
            Rect::from_min_max(area.min, egui::pos2(area.right(), screen.top())),
            Rect::from_min_max(egui::pos2(area.left(), screen.bottom()), area.max),
            Rect::from_min_max(
                egui::pos2(area.left(), screen.top()),
                egui::pos2(screen.left(), screen.bottom()),
            ),
            Rect::from_min_max(
                egui::pos2(screen.right(), screen.top()),
                egui::pos2(area.right(), screen.bottom()),
            ),
        ] {
            if part.is_positive() {
                painter.rect_filled(part, 0.0, veil);
            }
        }
    }

    /// Draw the stage at the size it is shown: sharp, with no wasted work.
    pub(crate) fn set_stage_pixels(&mut self, size: Vec2) {
        const MAX_WIDTH: f32 = 1280.0;
        let shrink = (MAX_WIDTH / size.x.max(1.0)).min(1.0);
        let wanted = (
            (size.x * shrink).round().max(64.0) as u32,
            (size.y * shrink).round().max(64.0) as u32,
        );
        if wanted != self.stage_px {
            self.stage_px = wanted;
            self.stage_dirty = true;
        }
    }

    pub(crate) fn sync_stage(&mut self, ctx: &egui::Context) {
        let (w, h) = self.stage_px;
        self.renderer.set_voice_levels(self.soundtrack.voices.clone());
        let pixmap = if self.is_editing() {
            let unit = w as f32 / self.stage_size().0;
            let margin = (BLEED * unit).floor();
            self.stage_margin = margin / unit;
            let view = StageView {
                margin: (margin as u32, margin as u32),
                camera: self.through_camera,
                editing: true,
                clear: false,
            };
            let t = self.local_time();
            let mut scene = std::borrow::Cow::Borrowed(&self.project.scenes[self.scene_index]);
            if let Some((id, action, since)) = &self.tryout {
                if let Some(actor) = scene.to_mut().actor_mut(id) {
                    let mut cue = actor.cue_at(t - actor.start).cloned();
                    if let Some(cue) = &mut cue {
                        cue.action_id = action.clone();
                        cue.time = (t - actor.start).max(0.0);
                        cue.phase = since.elapsed().as_secs_f32();
                    }
                    actor.cues = cue.into_iter().collect();
                }
            }
            self.renderer.render_view(&self.project, &scene, t, w, h, view)
        } else {
            self.stage_margin = 0.0;
            // A hair past the cut, so a scene's first frame is never its neighbour's last.
            self.renderer.render_project(&self.project, self.time + 0.0005, w, h)
        };
        put_texture(ctx, &mut self.stage_texture, "zapper_stage", &pixmap);
    }

    /// The topmost object whose artwork is under a point of the scene.
    pub(crate) fn hit_test(&mut self, x: f32, y: f32) -> Selection {
        let t = self.local_time();
        let scene = &self.project.scenes[self.scene_index];
        let mut all: Vec<(i32, Selection)> = Vec::new();
        for p in scene.props.iter().filter(|p| !p.locked && p.visible_at(t, scene.duration)) {
            all.push((p.layer, Selection::Prop(p.id.clone())));
        }
        for a in scene.actors.iter().filter(|a| !a.locked && a.visible_at(t, scene.duration)) {
            all.push((a.layer, Selection::Actor(a.id.clone())));
        }
        for b in scene.bubbles.iter().filter(|b| !b.locked && b.visible_at(t)) {
            all.push((b.layer, Selection::Bubble(b.id.clone())));
        }
        for e in scene.effects.iter().filter(|e| !e.locked && e.visible_at(t, scene.duration)) {
            all.push((e.layer, Selection::Effect(e.id.clone())));
        }
        // Same order the renderer draws in; the last hit is on top.
        all.sort_by_key(|(layer, _)| *layer);
        for (_, what) in all.into_iter().rev() {
            let corners = corners_of(&mut self.renderer, &self.project, scene, &what, t);
            if corners.is_some_and(|c| inside(&c, (x, y))) {
                return what;
            }
        }
        let (w, h) = (self.project.width as f32, self.project.height as f32);
        if !(0.0..=w).contains(&x) || !(0.0..=h).contains(&y) {
            return Selection::None;
        }
        match self.renderer.backdrop_at(&self.project, scene, (x, y), t) {
            Some(BackdropSpot::Whole) => Selection::Backdrop,
            Some(BackdropSpot::Part(depth)) => Selection::BackdropPart(depth),
            None => Selection::None,
        }
    }

    pub(crate) fn corners(&mut self, what: &Selection, t: f32) -> Option<Corners> {
        let scene = &self.project.scenes[self.scene_index];
        corners_of(&mut self.renderer, &self.project, scene, what, t)
    }

    /// Scene time at which the selected object is at one end of its movement,
    /// unless the playhead is already there.
    fn ghost_time(&self, end: End) -> Option<f32> {
        let path = edit::motion(self.scene(), &self.selected)?;
        let (first, last) = (path.keys.first()?.t, path.keys.last()?.t);
        let now = self.object_time();
        let start = self.local_time() - now;
        match end {
            End::Finish if now < last - 0.02 => Some(start.max(0.0) + last),
            End::Start if now > first + 0.02 => Some(start.max(0.0) + first),
            _ => None,
        }
    }

    /// Press on the stage: take hold of something, or select it.
    fn grab(&mut self, at: (f32, f32), dragging: bool) {
        let t = self.local_time();
        let (mut grip, mut end) = (Grip::Move, End::Both);
        let mut corners = None;
        if let Selection::Camera(i) = self.selected {
            let shots = edit::shots(&self.scene().camera);
            let stage = self.stage_size();
            let order = std::iter::once(i).chain((0..shots.len()).filter(|n| *n != i));
            for n in order {
                let frame = camera_corners(&shots[n.min(shots.len() - 1)], stage);
                // Grabbed by its edge, so objects inside stay reachable.
                if inside(&frame, at) && (n == i || near_edge(&frame, at, 14.0 / self.view.scale)) {
                    self.selected = Selection::Camera(n);
                    (grip, corners) = (Grip::CameraMove(n), Some(frame));
                    break;
                }
            }
        }
        if corners.is_none() {
            for which in [End::Finish, End::Start] {
                let Some(when) = self.ghost_time(which) else { continue };
                let what = self.selected.clone();
                let ghost = self.corners(&what, when).filter(|c| inside(c, at));
                // The object itself is in front of its copies.
                let itself = self.corners(&what, t).is_some_and(|c| inside(&c, at));
                if let (Some(c), false) = (ghost, itself) {
                    (corners, end) = (Some(c), which);
                    break;
                }
            }
        }
        if corners.is_none() {
            let before = self.selected.clone();
            self.selected = self.hit_test(at.0, at.1);
            if self.selected == Selection::Backdrop && before != Selection::Backdrop {
                // A slip of the hand must not move the whole room: it has to be
                // selected first. With something else selected, a click beside
                // it only lets go of that.
                if dragging || before != Selection::None {
                    self.selected = Selection::None;
                }
            }
            end = self.active_end();
            let what = self.selected.clone();
            corners = self.corners(&what, t);
        }
        if let (true, Some(corners)) = (dragging, corners) {
            self.start_drag(grip, end, corners, at);
        }
    }

    /// Everything the selected object can snap to while it is moved.
    fn snap_targets(&mut self, corners: &Corners) -> Targets {
        let mut targets = Targets::default();
        let (t, what) = (self.local_time(), self.selected.clone());
        // A room has no edges worth lining up.
        if what == Selection::Backdrop {
            return targets;
        }
        if self.prefs.snap_camera {
            let shot = edit::shots(&self.scene().camera)[0];
            targets.add_screen(snap::around(&camera_corners(&shot, self.stage_size())));
        }
        if self.prefs.snap_objects {
            let scene = self.scene();
            let length = scene.duration;
            let actors = scene.actors.iter().filter(|a| a.visible_at(t, length));
            let props = scene.props.iter().filter(|p| p.visible_at(t, length));
            let bubbles = scene.bubbles.iter().filter(|b| b.visible_at(t));
            let mut others: Vec<Selection> = actors.map(|a| Selection::Actor(a.id.clone())).collect();
            others.extend(props.map(|p| Selection::Prop(p.id.clone())));
            others.extend(bubbles.map(|b| Selection::Bubble(b.id.clone())));
            for other in others.into_iter().filter(|o| *o != what) {
                if let Some(c) = self.corners(&other, t) {
                    targets.add_box(snap::around(&c), Kind::Object);
                }
            }
            let before = snap::around(corners);
            targets.add_middle(before.center(), before, Kind::Before);
        }
        targets
    }

    fn start_drag(&mut self, grip: Grip, end: End, corners: Corners, from: (f32, f32)) {
        if edit::is_locked(self.scene(), &self.selected) {
            self.set_status("This is locked. Unlock it in the Layers window to move it.");
            return;
        }
        let targets = if grip == Grip::Move { self.snap_targets(&corners) } else { Targets::default() };
        self.stage_drag = Some(StageDrag {
            scene: self.scene().clone(),
            what: self.selected.clone(),
            end,
            grip,
            corners,
            from,
            targets,
            snapped: Snapped::default(),
        });
    }

    fn follow_drag(&mut self, ctx: &egui::Context) {
        let Some(mut drag) = self.stage_drag.take() else {
            return;
        };
        let (pointer, down, shift, free_hand) = ctx.input(|i| {
            (i.pointer.latest_pos(), i.pointer.any_down(), i.modifiers.shift, i.modifiers.command)
        });
        if let Some(pos) = pointer {
            let to = self.view.to_scene(pos);
            let mut by = (to.0 - drag.from.0, to.1 - drag.from.1);
            if drag.grip == Grip::Move {
                // Holding Ctrl moves freely.
                drag.snapped = if free_hand {
                    Snapped::default()
                } else {
                    let moving = snap::around(&drag.corners).translate(Vec2::new(by.0, by.1));
                    drag.targets.snap(moving, snap::REACH / self.view.scale.max(0.01))
                };
                by = (by.0 + drag.snapped.by.x, by.1 + drag.snapped.by.y);
            }
            let stage = self.stage_size();
            let mut scene = drag.scene.clone();
            // Backdrops remember how far they were moved instead of where they
            // are. They grow and turn around their middle.
            let offset = matches!(drag.what, Selection::Backdrop | Selection::BackdropPart(_));
            let c = if offset { middle(&drag.corners) } else { (0.0, 0.0) };
            let about_middle = |p: &mut Placement, change: &dyn Fn(&mut Placement)| {
                (p.x, p.y) = (p.x + c.0, p.y + c.1);
                let (x, y) = (p.x, p.y);
                if offset {
                    (p.x, p.y) = c;
                }
                change(p);
                if offset {
                    (p.x, p.y) = (p.x - 2.0 * c.0 + x, p.y - 2.0 * c.1 + y);
                }
            };
            match drag.grip {
                Grip::Move => edit::place(&mut scene, &drag.what, drag.end, |p| {
                    p.x += by.0;
                    p.y += by.1;
                }),
                Grip::Size(sx, sy) => {
                    // Text boxes have no proportions to keep.
                    let free = shift || matches!(drag.what, Selection::Bubble(_));
                    let free = free && !matches!(drag.what, Selection::Effect(_));
                    edit::place(&mut scene, &drag.what, drag.end, |p| {
                        about_middle(p, &|p| resize(p, &drag.corners, (sx, sy), by, free));
                    });
                }
                Grip::Turn => edit::place(&mut scene, &drag.what, drag.end, |p| {
                    about_middle(p, &|p| turn(p, &drag.corners, drag.from, to, shift));
                }),
                Grip::CameraMove(i) | Grip::CameraSize(i) => {
                    let mut shots = edit::shots(&scene.camera);
                    if let Some(shot) = shots.get_mut(i) {
                        let (x, y, w, _) = edit::shot_frame(shot, stage);
                        if drag.grip == Grip::CameraMove(i) {
                            edit::frame_shot(shot, stage, (x + by.0, y + by.1), w);
                        } else {
                            let far = |p: (f32, f32)| (p.0 - x).hypot(p.1 - y);
                            let grow = far(to) / far(drag.from).max(1.0);
                            edit::frame_shot(shot, stage, (x, y), (w * grow).max(30.0));
                        }
                    }
                    edit::set_shots(&mut scene.camera, shots);
                }
            }
            *self.scene_mut() = scene;
            self.mark_dirty();
        }
        if down {
            self.stage_drag = Some(drag);
        }
    }

    /// Nudge the selected object.
    pub(crate) fn move_selected(&mut self, delta: Vec2) {
        let (what, end) = (self.selected.clone(), self.active_end());
        edit::place(self.scene_mut(), &what, end, |p| {
            p.x += delta.x;
            p.y += delta.y;
        });
        self.mark_dirty();
    }

    fn paint_selection(&mut self, ui: &mut egui::Ui, painter: &Painter, t: f32) {
        let (view, what) = (self.view, self.selected.clone());
        let Some(corners) = self.corners(&what, t) else {
            return;
        };
        let mut ends = [(self.active_end(), corners), (self.active_end(), corners)];
        for (slot, end) in [(0, End::Start), (1, End::Finish)] {
            let Some(when) = self.ghost_time(end) else { continue };
            let Some(c) = self.corners(&what, when) else { continue };
            ends[slot] = (end, c);
            self.paint_ghost(ui.ctx(), painter, end, when);
            outline(painter, view, &c, Stroke::new(1.0_f32, SELECT.gamma_multiply(0.75)));
        }
        if let Some(path) = edit::motion(self.scene(), &what) {
            // The arrow runs between the middles of both copies.
            let keys = &path.keys;
            let (from, to) = (middle(&ends[0].1), middle(&ends[1].1));
            let (a, b) = (keys[0], keys[keys.len() - 1]);
            let mut line: Vec<Pos2> = keys
                .iter()
                .map(|k| {
                    let along = ((k.t - a.t) / (b.t - a.t).max(0.0001)).clamp(0.0, 1.0);
                    let shift = |p: f32, q: f32, a: f32, b: f32| (p - a) * (1.0 - along) + (q - b) * along;
                    view.to_window((
                        k.x + shift(from.0, to.0, a.x, b.x),
                        k.y + shift(from.1, to.1, a.y, b.y),
                    ))
                })
                .collect();
            line.dedup_by(|a, b| a.distance(*b) < 1.0);
            arrow(painter, &line, (b.x - a.x).hypot(b.y - a.y));
        }
        outline(painter, view, &corners, Stroke::new(1.5_f32, SELECT));
        if edit::is_locked(self.scene(), &what) {
            // Nothing to take hold of.
            return;
        }
        if self.stage_drag.is_none() {
            for (slot, end) in [(0, End::Start), (1, End::Finish)] {
                if ends[slot].0 == end && ends[slot].1 != corners {
                    self.handles(ui, painter, &ends[slot].1, end, true);
                }
            }
        }
        if let Some(drag) = &self.stage_drag {
            drag.snapped.paint(painter, |p| view.to_window((p.x, p.y)));
        }
        let end = self.active_end();
        self.handles(ui, painter, &corners, end, false);
        if self.stage_drag.is_none() {
            self.floating_bar(ui, &corners);
        }
    }

    /// Small squares to resize with, and a round one to turn.
    fn handles(&mut self, ui: &mut egui::Ui, painter: &Painter, c: &Corners, end: End, ghost: bool) {
        let view = self.view;
        let at = |sx: f32, sy: f32| {
            let mix = |a: f32, b: f32, k: f32| a + (b - a) * (k + 1.0) * 0.5;
            let top = (mix(c[0].0, c[1].0, sx), mix(c[0].1, c[1].1, sx));
            let bottom = (mix(c[3].0, c[2].0, sx), mix(c[3].1, c[2].1, sx));
            view.to_window((mix(top.0, bottom.0, sy), mix(top.1, bottom.1, sy)))
        };
        let bubble = matches!(self.selected, Selection::Bubble(_));
        let effect = matches!(self.selected, Selection::Effect(_));
        let mut grips: Vec<(Grip, Pos2)> = Vec::new();
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            grips.push((Grip::Size(sx, sy), at(sx, sy)));
        }
        if !effect {
            for (sx, sy) in [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
                grips.push((Grip::Size(sx, sy), at(sx, sy)));
            }
        }
        // A room stays upright.
        if !bubble && self.selected != Selection::Backdrop {
            let corner = at(1.0, -1.0);
            let away = (corner - at(0.0, 0.0)).normalized();
            grips.push((Grip::Turn, corner + away * 18.0));
        }
        for (i, (grip, pos)) in grips.into_iter().enumerate() {
            let side = if grip == Grip::Turn { 18.0 } else { 13.0 };
            let spot = Rect::from_center_size(pos, Vec2::splat(side));
            if !self.stage_area.contains(pos) {
                continue;
            }
            let id = ui.id().with(("handle", ghost, end == End::Finish, i));
            let response = ui.interact(spot, id, Sense::drag());
            let hot = response.hovered() || response.dragged();
            let color = if hot { Color32::WHITE } else { SELECT };
            match grip {
                Grip::Turn => {
                    painter.circle_filled(pos, 6.5, color);
                    painter.circle_stroke(pos, 6.5, Stroke::new(1.0_f32, Color32::from_black_alpha(140)));
                    painter.circle_filled(pos, 2.0, Color32::from_black_alpha(170));
                    response.clone().on_hover_text("Turn. Hold Shift for steps of 15°.");
                }
                _ => {
                    let square = Rect::from_center_size(pos, Vec2::splat(if ghost { 6.0 } else { 7.0 }));
                    painter.rect_filled(square, 1.0, color);
                    painter.rect_stroke(
                        square,
                        1.0,
                        Stroke::new(1.0_f32, Color32::from_black_alpha(140)),
                        egui::StrokeKind::Outside,
                    );
                }
            }
            if hot {
                ui.ctx().set_cursor_icon(match grip {
                    Grip::Turn => egui::CursorIcon::Alias,
                    Grip::Size(x, 0.0) if x != 0.0 => egui::CursorIcon::ResizeHorizontal,
                    Grip::Size(0.0, _) => egui::CursorIcon::ResizeVertical,
                    Grip::Size(x, y) if x == y => egui::CursorIcon::ResizeNwSe,
                    _ => egui::CursorIcon::ResizeNeSw,
                });
            }
            if response.drag_started() {
                let pressed = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                self.start_drag(grip, end, *c, view.to_scene(pressed));
            }
        }
    }

    /// The little dark toolbar above the selected object.
    fn floating_bar(&mut self, ui: &mut egui::Ui, corners: &Corners) {
        let points = corners.map(|c| self.view.to_window(c));
        let bounds = Rect::from_points(&points);
        let moves = matches!(self.selected, Selection::Actor(_) | Selection::Prop(_));
        let size = Vec2::new(match self.selected {
            Selection::Actor(_) => 182.0,
            _ if moves => 154.0,
            _ => 98.0,
        }, 30.0);
        let area = self.stage_area.shrink(4.0);
        let mut min = egui::pos2(bounds.center().x - size.x * 0.5, bounds.top() - size.y - 30.0);
        if min.y < area.top() {
            // No room above; go below, or stay at the edge for tall objects.
            min.y = (bounds.bottom() + 12.0).min(area.bottom() - size.y);
            if bounds.bottom() + 12.0 + size.y > area.bottom() {
                min.y = area.top();
            }
        }
        min.x = min.x.clamp(area.left(), (area.right() - size.x).max(area.left()));
        let rect = Rect::from_min_size(min, size);
        // Takes the clicks that miss a button, so they do not reach the stage.
        ui.interact(rect, ui.id().with("floating"), Sense::click_and_drag());
        ui.painter().rect_filled(rect, 3.0, Color32::from_rgba_unmultiplied(24, 28, 42, 232));
        let inside = UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(4.0, 2.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center));
        ui.scope_builder(inside, |ui| {
            // The grip of the original bar.
            let (grip, _) = ui.allocate_exact_size(Vec2::new(5.0, 26.0), Sense::hover());
            for i in 0..8 {
                let at = grip.min + Vec2::new(1.0 + 3.0 * (i % 2) as f32, 7.0 + 4.0 * (i / 2) as f32);
                ui.painter().circle_filled(at, 0.9, Color32::from_white_alpha(120));
            }
            self.object_buttons(ui, 26.0);
        });
    }

    fn paint_ghost(&mut self, ctx: &egui::Context, painter: &Painter, end: End, when: f32) {
        let slot = usize::from(end == End::Finish);
        let scene = self.scene();
        let mut only = Scene {
            duration: scene.duration,
            ..Default::default()
        };
        match &self.selected {
            Selection::Actor(id) => {
                let Some(mut a) = scene.actor(id).cloned() else { return };
                a.speech.clear();
                only.actors.push(a);
            }
            Selection::Prop(id) => only.props.extend(scene.props.iter().find(|p| p.id == *id).cloned()),
            _ => return,
        }
        let (w, h) = (self.stage_px.0 / 2 * 2, self.stage_px.1 / 2 * 2);
        let mut hasher = DefaultHasher::new();
        (serde_json::to_string(&(&only.actors, &only.props)).unwrap_or_default(), w, h).hash(&mut hasher);
        (when.to_bits(), self.through_camera, self.local_time().to_bits()).hash(&mut hasher);
        let key = hasher.finish();
        if self.ghosts[slot].as_ref().is_none_or(|g| g.key != key) {
            let unit = w as f32 / self.stage_size().0;
            let margin = (BLEED * unit).floor();
            if self.through_camera {
                // Filmed from where the camera is now.
                only.camera = self.scene().camera.sampled(self.local_time());
            }
            let view = StageView {
                margin: (margin as u32, margin as u32),
                camera: self.through_camera,
                editing: true,
                clear: true,
            };
            let picture = self.renderer.render_view(&self.project, &only, when, w, h, view);
            let mut texture = self.ghosts[slot].take().map(|g| g.texture);
            put_texture(ctx, &mut texture, &format!("ghost{slot}"), &picture);
            self.ghosts[slot] = texture.map(|texture| Ghost { key, texture });
        }
        if let Some(ghost) = &self.ghosts[slot] {
            let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
            let shown = self.view.screen.expand(self.stage_margin * self.view.scale);
            painter.image(ghost.texture.id(), shown, uv, Color32::from_white_alpha(115));
        }
    }

    fn paint_camera(&mut self, ui: &mut egui::Ui, painter: &Painter, current: usize) {
        let (view, stage) = (self.view, self.stage_size());
        let shots = edit::shots(&self.scene().camera);
        let frames: Vec<Corners> = shots.iter().map(|s| camera_corners(s, stage)).collect();
        for (i, frame) in frames.iter().enumerate() {
            let on = i == current;
            let color = if on { TEAL_LIGHT } else { TEAL_LIGHT.gamma_multiply(0.5) };
            outline(painter, view, frame, Stroke::new(if on { 2.5_f32 } else { 1.5 }, color));
            let name = match i {
                0 if frames.len() == 1 => "Camera".to_string(),
                0 => "Camera start".to_string(),
                i if i + 1 == frames.len() => "Camera end".to_string(),
                i => format!("Camera {}", i + 1),
            };
            let corner = view.to_window(frame[0]) + Vec2::new(6.0, 5.0 + 18.0 * i as f32);
            let text = painter.layout_no_wrap(name, FontId::proportional(12.0), Color32::WHITE);
            let label = Rect::from_min_size(corner, text.size()).expand(3.0);
            painter.rect_filled(label, 2.0, Color32::from_black_alpha(170));
            painter.galley(corner, text, Color32::WHITE);
        }
        if frames.len() > 1 {
            let line: Vec<Pos2> = frames.iter().map(|f| view.to_window(middle(f))).collect();
            let (a, b) = (middle(&frames[0]), middle(&frames[frames.len() - 1]));
            arrow(painter, &line, (b.0 - a.0).hypot(b.1 - a.1));
        }
        let Some(frame) = frames.get(current).copied() else {
            return;
        };
        for (i, c) in frame.iter().enumerate() {
            // A camera that shows everything has its handles on the very edge.
            let pos = view.to_window(*c);
            let id = ui.id().with(("camera_handle", i));
            let response = ui.interact(Rect::from_center_size(pos, Vec2::splat(18.0)), id, Sense::drag());
            let hot = response.hovered() || response.dragged();
            let fill = if hot { Color32::WHITE } else { TEAL_LIGHT };
            painter.rect_filled(Rect::from_center_size(pos, Vec2::splat(10.0)), 1.0, fill);
            if response.drag_started() {
                let pressed = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                self.start_drag(Grip::CameraSize(current), End::Both, frame, view.to_scene(pressed));
            }
        }
    }

    /// Right-click menu of the selected object.
    fn object_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(150.0);
        let what = self.selected.clone();
        if matches!(what, Selection::Backdrop | Selection::BackdropPart(_)) {
            self.backdrop_menu(ui, &what);
            return;
        }
        if ui.button("Copy").clicked() {
            self.copy();
            ui.ctx().copy_text(crate::app::CLIP_TEXT.into());
            ui.close_menu();
        }
        if ui.button("Duplicate").clicked() {
            self.copy();
            self.paste();
            ui.close_menu();
        }
        if ui.button("Bring forward").clicked() {
            edit::change_layer(self.scene_mut(), &what, true);
            self.mark_dirty();
            ui.close_menu();
        }
        if ui.button("Send backward").clicked() {
            edit::change_layer(self.scene_mut(), &what, false);
            self.mark_dirty();
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Delete").clicked() {
            self.delete_selected();
            ui.close_menu();
        }
    }
}

impl ZapperApp {
    fn backdrop_menu(&mut self, ui: &mut egui::Ui, what: &Selection) {
        if ui.button("Flip").clicked() {
            edit::place(self.scene_mut(), what, End::Both, |p| p.flip = !p.flip);
            self.mark_dirty();
            ui.close_menu();
        }
        if ui.button("Put back").clicked() {
            edit::put_back(self.scene_mut(), what);
            self.mark_dirty();
            ui.close_menu();
        }
        if *what != Selection::Backdrop && ui.button("Select the whole background").clicked() {
            self.selected = Selection::Backdrop;
            ui.close_menu();
        }
        ui.separator();
        let remove = if *what == Selection::Backdrop { "Remove background" } else { "Delete" };
        if ui.button(remove).clicked() {
            self.delete_selected();
            ui.close_menu();
        }
    }
}

/// How a new scene begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AddScene {
    /// Same place, everybody where they ended up.
    Continue,
    Blank,
    Copy,
}

fn near_edge(c: &Corners, (x, y): (f32, f32), within: f32) -> bool {
    (0..4).any(|i| {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        let length = (b.0 - a.0).hypot(b.1 - a.1).max(0.001);
        ((b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0)).abs() / length < within
    })
}

fn outline(painter: &Painter, view: View, corners: &Corners, stroke: Stroke) {
    let points = corners.map(|c| view.to_window(c)).to_vec();
    painter.add(Shape::closed_line(points, stroke));
}

/// A dashed line with a head and the distance in the middle.
fn arrow(painter: &Painter, line: &[Pos2], distance: f32) {
    let [.., before, tip] = line else { return };
    let total: f32 = line.windows(2).map(|p| p[0].distance(p[1])).sum();
    if total < 14.0 {
        return;
    }
    let shade = Stroke::new(4.5_f32, Color32::from_black_alpha(90));
    let light = Stroke::new(2.5_f32, Color32::from_rgb(226, 236, 190));
    for stroke in [shade, light] {
        painter.extend(Shape::dashed_line(line, stroke, 8.0, 5.0));
    }
    let along = (*tip - *before).normalized();
    let across = Vec2::new(-along.y, along.x);
    let back = *tip - along * 13.0;
    let head = vec![*tip, back + across * 7.0, back - across * 7.0];
    painter.add(Shape::convex_polygon(head, light.color, Stroke::NONE));
    let mut left = total * 0.5;
    let mut center = line[0];
    for p in line.windows(2) {
        let length = p[0].distance(p[1]);
        if left <= length {
            center = p[0] + (p[1] - p[0]) * (left / length.max(0.001));
            break;
        }
        left -= length;
    }
    let text = painter.layout_no_wrap(format!("{distance:.0}px"), FontId::proportional(11.0), Color32::WHITE);
    let label = Rect::from_center_size(center, text.size() + Vec2::new(8.0, 4.0));
    painter.rect_filled(label, 3.0, Color32::from_rgb(88, 122, 24));
    painter.galley(label.min + Vec2::new(4.0, 2.0), text, Color32::WHITE);
}

fn put_texture(
    ctx: &egui::Context,
    slot: &mut Option<TextureHandle>,
    name: &str,
    pixmap: &tiny_skia::Pixmap,
) {
    let size = [pixmap.width() as usize, pixmap.height() as usize];
    let image = egui::ColorImage::from_rgba_premultiplied(size, pixmap.data());
    match slot {
        Some(texture) => texture.set(image, TextureOptions::LINEAR),
        None => *slot = Some(ctx.load_texture(name, image, TextureOptions::LINEAR)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: Corners = [(100.0, 100.0), (200.0, 100.0), (200.0, 300.0), (100.0, 300.0)];

    fn feet() -> Placement {
        Placement {
            x: 150.0,
            y: 300.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            flip: false,
        }
    }

    #[test]
    fn corner_handles_keep_proportions_and_the_opposite_corner() {
        let mut p = feet();
        resize(&mut p, &BOX, (1.0, -1.0), (50.0, -100.0), false);
        assert!((p.scale_x - 1.5).abs() < 0.001 && (p.scale_y - 1.5).abs() < 0.001);
        // Bottom left stays at (100, 300), so the feet move to the new middle.
        assert!((p.x - 175.0).abs() < 0.01 && (p.y - 300.0).abs() < 0.01, "{p:?}");
    }

    #[test]
    fn side_handles_stretch_one_way() {
        let mut p = feet();
        resize(&mut p, &BOX, (0.0, -1.0), (30.0, -200.0), false);
        assert_eq!((p.scale_x, p.scale_y), (1.0, 2.0));
        let mut p = feet();
        resize(&mut p, &BOX, (1.0, 0.0), (-5000.0, 0.0), false);
        assert!(p.scale_x > 0.0, "never inside out");
    }

    #[test]
    fn turning_goes_around_the_middle_and_snaps() {
        let mut p = feet();
        turn(&mut p, &BOX, (150.0, 100.0), (260.0, 205.0), true);
        assert_eq!(p.rotation, 90.0);
        assert!((p.x - 50.0).abs() < 0.01 && (p.y - 200.0).abs() < 0.01, "{p:?}");
    }
}
