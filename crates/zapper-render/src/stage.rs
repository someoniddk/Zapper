//! Stage composition: background, props, actors, effects and bubbles.
//!
//! The editor and exporter share this renderer so what you see is what gets
//! encoded. Every layer is resolved from the classic asset store, converted to
//! Zapper display lists by the importer, and rasterised with tiny-skia. No
//! Flash runtime is involved.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use tiny_skia::{
    Color as SkColor, FillRule, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke,
    Transform,
};
use zapper_assets::store::AssetStore;
use zapper_assets::swf_import::{Clip, ClipCache, Mat};
use zapper_core::{
    parse_hex, AssetKind, Bubble, BubbleKind, Character, CharacterKind, EffectObject,
    Project, PropObject, Scene, SceneBackground, SpeechCue, ThemeCatalog,
};

use crate::character::{character_ground, render_character, CharacterAssets};
use crate::draw::{draw_clip, to_transform, Palette};
use crate::library::{load_character_assets, resolve_face_states};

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

fn mat_from_transform(t: Transform) -> Mat {
    Mat {
        a: t.sx,
        b: t.ky,
        c: t.kx,
        d: t.sy,
        tx: t.tx,
        ty: t.ty,
    }
}

fn stage_fit(vw: f32, vh: f32, out_w: u32, out_h: u32) -> (f32, u32, u32) {
    let sw = out_w.max(1) as f32;
    let sh = out_h.max(1) as f32;
    let s = (sw / vw).min(sh / vh);
    let w = (vw * s).round().max(1.0) as u32;
    let h = (vh * s).round().max(1.0) as u32;
    (s, w, h)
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

/// Stage compositor with caches for clips, decoded backgrounds and characters.
pub struct StageRenderer {
    store: AssetStore,
    catalog: Arc<ThemeCatalog>,
    clips: ClipCache,
    images: HashMap<PathBuf, Arc<Pixmap>>,
    backgrounds: HashMap<String, Arc<Pixmap>>,
    characters: HashMap<String, CachedCharacter>,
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
            clips: ClipCache::new(512),
            images: HashMap::new(),
            backgrounds: HashMap::new(),
            characters: HashMap::new(),
            prebuilt: HashMap::new(),
            prop_centers: HashMap::new(),
            font: load_bubble_font(),
        }
    }

    pub fn store(&self) -> &AssetStore {
        &self.store
    }

    pub fn catalog(&self) -> &ThemeCatalog {
        &self.catalog
    }

    pub fn set_catalog(&mut self, catalog: Arc<ThemeCatalog>) {
        self.catalog = catalog;
        self.images.clear();
        self.backgrounds.clear();
        self.characters.clear();
        self.prebuilt.clear();
    }

    /// Drop cached raster data (used while scrubbing after asset edits).
    pub fn clear_caches(&mut self) {
        self.images.clear();
        self.backgrounds.clear();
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
        let mut canvas = Pixmap::new(stage_w.max(1), stage_h.max(1)).expect("pixmap");
        canvas.fill(SkColor::WHITE);
        let vw = project.width.max(1) as f32;
        let vh = project.height.max(1) as f32;
        let sx = stage_w as f32 / vw;
        let sy = stage_h as f32 / vh;
        let base = Mat {
            a: sx,
            d: sy,
            ..Mat::IDENTITY
        };

        // Background is composed at stage resolution and cached by asset id.
        let camera = scene.camera.sampled(local_t);
        let cam = translate(vw * 0.5 + camera.x, vh * 0.5 + camera.y)
            * rotate(camera.rotation)
            * scale(camera.zoom, camera.zoom)
            * translate(-vw * 0.5, -vh * 0.5);
        let world = base * cam;

        if let Some(bg) = &scene.background {
            if let Some(color) = bg.color.as_deref().and_then(parse_hex) {
                canvas.fill(SkColor::from_rgba8(color[0], color[1], color[2], 255));
            }
            if let Some(pixmap) = self.background_for(bg, stage_w, stage_h, vw, vh) {
                let bg_xform = if (camera.zoom - 1.0).abs() < 0.0001
                    && camera.x.abs() < 0.0001
                    && camera.y.abs() < 0.0001
                    && camera.rotation.abs() < 0.0001
                {
                    Transform::identity()
                } else {
                    to_transform(base * cam * scale(1.0 / sx.max(0.0001), 1.0 / sy.max(0.0001)))
                };
                canvas.draw_pixmap(
                    0,
                    0,
                    pixmap.as_ref().as_ref(),
                    &PixmapPaint::default(),
                    bg_xform,
                    None,
                );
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
            if effect.visible_at(local_t) {
                items.push((effect.layer, items.len(), Item::Effect(effect)));
            }
        }
        items.sort_by_key(|(layer, order, _)| (*layer, *order));

        for (_, _, item) in items {
            match item {
                Item::Prop(prop) => {
                    if let Some(clip) = self.prop_clip(&prop.asset_id) {
                        let f = looped_frame(&clip, local_t * 24.0);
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
                        draw_clip(
                            &mut canvas,
                            &clip,
                            f,
                            world * m,
                            prop.opacity,
                            &palette,
                        );
                    }
                }
                Item::Actor(actor) => {
                    self.draw_actor(
                        &mut canvas,
                        project,
                        actor,
                        local_t,
                        scene.duration,
                        world,
                        base * translate(camera.x, camera.y) * scale(camera.zoom, camera.zoom),
                    );
                }
                Item::Effect(effect) => {
                    if let Some(clip) = self.effect_clip(&effect.asset_id) {
                        let f = looped_frame(&clip, local_t * 24.0);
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
                    self.draw_bubble(&mut canvas, bubble, world);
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
                let bubble = auto_bubble(actor, speech);
                self.draw_bubble(&mut canvas, &bubble, world);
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
        _bubble_world: Mat,
    ) {
        let Some(character) = project.character(&actor.character_id) else {
            return;
        };
        let local_t = (scene_t - actor.start).max(0.0);
        let pose = zapper_core::evaluate_actor(actor, &self.catalog, character, local_t);

        if character.kind == CharacterKind::Prebuilt {
            self.draw_prebuilt_actor(canvas, actor, character, local_t, scene_duration, &pose, world);
            return;
        }

        let faces = resolve_face_states(
            &self.catalog,
            Some(character.bodyshape.as_str()),
            &pose.action_id,
            pose.facial_id.as_deref(),
        );
        let cached = self.character_assets(character, &pose.action_id, &faces);
        let palette = Palette::for_character(&self.catalog, character);
        let (ax, ay, ascale, arot, aflip) = actor.transform_at(local_t, scene_duration);
        let ground = match actor.anchor {
            zapper_core::ActorAnchor::Feet => cached.ground,
            zapper_core::ActorAnchor::Origin => 0.0,
        };
        let mut m = translate(ax, ay)
            * rotate(arot)
            * scale(ascale.max(0.01), ascale.max(0.01))
            * translate(0.0, -ground);
        if aflip {
            m = m * scale(-1.0, 1.0);
        }
        // Action clips with a `stop()` frame script hold their final pose
        // instead of looping (sad/cry/taunt hold; walk/excited loop).
        let frame = match cached.assets.action_stop {
            Some(stop) => ((pose.action_time * 24.0).floor() as usize).min(stop as usize),
            None => pose.action_frame as usize,
        };
        // Head part clips keep their own looping timelines after the body
        // action holds on its `stop()` frame (the cry mouth keeps sobbing).
        let head_frame = (pose.action_time * 24.0).floor().max(0.0) as usize;
        render_character(
            canvas,
            &cached.assets,
            &palette,
            world * m,
            frame,
            head_frame,
            actor.opacity,
        );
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
        let catalog = self.catalog.clone();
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
        let f = if clip.frame_rate > 0.0 {
            (pose.action_time * clip.frame_rate) as usize
        } else {
            pose.action_frame as usize
        };
        let f = if f >= clip.frames.len() {
            if clip.frames.is_empty() {
                0
            } else {
                f % clip.frames.len()
            }
        } else {
            f
        };
        let ground = crate::character::clip_bounds(&clip, Mat::IDENTITY)
            .map(|b| b.3)
            .unwrap_or(crate::character::DEFAULT_GROUND);
        let ground = match actor.anchor {
            zapper_core::ActorAnchor::Feet => ground,
            zapper_core::ActorAnchor::Origin => 0.0,
        };
        let (ax, ay, ascale, arot, aflip) = actor.transform_at(local_t, scene_duration);
        let mut m = translate(ax, ay)
            * rotate(arot)
            * scale(ascale.max(0.01), ascale.max(0.01))
            * translate(0.0, -ground);
        if aflip {
            m = m * scale(-1.0, 1.0);
        }
        let xform = world * m;
        let palette = Palette::for_character(&catalog, character);
        draw_clip(canvas, &clip, f, xform, actor.opacity, &palette);

        // Facial clips replace the head and are authored in head-local space.
        if let Some(facial) = self.prebuilt_facial(&catalog, &pb.id, pose.facial_id.as_deref()) {
            let head = clip
                .nodes
                .get(f)
                .or_else(|| clip.nodes.first())
                .and_then(|n| n.get("theHead"))
                .map(|n| n.matrix)
                .unwrap_or(Mat::IDENTITY);
            let ff = if facial.frame_rate > 0.0 {
                (pose.action_time * facial.frame_rate) as usize
            } else {
                0
            };
            draw_clip(
                canvas,
                &facial,
                looped_frame(&facial, ff as f32),
                xform * head,
                actor.opacity,
                &palette,
            );
        }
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
        action: &str,
        faces: &BTreeMap<String, String>,
    ) -> CachedCharacter {
        let mut key = format!(
            "{}|{}|{}",
            character.id, character.bodyshape, action
        );
        for (cat, part) in &character.parts {
            key.push('|');
            key.push_str(cat);
            key.push('=');
            key.push_str(&part.id);
            key.push('#');
            key.push_str(&part.state);
        }
        for (cat, state) in faces {
            key.push('|');
            key.push_str(cat);
            key.push('=');
            key.push_str(state);
        }
        if let Some(c) = self.characters.get(&key) {
            return c.clone();
        }
        let assets = load_character_assets(
            &self.store,
            &self.catalog,
            &self.clips,
            character,
            action,
            faces,
        );
        let ground = character_ground(&assets);
        let entry = CachedCharacter {
            assets: Arc::new(assets),
            ground,
        };
        if self.characters.len() > 256 {
            self.characters.clear();
        }
        self.characters.insert(key, entry.clone());
        entry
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
        let entry = self
            .catalog
            .props
            .iter()
            .find(|e| e.id == asset_id || e.file == asset_id);
        let file = entry.map(|e| e.file.as_str()).unwrap_or(asset_id);
        let path = self
            .store
            .resolve_theme_asset(&self.catalog.id, AssetKind::Prop, file)?;
        self.load_clip(&path)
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
        let clip = self.clips.load(path).ok()?;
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

    fn background_for(
        &mut self,
        bg: &SceneBackground,
        stage_w: u32,
        stage_h: u32,
        vw: f32,
        vh: f32,
    ) -> Option<Arc<Pixmap>> {
        let colors_key = bg
            .colors
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(",");
        let cache_key = format!("{}|{}:{}x{}", bg.asset_id, colors_key, stage_w, stage_h);
        if let Some(p) = self.backgrounds.get(&cache_key) {
            return Some(p.clone());
        }
        let mut palette = Palette::default();
        for (role, hex) in &bg.colors {
            if let Some(c) = parse_hex(hex) {
                palette.set_role(role.clone(), c);
            }
        }
        let entry_file = self
            .catalog
            .composites
            .iter()
            .find(|e| e.id == bg.asset_id)
            .or_else(|| self.catalog.backgrounds.iter().find(|e| e.id == bg.asset_id))
            .map(|e| e.file.clone());
        let entry_thumb = self
            .catalog
            .composites
            .iter()
            .find(|e| e.id == bg.asset_id)
            .or_else(|| self.catalog.backgrounds.iter().find(|e| e.id == bg.asset_id))
            .and_then(|e| e.thumb.clone());
        let composite = bg
            .composite
            .clone()
            .filter(|c| !c.background.is_empty() || !c.layers.is_empty())
            .or_else(|| {
                self.catalog
                    .composites
                    .iter()
                    .find(|e| e.id == bg.asset_id)
                    .and_then(|e| e.composite.clone())
            });

        let mut pixmap = Pixmap::new(stage_w.max(1), stage_h.max(1)).expect("pixmap");
        pixmap.fill(SkColor::TRANSPARENT);
        let sx = stage_w as f32 / vw;
        let sy = stage_h as f32 / vh;

        let mut drew = false;
        if let Some(composite) = composite {
            let bg_file = composite.background.clone();
            if !bg_file.is_empty() {
                if let Some(path) = self
                    .store
                    .resolve_theme_asset(&self.catalog.id, AssetKind::Background, &bg_file)
                {
                    if let Some(p) = self.render_background_file(&path, stage_w, stage_h, vh, &palette) {
                        pixmap.draw_pixmap(
                            0,
                            0,
                            p.as_ref().as_ref(),
                            &PixmapPaint::default(),
                            Transform::identity(),
                            None,
                        );
                        drew = true;
                    }
                }
            }
            for layer in &composite.layers {
                let Some(path) = self
                    .store
                    .resolve_theme_asset(&self.catalog.id, AssetKind::Prop, &layer.file)
                else {
                    continue;
                };
                let Some(clip) = self.load_clip(&path) else {
                    continue;
                };
                let mut m = translate(layer.x, layer.y)
                    * rotate(layer.rotation)
                    * scale(
                        layer.scale_x * if layer.face < 0 { -1.0 } else { 1.0 },
                        layer.scale_y,
                    );
                if layer.face == 0 {
                    m = Mat::IDENTITY;
                }
                draw_clip(
                    &mut pixmap,
                    &clip,
                    0,
                    scale(sx, sy) * m,
                    1.0,
                    &palette,
                );
                drew = true;
            }
        }

        if !drew {
            if let Some(file) = bg.file.as_deref() {
                if let Some(path) = self.resolve_background_path(file, bg.asset_id.as_str()) {
                    if let Some(p) = self.render_background_file(&path, stage_w, stage_h, vh, &palette) {
                        pixmap = (*p).clone();
                        drew = true;
                    }
                }
            }
        }
        if !drew {
            if let Some(file) = entry_file {
                if let Some(path) = self
                    .store
                    .resolve_theme_asset(&self.catalog.id, AssetKind::Background, &file)
                {
                    if let Some(p) = self.render_background_file(&path, stage_w, stage_h, vh, &palette) {
                        pixmap = (*p).clone();
                        drew = true;
                    }
                }
            }
        }
        if !drew {
            if let Some(thumb) = entry_thumb {
                if let Some(img) = self.load_image(&PathBuf::from(thumb)) {
                    pixmap = cover_pixmap(&img, stage_w, stage_h);
                    drew = true;
                }
            }
        }

        if !drew {
            if bg.asset_id.is_empty() && bg.file.is_none() {
                return None;
            }
            pixmap.fill(SkColor::from_rgba8(214, 224, 235, 255));
        }

        let pixmap = Arc::new(pixmap);
        if self.backgrounds.len() > 64 {
            self.backgrounds.clear();
        }
        self.backgrounds.insert(cache_key, pixmap.clone());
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

    fn render_background_file(
        &mut self,
        path: &Path,
        stage_w: u32,
        stage_h: u32,
        vh: f32,
        palette: &Palette,
    ) -> Option<Arc<Pixmap>> {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "swf" {
            let clip = self.load_clip(path)?;
            let mut pm = Pixmap::new(stage_w.max(1), stage_h.max(1)).expect("pixmap");
            // Background SWFs are authored at 550x360. The native Zapper stage
            // shows them 1:1; GoAnimate screens crop instead of stretching:
            // 354-high screens show the top, wide 310-high screens show the
            // centered band (22px down).
            let s = stage_w as f32 / 550.0;
            let offset = if vh >= 359.5 { 0.0 } else { (354.0 - vh) * 0.5 };
            let m = Mat {
                a: s,
                d: s,
                ty: -offset * s,
                ..Mat::IDENTITY
            };
            draw_clip(&mut pm, &clip, 0, m, 1.0, palette);
            Some(Arc::new(pm))
        } else {
            let img = self.load_image(path)?;
            Some(Arc::new(cover_pixmap(&img, stage_w, stage_h)))
        }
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
        let s = m.scale_factor();

        let mut builder = PathBuilder::new();
        let mut extra: Vec<tiny_skia::Path> = Vec::new();
        match bubble.kind {
            BubbleKind::Speech => {
                rounded_rect(&mut builder, 1.5, 1.5, w - 3.0, h - 3.0, (h * 0.24).min(24.0));
                let tail_y = bubble.tail_y.max(10.0);
                let tx = w * 0.5 + bubble.tail_x;
                builder.move_to(w * 0.5 - 15.0, h - 4.0);
                builder.line_to(tx, h + tail_y);
                builder.line_to(w * 0.5 + 13.0, h - 4.0);
                builder.close();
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
                builder.move_to(w * 0.5 - 12.0, h - 4.0);
                builder.line_to(tx, h + tail_y);
                builder.line_to(w * 0.5 + 12.0, h - 4.0);
                builder.close();
            }
            BubbleKind::Caption => {
                builder.push_rect(tiny_skia::Rect::from_ltrb(1.0, 1.0, w - 1.0, h - 1.0).unwrap());
            }
            BubbleKind::Sign => {
                let board_h = (h - 12.0).max(20.0);
                rounded_rect(&mut builder, 2.0, 2.0, w - 4.0, board_h, 6.0);
                let post_w = (w * 0.045).max(5.0);
                builder.push_rect(
                    tiny_skia::Rect::from_ltrb(
                        w * 0.5 - post_w * 0.5,
                        board_h,
                        w * 0.5 + post_w * 0.5,
                        h,
                    )
                    .unwrap(),
                );
            }
            BubbleKind::Blank => {}
        }

        if bubble.kind != BubbleKind::Blank {
            if let Some(path) = builder.finish() {
                let mut paint = Paint::default();
                paint.set_color(SkColor::from_rgba8(fill[0], fill[1], fill[2], fill[3]));
                paint.anti_alias = true;
                canvas.fill_path(&path, &paint, FillRule::Winding, matrix, None);
                let mut stroke = Stroke::default();
                stroke.width = (2.0 * s).max(1.0);
                stroke.line_join = LineJoin::Round;
                let mut sp = Paint::default();
                sp.set_color(SkColor::from_rgba8(
                    outline[0],
                    outline[1],
                    outline[2],
                    outline[3],
                ));
                sp.anti_alias = true;
                canvas.stroke_path(&path, &sp, &stroke, matrix, None);
                for p in &extra {
                    canvas.fill_path(p, &paint, FillRule::Winding, matrix, None);
                    canvas.stroke_path(p, &sp, &stroke, matrix, None);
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

fn auto_bubble(actor: &zapper_core::Actor, speech: &SpeechCue) -> Bubble {
    let scale = actor.scale.max(0.2);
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
        x: actor.x - w * 0.5,
        y: actor.y - 148.0 * scale - h,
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
        &PixmapPaint::default(),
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

#[allow(dead_code)]
fn _mat_from_transform(t: Transform) -> Mat {
    mat_from_transform(t)
}
