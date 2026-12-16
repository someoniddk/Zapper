//! Stage composition: background, props, actors, effects and bubbles.
//!
//! The editor and exporter share this renderer so what you see is what gets
//! encoded. Every layer is resolved from the classic asset store, converted to
//! Zapper display lists by the importer, and rasterised with tiny-skia. No
//! Flash runtime is involved.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use tiny_skia::{
    FilterQuality,
    Color as SkColor, FillRule, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke,
    Transform,
};
use zapper_assets::catalog::load_catalog;
use zapper_assets::store::AssetStore;
use zapper_assets::swf_import::{Clip, ClipCache, ClipFrame, DrawOp, LayerBlend, Mark, Mat};
use zapper_core::{
    parse_hex, AssetKind, BackdropPart, Bubble, BubbleKind, Character, CharacterKind, EffectObject,
    Project, PropObject, Scene, SceneBackground, SpeechCue, ThemeCatalog, Transition, VoiceLevels, VOICE_RATE,
};

use crate::character::{
    character_bounds, character_ground, render_character, CharacterAssets, Pose,
};
use crate::layers::{draw_sections, visible_ops, Section};
use crate::draw::{draw_clip, draw_ops, ops_bounds, to_transform, Palette};
use crate::effects::{self, Moment};
use crate::library::{load_character_assets, resolve_face_states, Performance};

/// Font used by GoAnimate's speech bubbles. Embedded so exported projects and
/// standalone builds never depend on system fonts being present.
pub const BUBBLE_FONT: &[u8] = include_bytes!("../../../assets/fonts/DroidSans-Bold.ttf");

fn load_bubble_font() -> FontArc {
    FontArc::try_from_slice(BUBBLE_FONT).expect("embedded bubble font is valid")
}

fn translate(x: f32, y: f32) -> Mat {
    Mat {
        tx: x,
        ty: y,
        ..Mat::IDENTITY
    }
}

fn scale(x: f32, y: f32) -> Mat {
    Mat {
        a: x,
        d: y,
        ..Mat::IDENTITY
    }
}

fn rotate(deg: f32) -> Mat {
    if deg == 0.0 {
        return Mat::IDENTITY;
    }
    let r = deg.to_radians();
    let (s, c) = r.sin_cos();
    Mat {
        a: c,
        b: s,
        c: -s,
        d: c,
        ..Mat::IDENTITY
    }
}

/// Most a background is enlarged for zoomed shots, to bound memory use.
/// Memory for drawn backdrops; moving ones keep a picture for every frame.
const MAX_BACKGROUND_BYTES: usize = 256 << 20;
const MAX_BACKGROUND_DETAIL: f32 = 3.0;

/// Stage units of background art kept beyond each edge of the screen. A shaken
/// scene shows some of it, and the editor shows all of it.
pub const BLEED: f32 = 48.0;

/// How a scene is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageView {
    /// Extra pixels around the screen, for seeing what is just outside it.
    pub margin: (u32, u32),
    /// Follow the scene's camera. Without it the whole scene is shown.
    pub camera: bool,
    /// Hold the scene still and lit, so it can be worked on while it would
    /// shake, hang upside down or be faded to black.
    pub editing: bool,
    /// Leave out the scene's paper, so only objects are drawn.
    pub clear: bool,
}

impl Default for StageView {
    fn default() -> Self {
        Self {
            margin: (0, 0),
            camera: true,
            editing: false,
            clear: false,
        }
    }
}

fn stage_fit(vw: f32, vh: f32, out_w: u32, out_h: u32) -> (f32, u32, u32) {
    let sw = out_w.max(1) as f32;
    let sh = out_h.max(1) as f32;
    let s = (sw / vw).min(sh / vh);
    let w = (vw * s).round().max(1.0) as u32;
    let h = (vh * s).round().max(1.0) as u32;
    // Video sizes are whole even numbers, so a matching shape can still be a
    // pixel or two off. Fill the frame rather than leave a black line.
    let fill = |got: u32, want: u32| if want.abs_diff(got) <= 2 { want } else { got };
    (s, fill(w, out_w.max(1)), fill(h, out_h.max(1)))
}

fn hex_color(s: &str, fallback: [u8; 4]) -> [u8; 4] {
    parse_hex(s).unwrap_or(fallback)
}

/// A cached, loaded clip bundle for a modular character pose.
#[derive(Clone)]
struct CachedCharacter {
    assets: Arc<CharacterAssets>,
    ground: f32,
}

/// Finished pictures of things that look the same in many frames.
#[derive(Default)]
struct Pictures {
    ready: HashMap<String, (i32, i32, Option<Pixmap>)>,
    /// Drawn once so far. Most pictures in a camera move never come back, so
    /// only the second time is worth keeping.
    seen: HashSet<String>,
    bytes: usize,
}

impl Pictures {
    const MAX_BYTES: usize = 192 << 20;

    fn draw(&mut self, canvas: &mut Pixmap, key: String, mut draw: impl FnMut(&mut Pixmap)) {
        if !self.ready.contains_key(&key) {
            if self.seen.len() > 4096 {
                self.seen.clear();
            }
            if self.seen.insert(key.clone()) {
                draw(canvas);
                return;
            }
            let mut whole = Pixmap::new(canvas.width(), canvas.height()).expect("pixmap");
            draw(&mut whole);
            let picture = trimmed(&whole);
            self.bytes += picture.2.as_ref().map_or(0, |p| p.data().len());
            if self.bytes > Self::MAX_BYTES {
                self.ready.clear();
                self.bytes = picture.2.as_ref().map_or(0, |p| p.data().len());
            }
            self.ready.insert(key.clone(), picture);
        }
        if let (x, y, Some(picture)) = &self.ready[&key] {
            let paint = PixmapPaint::default();
            canvas.draw_pixmap(*x, *y, picture.as_ref(), &paint, Transform::identity(), None);
        }
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

/// The part of a picture that has something in it, and where that was.
fn trimmed(whole: &Pixmap) -> (i32, i32, Option<Pixmap>) {
    let w = whole.width() as usize;
    let (mut left, mut right, mut top, mut bottom) = (w, 0, usize::MAX, 0);
    for (y, row) in whole.data().chunks_exact(w * 4).enumerate() {
        let seen = |px: &[u8]| px[3] > 0;
        if let Some(first) = row.chunks_exact(4).position(seen) {
            let last = row.chunks_exact(4).rposition(seen).unwrap_or(first);
            (left, right) = (left.min(first), right.max(last + 1));
            (top, bottom) = (top.min(y), y + 1);
        }
    }
    if left >= right {
        return (0, 0, None);
    }
    let mut out = Pixmap::new((right - left) as u32, (bottom - top) as u32).expect("not empty");
    let rows = out.data_mut().chunks_exact_mut((right - left) * 4);
    for (y, row) in rows.enumerate() {
        let start = ((top + y) * w + left) * 4;
        row.copy_from_slice(&whole.data()[start..start + row.len()]);
    }
    (left as i32, top as i32, Some(out))
}

/// Whether a drawing looks the same on its own as drawn onto the scene.
fn mixes_plainly(clip: &Clip, frame: usize) -> bool {
    clip.frames.get(frame).is_some_and(|f| {
        f.ops.iter().all(|op| match &op.mark {
            Mark::LayerBegin(style) => style.blend == LayerBlend::Normal,
            _ => true,
        })
    })
}

/// Stage compositor with caches for clips, decoded backgrounds and characters.
pub struct StageRenderer {
    store: AssetStore,
    catalog: Arc<ThemeCatalog>,
    /// The other themes characters come from, loaded when first needed.
    /// Shared with forks.
    others: Arc<Mutex<HashMap<String, Option<Arc<ThemeCatalog>>>>>,
    clips: ClipCache,
    images: HashMap<PathBuf, Arc<Pixmap>>,
    backgrounds: HashMap<String, Arc<Pixmap>>,
    furniture: Pictures,
    characters: HashMap<String, CachedCharacter>,
    /// Y of the feet for each design, in its first pose.
    grounds: HashMap<String, f32>,
    voices: Arc<VoiceLevels>,
    /// Seconds the backdrop has been running on while the movie stands still.
    idle: f32,
    prebuilt: HashMap<PathBuf, Arc<Clip>>,
    /// Art-bounds centre of each prop clip, keyed by asset id.
    ///
    /// GoAnimate's `PropAssetImage` recentres a prop's loaded content on its
    /// bounding box, so the project's `x`/`y` position the art centre rather
    /// than the SWF registration point. The difference is invisible for most
    /// assets (their bounds are centred near the origin) but large for props
    /// like `lamp_floor` and `msp_road01`.
    prop_centers: HashMap<String, (f32, f32)>,
    font: FontArc,
}

impl StageRenderer {
    pub fn new(store: AssetStore, catalog: Arc<ThemeCatalog>) -> Self {
        Self {
            store,
            catalog,
            others: Arc::default(),
            clips: ClipCache::new(512),
            images: HashMap::new(),
            backgrounds: HashMap::new(),
            furniture: Pictures::default(),
            characters: HashMap::new(),
            grounds: HashMap::new(),
            voices: Arc::default(),
            idle: 0.0,
            prebuilt: HashMap::new(),
            prop_centers: HashMap::new(),
            font: load_bubble_font(),
        }
    }

    pub fn store(&self) -> &AssetStore {
        &self.store
    }

    /// Let the backdrop run on by itself, for editing.
    pub fn set_idle(&mut self, seconds: f32) {
        self.idle = seconds;
    }

    /// Whether the backdrop or its furniture moves by itself.
    pub fn backdrop_moves(&mut self, scene: &Scene) -> bool {
        let runs = |clip: &Clip| clip.frames.len() > 1 && clip.stop_frame.is_none();
        let backdrop = scene.background.as_ref().and_then(|bg| self.backdrop_clip(bg));
        backdrop.is_some_and(|clip| runs(&clip))
            || scene
                .props
                .iter()
                .filter(|p| p.attached && !p.hidden)
                .any(|p| self.prop_clip(&p.asset_id).is_some_and(|clip| runs(&clip)))
    }

    pub fn catalog(&self) -> &ThemeCatalog {
        &self.catalog
    }

    /// A fresh renderer for the same assets, for use on another thread.
    pub fn fork(&self) -> Self {
        let mut copy = Self::new(self.store.clone(), self.catalog.clone());
        copy.voices = self.voices.clone();
        copy.others = self.others.clone();
        copy
    }

    /// The theme a character comes from. Videos can mix themes: a character
    /// is drawn with the actions, faces and art of its own theme. One whose
    /// theme is missing, or does not know it, is looked for in the video's.
    pub fn catalog_for(&self, character: &Character) -> Arc<ThemeCatalog> {
        let home = &self.catalog;
        let theme = character.theme_id.as_str();
        if theme.is_empty() || theme == home.id {
            return home.clone();
        }
        let mut others = self.others.lock().unwrap_or_else(|e| e.into_inner());
        let found = others
            .entry(theme.to_string())
            .or_insert_with(|| load_catalog(&self.store, theme).ok().map(Arc::new))
            .clone();
        let knows = |c: &Arc<ThemeCatalog>| match character.kind {
            CharacterKind::Prebuilt => character.prebuilt_id.as_deref().and_then(|id| c.prebuilt(id)).is_some(),
            _ => c.bodyshape(&character.bodyshape).is_some(),
        };
        found.filter(knows).unwrap_or_else(|| home.clone())
    }

    pub fn set_catalog(&mut self, catalog: Arc<ThemeCatalog>) {
        self.catalog = catalog;
        self.images.clear();
        self.backgrounds.clear();
        self.furniture.clear();
        self.characters.clear();
        self.grounds.clear();
        self.prebuilt.clear();
        self.prop_centers.clear();
    }

    /// Drop cached raster data (used while scrubbing after asset edits).
    pub fn clear_caches(&mut self) {
        self.images.clear();
        self.backgrounds.clear();
        self.furniture.clear();
        self.characters.clear();
        self.prop_centers.clear();
    }

    /// Render a project frame into an RGBA canvas of exactly `out_w × out_h`.
    /// Stage art is letterboxed if the aspect ratio differs from 550×360.
    pub fn render_project(&mut self, project: &Project, t: f32, out_w: u32, out_h: u32) -> Pixmap {
        let mut out = Pixmap::new(out_w.max(1), out_h.max(1)).expect("pixmap");
        out.fill(SkColor::BLACK);
        let Some((scene_idx, local_t)) = project.scene_at(t) else {
            return out;
        };
        let Some(scene) = project.scenes.get(scene_idx) else {
            return out;
        };
        let vw = project.width.max(1) as f32;
        let vh = project.height.max(1) as f32;
        let (_, sw, sh) = stage_fit(vw, vh, out_w, out_h);
        let stage = self.render_scene(project, scene, local_t, sw, sh);
        let x = ((out_w.saturating_sub(sw)) / 2) as i32;
        let y = ((out_h.saturating_sub(sh)) / 2) as i32;
        out.draw_pixmap(
            x,
            y,
            stage.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        out
    }

    /// Render one scene into a stage-sized pixmap.
    ///
    /// `stage_w`/`stage_h` are the raster dimensions of the 550×360 virtual
    /// stage; the virtual→raster scale is derived from them so camera maths
    /// stays in classic stage units.
    pub fn render_scene(
        &mut self,
        project: &Project,
        scene: &Scene,
        local_t: f32,
        stage_w: u32,
        stage_h: u32,
    ) -> Pixmap {
        self.render_view(project, scene, local_t, stage_w, stage_h, StageView::default())
    }

    /// [`Self::render_scene`] with control over what is shown. The picture is
    /// larger than the stage by the view's margin on every side.
    pub fn render_view(
        &mut self,
        project: &Project,
        scene: &Scene,
        local_t: f32,
        stage_w: u32,
        stage_h: u32,
        view: StageView,
    ) -> Pixmap {
        let (stage_w, stage_h) = (stage_w.max(1), stage_h.max(1));
        let (mx, my) = view.margin;
        let mut canvas = Pixmap::new(stage_w + 2 * mx, stage_h + 2 * my).expect("pixmap");
        let paper = |canvas: &mut Pixmap, color: SkColor| {
            let mut paint = Paint::default();
            paint.set_color(color);
            let screen = tiny_skia::Rect::from_xywh(
                mx as f32,
                my as f32,
                stage_w as f32,
                stage_h as f32,
            );
            canvas.fill_rect(screen.expect("not empty"), &paint, Transform::identity(), None);
        };
        if !view.clear {
            paper(&mut canvas, SkColor::WHITE);
        }
        let vw = project.width.max(1) as f32;
        let vh = project.height.max(1) as f32;
        let sx = stage_w as f32 / vw;
        let sy = stage_h as f32 / vh;
        let base = Mat {
            a: sx,
            d: sy,
            tx: mx as f32,
            ty: my as f32,
            ..Mat::IDENTITY
        };
        let now = Moment {
            t: local_t,
            scene_duration: scene.duration,
            size: (vw, vh),
        };

        // Background is composed at stage resolution and cached by asset id.
        let camera = if view.camera {
            scene.camera.sampled(local_t)
        } else {
            zapper_core::Camera::default()
        };
        let cam = camera_matrix(project, &camera);
        // Each shake or flip moves everything listed before it.
        let moved = |inside: bool| {
            scene
                .effects
                .iter()
                .filter(|e| !view.editing && e.inside_camera == inside)
                .filter_map(|e| effects::scene_motion(e, now))
                .fold(Mat::IDENTITY, |all, m| m * all)
        };
        let world = base * moved(false) * cam * moved(true);

        if let Some(bg) = &scene.background {
            if let Some(color) = bg.color.as_deref().and_then(parse_hex) {
                paper(&mut canvas, SkColor::from_rgba8(color[0], color[1], color[2], 255));
            }
            // Most backgrounds are vector art. For zoomed shots, draw them with
            // enough detail for the closest point of the whole scene, so one
            // picture serves every frame.
            let keys = if view.camera { scene.camera.keys.as_slice() } else { &[] };
            let closest = keys.iter().map(|k| k.zoom).fold(camera.zoom, f32::max);
            let detail = closest.ceil().clamp(1.0, MAX_BACKGROUND_DETAIL);
            let detail = detail.min((4096.0 / stage_w.max(stage_h) as f32).max(1.0));
            let (bg_w, bg_h) = (
                (stage_w as f32 * detail) as u32,
                (stage_h as f32 * detail) as u32,
            );
            if let Some(pixmap) = self.background_for(bg, local_t + self.idle, bg_w, bg_h, vw, vh) {
                let (pad_x, pad_y) = background_pad(bg_w, bg_h, vw, vh);
                let world = world * backdrop_matrix(bg, vw, vh);
                let close = |a: f32, b: f32| (a - b).abs() < 0.0001;
                let plain = detail == 1.0
                    && close(world.a, base.a)
                    && close(world.d, base.d)
                    && close(world.b, 0.0)
                    && close(world.c, 0.0)
                    && close(world.tx, base.tx)
                    && close(world.ty, base.ty);
                let (x, y, quality, xform) = if plain {
                    let (x, y) = (mx as i32 - pad_x as i32, my as i32 - pad_y as i32);
                    (x, y, FilterQuality::Nearest, Transform::identity())
                } else {
                    // Smooth edges in zoomed, panning and shaking shots.
                    let m = world * scale(vw / bg_w as f32, vh / bg_h as f32);
                    let (x, y) = (-(pad_x as i32), -(pad_y as i32));
                    (x, y, FilterQuality::Bilinear, to_transform(m))
                };
                let paint = PixmapPaint {
                    quality,
                    ..Default::default()
                };
                canvas.draw_pixmap(x, y, pixmap.as_ref().as_ref(), &paint, xform, None);
            }
        }

        enum Item<'a> {
            Prop(&'a PropObject),
            Actor(&'a zapper_core::Actor),
            Bubble(&'a Bubble),
            Effect(&'a EffectObject),
        }

        let mut items: Vec<(i32, usize, Item)> = Vec::new();
        for prop in &scene.props {
            if prop.visible_at(local_t, scene.duration) {
                items.push((prop.layer, items.len(), Item::Prop(prop)));
            }
        }
        for actor in &scene.actors {
            if actor.visible_at(local_t, scene.duration) {
                items.push((actor.layer, items.len(), Item::Actor(actor)));
            }
        }
        for bubble in &scene.bubbles {
            if bubble.visible_at(local_t) {
                items.push((bubble.layer, items.len(), Item::Bubble(bubble)));
            }
        }
        for effect in &scene.effects {
            if effect.visible_at(local_t, scene.duration) {
                items.push((effect.layer, items.len(), Item::Effect(effect)));
            }
        }
        items.sort_by_key(|(layer, order, _)| (*layer, *order));

        // An enter or exit effect under way: what it is and how much is seen.
        // While editing everything is seen whole, so it can be picked.
        let showing = |enter: &Option<Transition>, exit: &Option<Transition>, start: f32, end: f32| {
            let ends = (enter.as_ref(), exit.as_ref());
            Transition::progress(ends, start, end, local_t).filter(|_| !view.editing)
        };
        for (_, _, item) in items {
            match item {
                Item::Prop(prop) => {
                    let end = if prop.duration <= 0.0 { scene.duration } else { prop.start + prop.duration };
                    let effect = showing(&prop.enter, &prop.exit, prop.start, end).map(|(t, seen)| (t, seen, sx));
                    if let Some(clip) = self.prop_clip(&prop.asset_id) {
                        let idle = if prop.attached { self.idle } else { 0.0 };
                        let f = object_frame(&clip, (local_t - prop.start) * zapper_core::playing_speed(prop.speed) + idle);
                        let (px, py, psx, psy, prot, pflip) =
                            prop.transform_at(local_t, scene.duration);
                        let (cx, cy) = self.prop_center(&prop.asset_id, &clip);
                        let mut m = translate(px, py) * rotate(prot) * scale(psx, psy);
                        if pflip {
                            m = m * scale(-1.0, 1.0);
                        }
                        // The project positions the prop's art centre, matching
                        // GoAnimate's recentred prop loader.
                        m = m * translate(-cx, -cy);
                        let mut palette = Palette::default();
                        for (role, hex) in &prop.colors {
                            if let Some(c) = parse_hex(hex) {
                                palette.set_role(role.clone(), c);
                            }
                        }
                        let place = world * m;
                        // Furniture that stands still is drawn once.
                        let still = prop.motion.is_none() && effect.is_none() && mixes_plainly(&clip, f);
                        let key = still.then(|| {
                            let size = (canvas.width(), canvas.height(), prop.opacity_at(local_t, scene.duration));
                            format!("{}|{f}|{place:?}|{size:?}|{:?}", prop.asset_id, prop.colors)
                        });
                        let draw = |canvas: &mut Pixmap| {
                            draw_clip(canvas, &clip, f, place, prop.opacity_at(local_t, scene.duration), &palette);
                        };
                        match key {
                            Some(key) => self.furniture.draw(&mut canvas, key, draw),
                            None => in_part(&mut canvas, effect, draw),
                        }
                    }
                }
                Item::Actor(actor) => {
                    let effect = showing(&actor.enter, &actor.exit, actor.start, actor.end(scene.duration));
                    let effect = effect.map(|(t, seen)| (t, seen, sx));
                    in_part(&mut canvas, effect, |canvas| {
                        self.draw_actor(canvas, project, actor, local_t, scene.duration, world);
                    });
                }
                Item::Effect(effect) if effect.scripted().is_some() => {
                    use zapper_core::ScriptedEffect::{FadeIn, FadeOut};
                    let fade = matches!(effect.scripted(), Some(FadeIn | FadeOut));
                    if !(view.editing && fade) {
                        effects::draw(&mut canvas, effect, now, world);
                    }
                }
                Item::Effect(effect) => {
                    if let Some(clip) = self.effect_clip(&effect.asset_id) {
                        let f = object_frame(&clip, local_t - effect.start);
                        let mut m = translate(effect.x, effect.y)
                            * rotate(effect.rotation)
                            * scale(effect.scale, effect.scale);
                        if effect.scale < 0.0 {
                            m = m * scale(-1.0, 1.0);
                        }
                        draw_clip(
                            &mut canvas,
                            &clip,
                            f,
                            world * m,
                            effect.opacity,
                            &Palette::default(),
                        );
                    }
                }
                Item::Bubble(bubble) => {
                    let effect = showing(&bubble.enter, &bubble.exit, bubble.start, bubble.start + bubble.duration);
                    let effect = effect.map(|(t, seen)| (t, seen, sx));
                    in_part(&mut canvas, effect, |canvas| self.draw_bubble(canvas, bubble, world));
                }
            }
        }

        // Speech cues that do not have a hand-placed bubble get the automatic
        // classic speech bubble above the speaker.
        for actor in &scene.actors {
            if !actor.visible_at(local_t, scene.duration) {
                continue;
            }
            if let Some(speech) = actor.speech_at(local_t - actor.start) {
                if !speech.show_bubble || speech.text.trim().is_empty() {
                    continue;
                }
                let bubble = auto_bubble(actor, speech, local_t, scene.duration);
                self.draw_bubble(&mut canvas, &bubble, world);
            }
        }

        for effect in &scene.effects {
            if effect.visible_at(local_t, scene.duration) {
                effects::recolor(&mut canvas, effect);
            }
        }
        canvas
    }

    fn draw_actor(
        &mut self,
        canvas: &mut Pixmap,
        project: &Project,
        actor: &zapper_core::Actor,
        scene_t: f32,
        scene_duration: f32,
        world: Mat,
    ) {
        let Some(character) = project.character(&actor.character_id) else {
            return;
        };
        let local_t = (scene_t - actor.start).max(0.0);
        let catalog = self.catalog_for(character);
        let pose = zapper_core::evaluate_actor(actor, &catalog, character, local_t);

        if character.kind == CharacterKind::Prebuilt {
            self.draw_prebuilt_actor(canvas, actor, character, local_t, scene_duration, &pose, world);
            return;
        }

        let cached = self.character_assets(character, &pose, Extras::of(actor));
        let palette = Palette::for_character(&catalog, character);
        let m = actor_place(actor, cached.ground, local_t, scene_duration);
        let drawn = self.drawn_pose(actor, &pose, local_t);
        render_character(canvas, &cached.assets, &palette, world * m, &drawn, actor.opacity_at(local_t, scene_duration));
    }

    fn drawn_pose(&self, actor: &zapper_core::Actor, pose: &zapper_core::ActorPose, t: f32) -> Pose {
        Pose {
            frame: (pose.action_time * 24.0 + 0.001).floor().max(0.0) as usize,
            looped: pose.looped,
            loudness: self.loudness(actor, t),
        }
    }

    /// Where the parts of a modular character are at a moment of its scene.
    pub fn anatomy(&mut self, project: &Project, actor: &zapper_core::Actor, t: f32) -> Option<Anatomy> {
        let character = project.character(&actor.character_id)?;
        if character.kind == CharacterKind::Prebuilt {
            return None;
        }
        let t = (t - actor.start).max(0.0);
        let pose = zapper_core::evaluate_actor(actor, &self.catalog_for(character), character, t);
        let cached = self.character_assets(character, &pose, Extras::of(actor));
        let place = actor_place(actor, cached.ground, t, t.max(0.0001));
        let drawn = self.drawn_pose(actor, &pose, t);
        let assets = &cached.assets;
        let boxes = assets.boxes(&drawn);
        Some(Anatomy {
            parts: boxes.into_iter().map(|(k, b)| (k, transform_box(place, b))).collect(),
            neck: place * assets.neck(&drawn)?,
            fixed: assets.head.iter().filter(|p| p.fixed).map(|p| p.category.clone()).collect(),
        })
    }

    /// One part of a character's design on its own, on nothing.
    pub fn part_picture(&mut self, character: &Character, category: &str, side: u32) -> Option<Pixmap> {
        let mut actor = zapper_core::Actor::new(character, 0);
        let catalog = self.catalog_for(character);
        if let Some(shape) = catalog.bodyshape(&character.bodyshape) {
            actor.cues[0].action_id = shape.default_action.clone();
        }
        let pose = zapper_core::evaluate_actor(&actor, &catalog, character, 0.0);
        let cached = self.character_assets(character, &pose, Extras::default());
        let palette = Palette::for_character(&catalog, character);
        let drawn = self.drawn_pose(&actor, &pose, 0.0);
        cached.assets.part_picture(category, &palette, &drawn, side)
    }

    /// How loud a character's voice is right now, from 0 to 100.
    fn loudness(&self, actor: &zapper_core::Actor, local_t: f32) -> f32 {
        let Some(speech) = actor.speech_at(local_t) else {
            return 0.0;
        };
        let age = (local_t - speech.time).max(0.0) + speech.trim.max(0.0);
        match self.voices.get(&speech.voice_key()) {
            Some(levels) => levels.get((age * VOICE_RATE) as usize).copied().unwrap_or(0.0),
            None => babble(age, speech.duration),
        }
    }

    fn draw_prebuilt_actor(
        &mut self,
        canvas: &mut Pixmap,
        actor: &zapper_core::Actor,
        character: &Character,
        local_t: f32,
        scene_duration: f32,
        pose: &zapper_core::ActorPose,
        world: Mat,
    ) {
        let catalog = self.catalog_for(character);
        let Some(pb) = character
            .prebuilt_id
            .as_deref()
            .and_then(|id| catalog.prebuilt(id))
        else {
            return;
        };
        let Some(file) = prebuilt_action_file(&catalog, &pb.id, &pose.action_id) else {
            return;
        };
        let path = self
            .store
            .prebuilt_char_action(&catalog.id, &pb.folder, &file);
        let Some(clip) = self.load_clip(&path) else {
            return;
        };
        let len = clip.frames.len().max(1);
        // The classic player advanced every clip one frame per 24 fps tick.
        let running = (pose.action_time * 24.0 + 0.001).floor().max(0.0) as usize;
        let f = match clip.stop_frame {
            Some(stop) => running.min(stop as usize).min(len - 1),
            None if pose.looped => running % len,
            None => running.min(len - 1),
        };
        let ground = prebuilt_ground(&clip);
        let ground = match actor.anchor {
            zapper_core::ActorAnchor::Feet => ground,
            zapper_core::ActorAnchor::Origin => 0.0,
        };
        let (ax, ay, width, height, arot, aflip) = actor.transform_at(local_t, scene_duration);
        let mut m = translate(ax, ay)
            * rotate(arot)
            * scale(width, height)
            * translate(0.0, -ground);
        if aflip {
            m = m * scale(-1.0, 1.0);
        }
        let xform = world * m;
        let palette = Palette::for_character(&catalog, character);
        let (frames, nodes) = match &clip.flipped {
            Some(art) if aflip => (&art.frames, &art.nodes),
            _ => (&clip.frames, &clip.nodes),
        };
        let Some(ops) = frames.get(f).map(|f| f.ops.as_slice()) else {
            return;
        };
        let alpha = actor.opacity_at(local_t, scene_duration);

        // A facial clip takes the place of the built-in head: same position and
        // same depth, so arms raised in front of the face stay in front.
        let facial = self.prebuilt_facial(&catalog, &pb.id, pose.facial_id.as_deref());
        let slot = ops.iter().position(|op| op.default_head);
        let facial = facial.filter(|_| slot.is_some());
        let head = nodes.get(f).and_then(|n| n.get("theHead")).map(|n| n.matrix);
        // Something worn goes in the head's container, so it needs one.
        let wear = actor.worn.as_deref().filter(|_| head.is_some()).and_then(|w| self.prop_clip_in(&catalog, w));
        if facial.is_none() && wear.is_none() {
            draw_ops(canvas, ops, &clip.images, xform, alpha, &palette);
            return;
        }
        let head = head.unwrap_or(Mat::IDENTITY);
        // Replacement heads and worn things keep their own size however the
        // body is scaled.
        let (hx, hy) = (head.a.hypot(head.b).max(0.01), head.c.hypot(head.d).max(0.01));
        let unit = head * scale(1.0 / hx, 1.0 / hy);

        let body = |ops| Section::new(ops, &clip.images, xform);
        let face = facial.as_ref().and_then(|facial| facial.frames.get(looped_frame(facial, running as f32)));
        // The built-in head ends after its last piece.
        let head_end = ops.iter().rposition(|op| op.default_head).map_or(ops.len(), |i| i + 1);
        let split = if face.is_some() { slot.unwrap_or(head_end) } else { head_end };
        let mut drawing = Vec::new();
        for run in ops[..split].chunk_by(|a, b| a.default_head == b.default_head) {
            drawing.push(body(run));
        }
        if let (Some(face), Some(facial)) = (face, &facial) {
            drawing.push(Section::new(&face.ops, &facial.images, xform * unit));
        }
        if let Some(wear) = &wear {
            // The top of the head, in the units of its container.
            let top = match face {
                Some(face) => ops_bounds(&face.ops, scale(1.0 / hx, 1.0 / hy)),
                None => {
                    let built_in: Vec<_> = ops.iter().filter(|op| op.default_head).cloned().collect();
                    ops_bounds(&built_in, head.inverse().unwrap_or(Mat::IDENTITY))
                }
            };
            let top = top.map_or(0.0, |b| b.1);
            let i = running % wear.frames.len().max(1);
            if let Some(frame) = wear.frames.get(i) {
                let lift = crate::character::wear_lift(wear, i, top);
                for run in frame.ops.chunk_by(|a, b| a.wear_top == b.wear_top) {
                    let at = if run[0].wear_top { xform * unit * lift } else { xform * unit };
                    drawing.push(Section::new(run, &wear.images, at));
                }
            }
        }
        for run in ops[split..].chunk_by(|a, b| a.default_head == b.default_head) {
            if face.is_none() || !run[0].default_head {
                drawing.push(body(run));
            }
        }
        draw_sections(canvas, &drawing, alpha, &palette);
    }

    /// On-screen box of an object, in stage units after the camera.
    ///
    /// This measures the artwork actually drawn at `local_t`, so selecting and
    /// clicking work for moving objects and zoomed cameras.
    pub fn object_bounds(
        &mut self,
        project: &Project,
        scene: &Scene,
        object: StageObject,
        local_t: f32,
    ) -> Option<[f32; 4]> {
        let (m, art) = self.object_art(project, scene, object, local_t)?;
        let cam = camera_matrix(project, &scene.camera.sampled(local_t));
        Some(transform_box(cam * m, art))
    }

    /// The corners of an object's own box before the camera, clockwise from its
    /// top left. The box turns with the object.
    pub fn object_corners(
        &mut self,
        project: &Project,
        scene: &Scene,
        object: StageObject,
        local_t: f32,
    ) -> Option<[(f32, f32); 4]> {
        let (m, (x0, y0, x1, y1)) = self.object_art(project, scene, object, local_t)?;
        let mut corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| m.apply(x, y));
        if m.a * m.d - m.b * m.c < 0.0 {
            // Mirrored art; keep the corners clockwise on screen.
            corners.swap(0, 1);
            corners.swap(2, 3);
        }
        Some(corners)
    }

    fn object_art(
        &mut self,
        project: &Project,
        scene: &Scene,
        object: StageObject,
        local_t: f32,
    ) -> Option<(Mat, (f32, f32, f32, f32))> {
        Some(match object {
            StageObject::Actor(actor) => {
                let character = project.character(&actor.character_id)?;
                let t = (local_t - actor.start).max(0.0);
                let catalog = self.catalog_for(character);
                let pose = zapper_core::evaluate_actor(actor, &catalog, character, t);
                let (x, y, w, h, rot, flip) = actor.transform_at(t, scene.duration);
                let (art, ground) = if character.kind == CharacterKind::Prebuilt {
                    let pb = catalog.prebuilt(character.prebuilt_id.as_deref()?)?;
                    let file = prebuilt_action_file(&catalog, &pb.id, &pose.action_id)?;
                    let path = self
                        .store
                        .prebuilt_char_action(&catalog.id, &pb.folder, &file);
                    let clip = self.load_clip(&path)?;
                    (art_bounds(&clip)?, prebuilt_ground(&clip))
                } else {
                    let cached = self.character_assets(character, &pose, Extras::default());
                    (character_bounds(&cached.assets, &Pose::default())?, cached.ground)
                };
                let ground = match actor.anchor {
                    zapper_core::ActorAnchor::Feet => ground,
                    zapper_core::ActorAnchor::Origin => 0.0,
                };
                let m = translate(x, y)
                    * rotate(rot)
                    * scale(if flip { -w } else { w }, h)
                    * translate(0.0, -ground);
                (m, art)
            }
            StageObject::Prop(prop) => {
                let clip = self.prop_clip(&prop.asset_id)?;
                let (cx, cy) = self.prop_center(&prop.asset_id, &clip);
                let (x, y, sx, sy, rot, flip) = prop.transform_at(local_t, scene.duration);
                let m = translate(x, y)
                    * rotate(rot)
                    * scale(if flip { -sx } else { sx }, sy)
                    * translate(-cx, -cy);
                (m, crate::character::clip_bounds(&clip, Mat::IDENTITY)?)
            }
            StageObject::Effect(effect) => {
                let clip = self.effect_clip(&effect.asset_id)?;
                let m = translate(effect.x, effect.y)
                    * rotate(effect.rotation)
                    * scale(effect.scale, effect.scale);
                (m, crate::character::clip_bounds(&clip, Mat::IDENTITY)?)
            }
            StageObject::Bubble(b) => (Mat::IDENTITY, (b.x, b.y, b.x + b.w, b.y + b.h)),
            StageObject::Backdrop => {
                let bg = scene.background.as_ref()?;
                let (vw, vh) = (project.width as f32, project.height as f32);
                (backdrop_matrix(bg, vw, vh), (0.0, 0.0, vw, vh))
            }
            StageObject::BackdropPart(depth) => {
                let bg = scene.background.as_ref()?;
                let (vw, vh) = (project.width as f32, project.height as f32);
                let clip = self.backdrop_clip(bg)?;
                let place = part_matrix(&clip, depth, bg.parts.get(&depth))?;
                let frame = clip.frames.get(object_frame(&clip, local_t + self.idle))?;
                let art = piece_bounds(frame, depth).or_else(|| usual_bounds(&clip, depth))?;
                let m = backdrop_matrix(bg, vw, vh) * translate(0.0, -backdrop_offset(vh));
                (m * place, art)
            }
        })
    }

    fn prebuilt_facial(
        &mut self,
        catalog: &ThemeCatalog,
        char_id: &str,
        wanted: Option<&str>,
    ) -> Option<Arc<Clip>> {
        let pb = catalog.prebuilt(char_id)?;
        if pb.facials.is_empty() {
            return None;
        }
        let wanted = wanted.unwrap_or("head_neutral");
        let pick = pb
            .facials
            .iter()
            .find(|f| f.id == wanted || f.file == wanted)
            .or_else(|| {
                if wanted.contains("talk") {
                    pb.facials
                        .iter()
                        .find(|f| f.id.contains("talk") && !f.id.contains("happy"))
                } else {
                    None
                }
            })
            .or_else(|| pb.facials.iter().find(|f| f.id.contains("neutral")))
            .or_else(|| pb.facials.first())?;
        let path = self.store.prebuilt_char_action(
            &catalog.id,
            &pb.folder,
            &format!("head/{}", pick.file),
        );
        self.load_clip(&path)
    }

    fn character_assets(
        &mut self,
        character: &Character,
        pose: &zapper_core::ActorPose,
        extras: Extras,
    ) -> CachedCharacter {
        let shape = Some(character.bodyshape.as_str());
        let catalog = self.catalog_for(character);
        let doing = Performance {
            action: &pose.action_id,
            faces: resolve_face_states(
                &catalog,
                shape,
                &pose.action_id,
                pose.facial_id.as_deref(),
            ),
            look_at_camera: extras.look_at_camera,
            speaking: pose.speaking,
            held: extras.held,
            worn: extras.worn,
        };
        // Everything that decides which files are used and how they are placed.
        // Colours are applied while drawing.
        let design = format!("{}{}{:?}{:?}", catalog.id, character.bodyshape, character.parts, character.figure);
        let key = format!("{design}{doing:?}");
        if let Some(c) = self.characters.get(&key) {
            return c.clone();
        }
        let load = |doing: &Performance| {
            load_character_assets(&self.store, &catalog, &self.clips, character, doing)
        };
        let assets = Arc::new(load(&doing));
        // The feet of the first pose, so a change of action does not move the
        // character up or down.
        let ground = match self.grounds.get(&design) {
            Some(ground) => *ground,
            None => {
                let shape = catalog.bodyshape(&character.bodyshape);
                let action = shape.map_or("stand", |s| s.default_action.as_str());
                let ground = character_ground(&load(&Performance { action, ..Default::default() }));
                self.grounds.insert(design, ground);
                ground
            }
        };
        let entry = CachedCharacter { assets, ground };
        if self.characters.len() > 256 {
            self.characters.clear();
            self.grounds.clear();
        }
        self.characters.insert(key, entry.clone());
        entry
    }

    /// Tell the renderer how loud each voice is, 24 times a second, so mouths
    /// can follow it. See [`VoiceLevels`].
    pub fn set_voice_levels(&mut self, levels: Arc<VoiceLevels>) {
        self.voices = levels;
    }

    fn prop_center(&mut self, asset_id: &str, clip: &Clip) -> (f32, f32) {
        if let Some(c) = self.prop_centers.get(asset_id) {
            return *c;
        }
        let c = crate::character::clip_bounds(clip, Mat::IDENTITY)
            .map(|(x0, y0, x1, y1)| ((x0 + x1) * 0.5, (y0 + y1) * 0.5))
            .unwrap_or((0.0, 0.0));
        if self.prop_centers.len() > 2048 {
            self.prop_centers.clear();
        }
        self.prop_centers.insert(asset_id.to_string(), c);
        c
    }

    fn prop_clip(&mut self, asset_id: &str) -> Option<Arc<Clip>> {
        let home = self.catalog.clone();
        self.prop_clip_in(&home, asset_id)
    }

    /// A prop named the way a theme names it: its own file name, or
    /// `theme.file` for another theme's.
    fn prop_clip_in(&mut self, catalog: &ThemeCatalog, asset_id: &str) -> Option<Arc<Clip>> {
        let entry = catalog.props.iter().find(|e| e.id == asset_id || e.file == asset_id);
        let file = entry.map(|e| e.file.as_str()).unwrap_or(asset_id);
        let path = self.store.resolve_theme_asset(&catalog.id, AssetKind::Prop, file)?;
        self.load_clip(&path)
    }

    /// How long an effect takes to be seen once.
    pub fn effect_seconds(&mut self, asset_id: &str) -> Option<f32> {
        let clip = self.effect_clip(asset_id)?;
        let frames = clip.stop_frame.map_or(clip.frames.len(), |f| f as usize + 1);
        Some(frames.min(clip.frames.len()) as f32 / 24.0)
    }

    fn effect_clip(&mut self, asset_id: &str) -> Option<Arc<Clip>> {
        let entry = self
            .catalog
            .effects
            .iter()
            .find(|e| e.id == asset_id || e.file == asset_id);
        let file = entry.map(|e| e.file.as_str()).unwrap_or(asset_id);
        let path = self
            .store
            .resolve_theme_asset(&self.catalog.id, AssetKind::Effect, file)?;
        self.load_clip(&path)
    }

    fn load_clip(&mut self, path: &Path) -> Option<Arc<Clip>> {
        if let Some(c) = self.prebuilt.get(path) {
            return Some(c.clone());
        }
        let clip = self.clips.load_animated(path).ok()?;
        if self.prebuilt.len() > 512 {
            self.prebuilt.clear();
        }
        self.prebuilt.insert(path.to_path_buf(), clip.clone());
        Some(clip)
    }

    fn load_image(&mut self, path: &Path) -> Option<Arc<Pixmap>> {
        if let Some(p) = self.images.get(path) {
            return Some(p.clone());
        }
        let pixmap = crate::draw::load_image(path).ok()?;
        let pixmap = Arc::new(pixmap);
        if self.images.len() > 256 {
            self.images.clear();
        }
        self.images.insert(path.to_path_buf(), pixmap.clone());
        Some(pixmap)
    }

    /// The art file of a backdrop.
    fn backdrop_path(&self, bg: &SceneBackground) -> Option<PathBuf> {
        let in_theme = |e: &&zapper_core::AssetEntry| e.id == bg.asset_id;
        let own = bg.file.as_deref().filter(|f| !f.is_empty());
        own.and_then(|file| self.resolve_background_path(file, &bg.asset_id))
            .or_else(|| {
                let catalog = &self.catalog;
                let entry = (!bg.asset_id.is_empty())
                    .then(|| {
                        let composite = catalog.composites.iter().find(in_theme);
                        composite.or_else(|| catalog.backgrounds.iter().find(in_theme))
                    })
                    .flatten();
                let file = entry.map_or("", |e| e.file.as_str());
                self.resolve_background_path(file, &bg.asset_id)
            })
    }

    fn backdrop_clip(&mut self, bg: &SceneBackground) -> Option<Arc<Clip>> {
        let path = self.backdrop_path(bg)?;
        let vector = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("swf"));
        vector.then(|| self.load_clip(&path)).flatten()
    }

    /// The drawing of the backdrop that is seen at a point of the scene.
    pub fn backdrop_at(
        &mut self,
        project: &Project,
        scene: &Scene,
        (x, y): (f32, f32),
        local_t: f32,
    ) -> Option<BackdropSpot> {
        let bg = scene.background.as_ref()?;
        let (vw, vh) = (project.width as f32, project.height as f32);
        let Some(clip) = self.backdrop_clip(bg) else {
            return Some(BackdropSpot::Whole);
        };
        let place = backdrop_matrix(bg, vw, vh) * translate(0.0, -backdrop_offset(vh));
        let frame = clip.frames.get(object_frame(&clip, local_t + self.idle))?;
        for piece in frame.pieces.iter().rev() {
            let change = bg.parts.get(&piece.depth);
            if change.is_some_and(|c| c.removed) {
                continue;
            }
            let Some(m) = part_matrix(&clip, piece.depth, change) else { continue };
            let ops = &frame.ops[piece.start..piece.end];
            let Some(art) = ops_bounds(ops, place * m) else { continue };
            if x < art.0 || x > art.2 || y < art.1 || y > art.3 {
                continue;
            }
            // The art itself counts, not the box around it.
            let mut dot = Pixmap::new(3, 3).expect("pixmap");
            let here = translate(1.5 - x, 1.5 - y) * place * m;
            draw_ops(&mut dot, ops, &clip.images, here, 1.0, &Palette::default());
            if dot.pixels().iter().all(|p| p.alpha() < 40) {
                continue;
            }
            let size = usual_bounds(&clip, piece.depth).unwrap_or(art);
            let wide = size.2.min(vw) - size.0.max(0.0);
            let high = size.3.min(vh) - size.1.max(0.0);
            // Walls and skies are the backdrop itself.
            return Some(if wide > vw * 0.85 && high > vh * 0.55 {
                BackdropSpot::Whole
            } else {
                BackdropSpot::Part(piece.depth)
            });
        }
        Some(BackdropSpot::Whole)
    }

    /// The scene's backdrop `t` seconds into the scene, with [`BLEED`] around it.
    fn background_for(
        &mut self,
        bg: &SceneBackground,
        t: f32,
        stage_w: u32,
        stage_h: u32,
        vw: f32,
        vh: f32,
    ) -> Option<Arc<Pixmap>> {
        let in_theme = |e: &&zapper_core::AssetEntry| e.id == bg.asset_id;
        let entry = (!bg.asset_id.is_empty())
            .then(|| {
                let composite = self.catalog.composites.iter().find(in_theme);
                composite.or_else(|| self.catalog.backgrounds.iter().find(in_theme))
            })
            .flatten();
        let thumb = entry.and_then(|e| e.thumb.clone());
        let path = self.backdrop_path(bg);
        let is_clip = path
            .as_deref()
            .and_then(Path::extension)
            .is_some_and(|e| e.eq_ignore_ascii_case("swf"));
        let clip = path.as_deref().filter(|_| is_clip).and_then(|p| self.load_clip(p));
        // Many backgrounds move: flags wave, crowds cheer, lights flicker.
        let frame = clip.as_deref().map_or(0, |clip| object_frame(clip, t));

        let mut key = format!("{}|{:?}|{frame}:{stage_w}x{stage_h}", bg.asset_id, path);
        for (role, hex) in &bg.colors {
            key.push_str(&format!("|{role}={hex}"));
        }
        if !bg.parts.is_empty() {
            key.push_str(&format!("|{:?}", bg.parts));
        }
        if let Some(p) = self.backgrounds.get(&key) {
            return Some(p.clone());
        }

        let (pad_x, pad_y) = background_pad(stage_w, stage_h, vw, vh);
        let mut pixmap = Pixmap::new(stage_w + 2 * pad_x, stage_h + 2 * pad_y).expect("pixmap");
        let picture = path.filter(|_| clip.is_none()).or_else(|| thumb.map(PathBuf::from));
        if let Some(clip) = clip {
            let mut palette = Palette::default();
            for (role, hex) in &bg.colors {
                if let Some(c) = parse_hex(hex) {
                    palette.set_role(role.clone(), c);
                }
            }
            // Background SWFs are authored at 550x360. The native Zapper stage
            // shows them 1:1; GoAnimate screens crop instead of stretching:
            // 354-high screens show the top, wide 310-high screens show the
            // centered band (22px down).
            let s = stage_w as f32 / vw;
            let m = translate(pad_x as f32, pad_y as f32 - backdrop_offset(vh) * s) * scale(s, s);
            if bg.parts.is_empty() {
                draw_clip(&mut pixmap, &clip, frame, m, 1.0, &palette);
            } else if let Some(art) = clip.frames.get(frame) {
                let ops = rearranged(&clip, art, &bg.parts);
                draw_ops(&mut pixmap, &ops, &clip.images, m, 1.0, &palette);
            }
        } else if let Some(img) = picture.and_then(|p| self.load_image(&p)) {
            let art = cover_pixmap(&img, stage_w, stage_h);
            let (x, y) = (pad_x as i32, pad_y as i32);
            let paint = PixmapPaint::default();
            pixmap.draw_pixmap(x, y, art.as_ref(), &paint, Transform::identity(), None);
        } else if bg.asset_id.is_empty() && bg.file.is_none() {
            return None;
        } else {
            pixmap.fill(SkColor::from_rgba8(214, 224, 235, 255));
        }

        let pixmap = Arc::new(pixmap);
        let bytes: usize = self.backgrounds.values().map(|p| p.data().len()).sum();
        if bytes + pixmap.data().len() > MAX_BACKGROUND_BYTES {
            self.backgrounds.clear();
        }
        self.backgrounds.insert(key, pixmap.clone());
        Some(pixmap)
    }

    fn resolve_background_path(&self, file: &str, asset_id: &str) -> Option<PathBuf> {
        let direct = PathBuf::from(file);
        if direct.is_file() {
            return Some(direct);
        }
        self.store
            .resolve_theme_asset(&self.catalog.id, AssetKind::Background, file)
            .or_else(|| {
                if asset_id.is_empty() {
                    None
                } else {
                    self.store.resolve_theme_asset(
                        &self.catalog.id,
                        AssetKind::Background,
                        asset_id,
                    )
                }
            })
    }

    // -- Bubbles ---------------------------------------------------------

    fn draw_bubble(&mut self, canvas: &mut Pixmap, bubble: &Bubble, world: Mat) {
        let w = bubble.w.max(40.0);
        let h = bubble.h.max(32.0);
        let fill = hex_color(&bubble.color, [255, 255, 255, 255]);
        let outline = hex_color(&bubble.outline, [32, 36, 43, 255]);
        let text_color = hex_color(&bubble.text_color, [32, 36, 43, 255]);
        let m = world * translate(bubble.x, bubble.y);
        let matrix = to_transform(m);

        let mut builder = PathBuilder::new();
        // Tails and the like are shapes of their own. In one path they would
        // cut holes wherever their outline runs against the body's.
        let mut extra: Vec<tiny_skia::Path> = Vec::new();
        match bubble.kind {
            BubbleKind::Speech => {
                rounded_rect(&mut builder, 1.5, 1.5, w - 3.0, h - 3.0, (h * 0.24).min(24.0));
                let tail_y = bubble.tail_y.max(10.0);
                let tx = w * 0.5 + bubble.tail_x;
                extra.extend(triangle(
                    (w * 0.5 - 15.0, h - 4.0),
                    (tx, h + tail_y),
                    (w * 0.5 + 13.0, h - 4.0),
                ));
            }
            BubbleKind::Thought => {
                builder.push_oval(
                    tiny_skia::Rect::from_ltrb(2.0, 2.0, w - 2.0, h - 2.0).unwrap(),
                );
                let tail_y = bubble.tail_y.max(14.0);
                let tx = w * 0.52 + bubble.tail_x;
                if let Some(p) = PathBuilder::from_circle(tx, h + tail_y * 0.35, 9.0) {
                    extra.push(p);
                }
                if let Some(p) =
                    PathBuilder::from_circle(tx + 10.0, h + tail_y * 0.7, 5.0)
                {
                    extra.push(p);
                }
                if let Some(p) = PathBuilder::from_circle(tx + 17.0, h + tail_y, 3.0) {
                    extra.push(p);
                }
            }
            BubbleKind::Shout => {
                starburst(&mut builder, w, h, 18, 0.78);
                let tail_y = bubble.tail_y.max(8.0);
                let tx = w * 0.5 + bubble.tail_x;
                // The burst's edge is ragged, so start well inside it.
                extra.extend(triangle(
                    (w * 0.5 - 12.0, h * 0.8),
                    (tx, h + tail_y),
                    (w * 0.5 + 12.0, h * 0.8),
                ));
            }
            BubbleKind::Caption => {
                builder.push_rect(tiny_skia::Rect::from_ltrb(1.0, 1.0, w - 1.0, h - 1.0).unwrap());
            }
            BubbleKind::Sign => {
                let board_h = (h - 12.0).max(20.0);
                rounded_rect(&mut builder, 2.0, 2.0, w - 4.0, board_h, 6.0);
                let post_w = (w * 0.045).max(5.0);
                let post = tiny_skia::Rect::from_ltrb(
                    w * 0.5 - post_w * 0.5,
                    board_h,
                    w * 0.5 + post_w * 0.5,
                    h,
                );
                extra.extend(post.map(PathBuilder::from_rect));
            }
            BubbleKind::Blank => {}
        }

        if bubble.kind != BubbleKind::Blank {
            if let Some(path) = builder.finish() {
                let mut paint = Paint::default();
                paint.set_color(SkColor::from_rgba8(fill[0], fill[1], fill[2], fill[3]));
                paint.anti_alias = true;
                // In bubble units; the matrix scales it along with the shape.
                let mut stroke = Stroke::default();
                stroke.width = 4.0;
                stroke.line_join = LineJoin::Round;
                let mut sp = Paint::default();
                sp.set_color(SkColor::from_rgba8(
                    outline[0],
                    outline[1],
                    outline[2],
                    outline[3],
                ));
                sp.anti_alias = true;
                // Filling last hides the lines where body and tail overlap, so
                // they read as one shape.
                for p in std::iter::once(&path).chain(&extra) {
                    canvas.stroke_path(p, &sp, &stroke, matrix, None);
                }
                for p in std::iter::once(&path).chain(&extra) {
                    canvas.fill_path(p, &paint, FillRule::Winding, matrix, None);
                }
            }
        }

        if bubble.text.trim().is_empty() {
            return;
        }
        let font_size = bubble.font_size.max(8.0);
        let max_w = (w - 18.0).max(24.0);
        let lines = wrap_text(&self.font, &bubble.text, font_size, max_w);
        let line_h = font_size * 1.18;
        let total_h = line_h * lines.len() as f32;
        let pad_top = if bubble.kind == BubbleKind::Sign {
            (h - 12.0 - total_h) * 0.5
        } else {
            (h - total_h) * 0.5
        };
        for (i, line) in lines.iter().enumerate() {
            let local_y = pad_top + i as f32 * line_h;
            let line_w = measure_text(&self.font, line, font_size);
            let local_x = (w - line_w) * 0.5;
            draw_text_at(
                canvas, &self.font, line, font_size, text_color, m, local_x, local_y,
            );
        }
    }
}

fn auto_bubble(
    actor: &zapper_core::Actor,
    speech: &SpeechCue,
    t: f32,
    scene_duration: f32,
) -> Bubble {
    let (x, y, _, height, _, _) = actor.transform_at((t - actor.start).max(0.0), scene_duration);
    let scale = height.max(0.2);
    let font_size = 17.0;
    let w = 230.0;
    let approx_lines = ((speech.text.chars().count() as f32 * font_size * 0.52) / (w - 24.0))
        .ceil()
        .max(1.0);
    let h = (approx_lines * font_size * 1.2 + 24.0).max(64.0);
    Bubble {
        id: "auto_speech".into(),
        kind: if speech.text.trim_end().ends_with('!') {
            BubbleKind::Shout
        } else {
            BubbleKind::Speech
        },
        text: speech.text.clone(),
        x: x - w * 0.5,
        y: y - 148.0 * scale - h,
        w,
        h,
        color: "#FFFFFF".into(),
        text_color: "#20242B".into(),
        outline: "#20242B".into(),
        font_size,
        start: 0.0,
        duration: 0.0,
        tail_x: 0.0,
        tail_y: 34.0,
        layer: 1000,
        hidden: false,
        locked: false,
        enter: None,
        exit: None,
    }
}

/// Draw something whole, or on a layer of its own the part of it an enter or
/// exit effect shows.
/// `zoom` is how many pixels a point of the video is drawn as.
fn in_part(canvas: &mut Pixmap, effect: Option<(Transition, f32, f32)>, draw: impl FnOnce(&mut Pixmap)) {
    let Some((transition, seen, zoom)) = effect else {
        draw(canvas);
        return;
    };
    if seen <= 0.0 {
        return;
    }
    let Some(mut layer) = Pixmap::new(canvas.width(), canvas.height()) else { return };
    draw(&mut layer);
    crate::transitions::apply(&mut layer, &transition, seen, zoom);
    canvas.draw_pixmap(0, 0, layer.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

fn triangle(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> Option<tiny_skia::Path> {
    let mut path = PathBuilder::new();
    path.move_to(a.0, a.1);
    path.line_to(b.0, b.1);
    path.line_to(c.0, c.1);
    path.close();
    path.finish()
}

/// An object that can be measured with [`StageRenderer::object_bounds`].
#[derive(Clone, Copy, Debug)]
pub enum StageObject<'a> {
    Actor(&'a zapper_core::Actor),
    Prop(&'a PropObject),
    Effect(&'a EffectObject),
    Bubble(&'a Bubble),
    /// The whole backdrop.
    Backdrop,
    /// One of the drawings in it, by its depth.
    BackdropPart(u16),
}

/// What is at a point of the backdrop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropSpot {
    /// The wall, the sky, or a picture without separate drawings.
    Whole,
    Part(u16),
}

/// Where a backdrop that was moved, resized or mirrored goes.
fn backdrop_matrix(bg: &SceneBackground, vw: f32, vh: f32) -> Mat {
    let size = bg.scale.max(0.01);
    let (cx, cy) = (vw * 0.5, vh * 0.5);
    translate(cx + bg.x, cy + bg.y)
        * scale(if bg.flip { -size } else { size }, size)
        * translate(-cx, -cy)
}

/// How much of the top of the art is cut off on this stage.
fn backdrop_offset(vh: f32) -> f32 {
    if vh >= 359.5 {
        0.0
    } else {
        (354.0 - vh) * 0.5
    }
}

type Box4 = (f32, f32, f32, f32);

fn piece_bounds(frame: &ClipFrame, depth: u16) -> Option<Box4> {
    let piece = frame.pieces.iter().find(|p| p.depth == depth)?;
    ops_bounds(&frame.ops[piece.start..piece.end], Mat::IDENTITY)
}

/// The box of a drawing when it is first seen. Size and angle are around its
/// middle, so animated art does not wobble.
fn usual_bounds(clip: &Clip, depth: u16) -> Option<Box4> {
    clip.frames.iter().find_map(|f| piece_bounds(f, depth))
}

/// What a change does to a drawing, in the space of the backdrop's art.
fn part_matrix(clip: &Clip, depth: u16, change: Option<&BackdropPart>) -> Option<Mat> {
    let b = usual_bounds(clip, depth)?;
    let Some(c) = change else { return Some(Mat::IDENTITY) };
    let (cx, cy) = ((b.0 + b.2) * 0.5, (b.1 + b.3) * 0.5);
    let size = c.scale.max(0.01);
    Some(
        translate(cx + c.x, cy + c.y)
            * rotate(c.rotation)
            * scale(if c.flip { -size } else { size }, size)
            * translate(-cx, -cy),
    )
}

/// One frame of a backdrop with its drawings where they were moved to.
fn rearranged(clip: &Clip, frame: &ClipFrame, parts: &BTreeMap<u16, BackdropPart>) -> Vec<DrawOp> {
    let mut ops = frame.ops.clone();
    for piece in frame.pieces.iter().rev() {
        let Some(change) = parts.get(&piece.depth) else { continue };
        if change.removed {
            ops.drain(piece.start..piece.end);
        } else if let Some(m) = part_matrix(clip, piece.depth, Some(change)) {
            for op in &mut ops[piece.start..piece.end] {
                op.matrix = m * op.matrix;
            }
        }
    }
    ops
}

/// Pixels of [`BLEED`] around a background of the given size.
fn background_pad(w: u32, h: u32, vw: f32, vh: f32) -> (u32, u32) {
    let pad = |px: u32, units: f32| (BLEED * px as f32 / units).round() as u32;
    (pad(w, vw), pad(h, vh))
}

/// Where a character's own space is in the scene.
fn actor_place(actor: &zapper_core::Actor, ground: f32, local_t: f32, scene_duration: f32) -> Mat {
    let (x, y, width, height, angle, flip) = actor.transform_at(local_t, scene_duration);
    let ground = match actor.anchor {
        zapper_core::ActorAnchor::Feet => ground,
        zapper_core::ActorAnchor::Origin => 0.0,
    };
    translate(x, y)
        * rotate(angle)
        * scale(width, height)
        * translate(0.0, -ground)
        * scale(if flip { -1.0 } else { 1.0 }, 1.0)
}

/// What an actor adds to their character's own design.
#[derive(Clone, Copy, Default)]
struct Extras<'a> {
    look_at_camera: bool,
    held: Option<&'a str>,
    worn: Option<&'a str>,
}

impl<'a> Extras<'a> {
    fn of(actor: &'a zapper_core::Actor) -> Self {
        Self { look_at_camera: actor.look_at_camera, held: actor.held.as_deref(), worn: actor.worn.as_deref() }
    }
}

/// The parts of a character in a scene. See [`StageRenderer::anatomy`].
#[derive(Clone, Debug, Default)]
pub struct Anatomy {
    /// Box of each part, back to front: left, top, right, bottom.
    pub parts: Vec<(String, [f32; 4])>,
    /// Where the head is attached, without its own move and size.
    pub neck: Mat,
    /// Parts drawn in one piece with the face, which cannot be moved.
    pub fixed: Vec<String>,
}

/// Where the camera puts each point of a scene, in stage units.
pub fn camera_matrix(project: &Project, camera: &zapper_core::Camera) -> Mat {
    let vw = project.width.max(1) as f32;
    let vh = project.height.max(1) as f32;
    translate(vw * 0.5 + camera.x, vh * 0.5 + camera.y)
        * rotate(camera.rotation)
        * scale(camera.zoom, camera.zoom)
        * translate(-vw * 0.5, -vh * 0.5)
}

fn transform_box(m: Mat, (x0, y0, x1, y1): (f32, f32, f32, f32)) -> [f32; 4] {
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| m.apply(x, y));
    let mut out = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for (x, y) in corners {
        out[0] = out[0].min(x);
        out[1] = out[1].min(y);
        out[2] = out[2].max(x);
        out[3] = out[3].max(y);
    }
    out
}

/// Bounds of a ready-made character, ignoring scraps its artist left far
/// outside the visible stage.
fn art_bounds(clip: &Clip) -> Option<(f32, f32, f32, f32)> {
    const FAR: f32 = 600.0;
    visible_ops(&clip.frames.first()?.ops)
        .into_iter()
        .filter_map(|op| ops_bounds(std::slice::from_ref(op), Mat::IDENTITY))
        .filter(|b| b.0 < FAR && b.1 < FAR && b.2 > -FAR && b.3 > -FAR)
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}

/// Y of a ready-made character's feet.
fn prebuilt_ground(clip: &Clip) -> f32 {
    art_bounds(clip)
        .map(|b| b.3)
        .unwrap_or(crate::character::DEFAULT_GROUND)
}

/// Mouth movement for a voice that has not been made yet: syllables with short
/// breaks, the same every time.
fn babble(age: f32, duration: f32) -> f32 {
    if age > duration {
        return 0.0;
    }
    let syllable = (age * 14.0).sin().abs();
    let phrase = 0.55 + 0.45 * (age * 2.3 + 1.0).sin();
    syllable * phrase * 80.0
}

/// Frame of a prop or effect `age` seconds after it appeared. Clips that stop
/// themselves, such as fades and closing doors, play once and hold.
fn object_frame(clip: &Clip, age: f32) -> usize {
    // Tolerate rounding: times are multiples of 1/24 s.
    let running = age * 24.0 + 0.001;
    match clip.stop_frame {
        Some(stop) => (running.max(0.0) as usize)
            .min(stop as usize)
            .min(clip.frames.len().saturating_sub(1)),
        None => looped_frame(clip, running),
    }
}

fn looped_frame(clip: &Clip, t_frames: f32) -> usize {
    if clip.frames.is_empty() {
        return 0;
    }
    let f = t_frames.max(0.0) as usize;
    if f >= clip.frames.len() {
        f % clip.frames.len()
    } else {
        f
    }
}

fn prebuilt_action_file(
    catalog: &ThemeCatalog,
    char_id: &str,
    action: &str,
) -> Option<String> {
    let pb = catalog.prebuilt(char_id)?;
    if let Some(a) = pb
        .actions
        .iter()
        .find(|a| a.id == action || a.file == action || a.file == format!("{action}.swf"))
    {
        return Some(a.file.clone());
    }
    if action == "stand" || action == "idle" || action.is_empty() {
        return Some(pb.default_action.clone());
    }
    if action == "walk" || action == "run" {
        return Some(pb.motion.clone());
    }
    Some(pb.default_action.clone())
}

fn rounded_rect(builder: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    builder.move_to(x + r, y);
    builder.line_to(x + w - r, y);
    builder.quad_to(x + w, y, x + w, y + r);
    builder.line_to(x + w, y + h - r);
    builder.quad_to(x + w, y + h, x + w - r, y + h);
    builder.line_to(x + r, y + h);
    builder.quad_to(x, y + h, x, y + h - r);
    builder.line_to(x, y + r);
    builder.quad_to(x, y, x + r, y);
    builder.close();
}

fn starburst(builder: &mut PathBuilder, w: f32, h: f32, points: usize, inner: f32) {
    let cx = w * 0.5;
    let cy = h * 0.5;
    let rx = w * 0.5 - 2.0;
    let ry = h * 0.5 - 2.0;
    let n = points.max(6);
    for i in 0..n * 2 {
        let angle = std::f32::consts::PI * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
        let k = if i % 2 == 0 { 1.0 } else { inner };
        let x = cx + rx * k * angle.cos();
        let y = cy + ry * k * angle.sin();
        if i == 0 {
            builder.move_to(x, y);
        } else {
            builder.line_to(x, y);
        }
    }
    builder.close();
}

fn cover_pixmap(img: &Pixmap, w: u32, h: u32) -> Pixmap {
    let mut out = Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
    out.fill(SkColor::TRANSPARENT);
    if img.width() == 0 || img.height() == 0 {
        return out;
    }
    let s = (w as f32 / img.width() as f32).max(h as f32 / img.height() as f32);
    let dw = img.width() as f32 * s;
    let dh = img.height() as f32 * s;
    let tx = (w as f32 - dw) * 0.5;
    let ty = (h as f32 - dh) * 0.5;
    let t = Transform::from_row(s, 0.0, 0.0, s, tx, ty);
    out.draw_pixmap(
        0,
        0,
        img.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        },
        t,
        None,
    );
    out
}

// -- Text -----------------------------------------------------------------

fn wrap_text(font: &FontArc, text: &str, size: f32, max_width: f32) -> Vec<String> {
    let scaled = font.as_scaled(PxScale::from(size));
    let space = scaled.h_advance(font.glyph_id(' ')).max(1.0);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut line_w = 0.0f32;
        for word in paragraph.split_whitespace() {
            let word_w = measure_scaled(&scaled, font, word);
            if !line.is_empty() && line_w + space + word_w > max_width {
                lines.push(std::mem::take(&mut line));
                line_w = 0.0;
            }
            if !line.is_empty() {
                line.push(' ');
                line_w += space;
            }
            if word_w > max_width && line.is_empty() {
                // Long unbroken word: split into characters.
                for ch in word.chars() {
                    let cw = scaled.h_advance(font.glyph_id(ch));
                    if line_w + cw > max_width && !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                        line_w = 0.0;
                    }
                    line.push(ch);
                    line_w += cw;
                }
            } else {
                line.push_str(word);
                line_w += word_w;
            }
        }
        if !line.is_empty() || paragraph.is_empty() {
            lines.push(line);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn measure_scaled(scaled: &ab_glyph::PxScaleFont<&FontArc>, font: &FontArc, text: &str) -> f32 {
    let mut w = 0.0;
    let mut prev = None;
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        if let Some(p) = prev {
            w += scaled.kern(p, id);
        }
        w += scaled.h_advance(id);
        prev = Some(id);
    }
    w
}

fn measure_text(font: &FontArc, text: &str, size: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(size));
    measure_scaled(&scaled, font, text)
}

/// Draw text with its top-left at bubble-local `(lx, ly)` transformed by `m`.
fn draw_text_at(
    canvas: &mut Pixmap,
    font: &FontArc,
    text: &str,
    size: f32,
    color: [u8; 4],
    m: Mat,
    lx: f32,
    ly: f32,
) {
    let scale = m.scale_factor();
    if scale <= 0.001 || size <= 0.1 {
        return;
    }
    let px_size = size * scale;
    // Layout advances stay in bubble-local units; only the glyph raster size
    // is scaled to canvas pixels. Scaling the pen advances as well would
    // double-apply the stage transform.
    let layout = font.as_scaled(PxScale::from(size));
    let ascent = layout.ascent() * scale;
    let mut pen = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        if let Some(p) = prev {
            pen += layout.kern(p, id);
        }
        let advance = layout.h_advance(id);
        let (px, py) = m.apply(lx + pen, ly);
        let glyph = id.with_scale_and_position(
            PxScale::from(px_size),
            ab_glyph::point(px, py + ascent),
        );
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, coverage| {
                let x = bounds.min.x as i32 + gx as i32;
                let y = bounds.min.y as i32 + gy as i32;
                blend_pixel(canvas, x, y, color, coverage);
            });
        }
        pen += advance;
        prev = Some(id);
    }
}

fn blend_pixel(canvas: &mut Pixmap, x: i32, y: i32, color: [u8; 4], coverage: f32) {
    let (w, h) = (canvas.width() as i32, canvas.height() as i32);
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    let a = (coverage.clamp(0.0, 1.0) * color[3] as f32 / 255.0).clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let idx = ((y as usize) * w as usize + x as usize) * 4;
    let data = canvas.data_mut();
    let inv = 1.0 - a;
    for c in 0..3 {
        data[idx + c] = (data[idx + c] as f32 * inv + color[c] as f32 * a) as u8;
    }
    data[idx + 3] = (data[idx + 3] as f32 * inv + 255.0 * a) as u8;
}

/// Old helper kept for API compatibility: draw a pre-decoded background.
pub fn draw_background(canvas: &mut Pixmap, background: &Pixmap) -> bool {
    canvas.draw_pixmap(
        0,
        0,
        background.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    true
}
