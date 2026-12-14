//! Changes to scenes and the objects in them, without any drawing.

use zapper_core::{
    new_id, ActionCue, Actor, Bubble, BubbleKind, Camera, CameraKey, EffectObject, MotionPath,
    MotionPoint, Project, PropObject, Scene, SoundClip, ThemeCatalog,
};

use crate::app::Selection;

/// The classic editor's frame length; scene lengths move in steps of three.
pub const FRAME: f32 = 1.0 / 24.0;
pub const SNAP: f32 = 3.0 * FRAME;
pub const SHORTEST_SCENE: f32 = 6.0 * FRAME;
/// Length of a new scene: 60 frames.
pub const NEW_SCENE: f32 = 60.0 * FRAME;

pub fn snapped(t: f32) -> f32 {
    (t / SNAP).round() * SNAP
}

/// Which end of a moving object an edit is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Start,
    Finish,
    /// The whole path at once.
    Both,
}

/// Where an object is and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
    pub flip: bool,
}

impl Placement {
    fn of_actor(a: &Actor) -> Self {
        Self {
            x: a.x,
            y: a.y,
            scale_x: a.scale,
            scale_y: a.scale * a.stretch,
            rotation: a.rotation,
            flip: a.flip,
        }
    }

    fn of_prop(p: &PropObject) -> Self {
        Self {
            x: p.x,
            y: p.y,
            scale_x: p.scale_x,
            scale_y: p.scale_y,
            rotation: p.rotation,
            flip: p.flip,
        }
    }

    fn upright(x: f32, y: f32, size: f32, flip: bool) -> Self {
        Self { x, y, scale_x: size, scale_y: size, rotation: 0.0, flip }
    }

    fn of_key(k: &MotionPoint) -> Self {
        Self {
            x: k.x,
            y: k.y,
            scale_x: k.scale_x,
            scale_y: k.scale_y,
            rotation: k.rotation,
            flip: k.flip,
        }
    }

    fn key(self, t: f32) -> MotionPoint {
        MotionPoint {
            t,
            x: self.x,
            y: self.y,
            scale_x: self.scale_x,
            scale_y: self.scale_y,
            rotation: self.rotation,
            flip: self.flip,
        }
    }

    fn write_actor(self, a: &mut Actor) {
        (a.x, a.y, a.rotation, a.flip) = (self.x, self.y, self.rotation, self.flip);
        a.scale = self.scale_x;
        a.stretch = self.scale_y / self.scale_x.max(0.001);
    }

    fn write_prop(self, p: &mut PropObject) {
        (p.x, p.y, p.rotation, p.flip) = (self.x, self.y, self.rotation, self.flip);
        (p.scale_x, p.scale_y) = (self.scale_x, self.scale_y);
    }
}

/// Change one end of a movement. Everything between bends along, so a curved
/// path keeps its shape. Returns where the object now starts.
fn edit_path(
    base: Placement,
    motion: &mut Option<MotionPath>,
    end: End,
    change: impl FnOnce(&mut Placement),
) -> Placement {
    let Some(path) = motion.as_mut().filter(|m| m.keys.len() >= 2) else {
        let mut after = base;
        change(&mut after);
        return after;
    };
    let (first, last) = (path.keys[0], path.keys[path.keys.len() - 1]);
    let before = Placement::of_key(if end == End::Finish { &last } else { &first });
    let mut after = before;
    change(&mut after);
    let ratio = |a: f32, b: f32| if b.abs() > 0.001 { a / b } else { 1.0 };
    let (grow_x, grow_y) = (
        ratio(after.scale_x, before.scale_x),
        ratio(after.scale_y, before.scale_y),
    );
    let span = (last.t - first.t).max(0.0001);
    for key in &mut path.keys {
        let along = ((key.t - first.t) / span).clamp(0.0, 1.0);
        let weight = match end {
            End::Start => 1.0 - along,
            End::Finish => along,
            End::Both => 1.0,
        };
        key.x += (after.x - before.x) * weight;
        key.y += (after.y - before.y) * weight;
        key.scale_x *= 1.0 + (grow_x - 1.0) * weight;
        key.scale_y *= 1.0 + (grow_y - 1.0) * weight;
        key.rotation += (after.rotation - before.rotation) * weight;
        key.flip ^= after.flip != before.flip;
    }
    Placement::of_key(&path.keys[0])
}

/// Change the position, size, angle or direction of the selected object.
pub fn place(scene: &mut Scene, what: &Selection, end: End, change: impl FnOnce(&mut Placement)) {
    match what {
        Selection::Actor(id) => {
            if let Some(a) = scene.actor_mut(id) {
                let base = Placement::of_actor(a);
                edit_path(base, &mut a.motion, end, change).write_actor(a);
            }
        }
        Selection::Prop(id) => {
            if let Some(p) = scene.props.iter_mut().find(|p| p.id == *id) {
                let base = Placement::of_prop(p);
                edit_path(base, &mut p.motion, end, change).write_prop(p);
            }
        }
        Selection::Bubble(id) => {
            if let Some(b) = scene.bubbles.iter_mut().find(|b| b.id == *id) {
                let mut at = Placement {
                    x: b.x,
                    y: b.y,
                    scale_x: 1.0,
                    scale_y: 1.0,
                    rotation: 0.0,
                    flip: false,
                };
                change(&mut at);
                (b.x, b.y) = (at.x, at.y);
                b.w = (b.w * at.scale_x).max(40.0);
                b.h = (b.h * at.scale_y).max(32.0);
            }
        }
        Selection::Effect(id) => {
            if let Some(e) = scene.effects.iter_mut().find(|e| e.id == *id) {
                let mut at = Placement {
                    x: e.x,
                    y: e.y,
                    scale_x: e.scale,
                    scale_y: e.scale,
                    rotation: e.rotation,
                    flip: false,
                };
                change(&mut at);
                (e.x, e.y, e.rotation, e.scale) = (at.x, at.y, at.rotation, at.scale_x);
            }
        }
        Selection::Backdrop => {
            if let Some(bg) = &mut scene.background {
                let mut at = Placement::upright(bg.x, bg.y, bg.scale, bg.flip);
                change(&mut at);
                (bg.x, bg.y, bg.flip) = (at.x, at.y, at.flip);
                bg.scale = sized(bg.scale, &at).clamp(0.1, 10.0);
            }
        }
        Selection::BackdropPart(depth) => {
            if let Some(bg) = &mut scene.background {
                let (size, mirror) = (bg.scale.max(0.01), if bg.flip { -1.0 } else { 1.0 });
                let part = bg.parts.entry(*depth).or_default();
                let mut at = Placement::upright(part.x, part.y, part.scale, part.flip);
                at.rotation = part.rotation;
                let before = at;
                change(&mut at);
                // The pointer moves in the scene, the drawing in its backdrop.
                part.x += (at.x - before.x) * mirror / size;
                part.y += (at.y - before.y) / size;
                part.rotation += (at.rotation - before.rotation) * mirror;
                part.flip = at.flip;
                part.scale = sized(part.scale, &at).clamp(0.05, 20.0);
            }
        }
        _ => {}
    }
}

/// Undo every change to the backdrop, or to one drawing in it.
pub fn put_back(scene: &mut Scene, what: &Selection) {
    let Some(bg) = &mut scene.background else { return };
    match what {
        Selection::BackdropPart(depth) => {
            bg.parts.remove(depth);
        }
        _ => {
            (bg.x, bg.y, bg.scale, bg.flip) = (0.0, 0.0, 1.0, false);
            bg.parts.clear();
        }
    }
}

/// The new size of something that keeps its proportions, from whichever side
/// was pulled.
fn sized(before: f32, at: &Placement) -> f32 {
    let (w, h) = (at.scale_x - before, at.scale_y - before);
    before + if w.abs() > h.abs() { w } else { h }
}

/// The movement of the selected object, with its length of time on screen.
pub fn motion_mut<'a>(scene: &'a mut Scene, what: &Selection) -> Option<&'a mut Option<MotionPath>> {
    match what {
        Selection::Actor(id) => scene.actor_mut(id).map(|a| &mut a.motion),
        Selection::Prop(id) => scene
            .props
            .iter_mut()
            .find(|p| p.id == *id)
            .map(|p| &mut p.motion),
        _ => None,
    }
}

pub fn motion<'a>(scene: &'a Scene, what: &Selection) -> Option<&'a MotionPath> {
    match what {
        Selection::Actor(id) => scene.actor(id)?.motion.as_ref(),
        Selection::Prop(id) => scene.props.iter().find(|p| p.id == *id)?.motion.as_ref(),
        _ => None,
    }
}

/// Give the object a one-second slide towards the roomier side of the stage.
pub fn add_movement(scene: &mut Scene, what: &Selection, stage_width: f32) {
    let length = scene.duration;
    let base = match what {
        Selection::Actor(id) => scene.actor(id).map(Placement::of_actor),
        Selection::Prop(id) => scene.props.iter().find(|p| p.id == *id).map(Placement::of_prop),
        _ => None,
    };
    let (Some(base), Some(motion)) = (base, motion_mut(scene, what)) else {
        return;
    };
    let mut to = base.key(length.min(1.0).max(FRAME));
    to.x += if base.x > stage_width * 0.5 { -130.0 } else { 130.0 };
    *motion = Some(MotionPath::new(vec![base.key(0.0), to]));
}

/// Where an object comes from or leaves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Top",
            Self::Bottom => "Bottom",
        }
    }

    /// The same key moved just outside the stage.
    fn outside(self, key: MotionPoint, stage: (f32, f32)) -> MotionPoint {
        let (mut x, mut y) = (key.x, key.y);
        match self {
            Self::Left => x = -120.0 * key.scale_x.max(1.0),
            Self::Right => x = stage.0 + 120.0 * key.scale_x.max(1.0),
            Self::Top => y = -60.0,
            Self::Bottom => y = stage.1 + 280.0 * key.scale_y.max(1.0),
        }
        MotionPoint { x, y, ..key }
    }
}

const SLIDE: f32 = 0.5;

/// The keys of an object's movement, or a single one where it stands.
fn keys_of(scene: &Scene, what: &Selection) -> Option<Vec<MotionPoint>> {
    if let Some(path) = motion(scene, what).filter(|m| !m.keys.is_empty()) {
        return Some(path.keys.clone());
    }
    let base = match what {
        Selection::Actor(id) => Placement::of_actor(scene.actor(id)?),
        Selection::Prop(id) => Placement::of_prop(scene.props.iter().find(|p| p.id == *id)?),
        _ => return None,
    };
    Some(vec![base.key(0.0)])
}

/// Slide the object in from outside the stage at the start of the scene.
pub fn slide_in(scene: &mut Scene, what: &Selection, from: Side, stage: (f32, f32)) {
    let Some(mut keys) = keys_of(scene, what) else { return };
    let late = (SLIDE - keys[0].t).max(0.0);
    keys.iter_mut().for_each(|k| k.t += late);
    let mut first = from.outside(keys[0], stage);
    first.t = keys[0].t - SLIDE;
    keys.insert(0, first);
    store_path(scene, what, keys);
}

/// Slide the object off the stage at the end of the scene.
pub fn slide_out(scene: &mut Scene, what: &Selection, to: Side, stage: (f32, f32)) {
    let end = scene.duration;
    let Some(mut keys) = keys_of(scene, what) else { return };
    let last = keys[keys.len() - 1];
    let leave = (end - SLIDE).max(last.t);
    if leave > last.t {
        keys.push(MotionPoint { t: leave, ..last });
    }
    let mut gone = to.outside(last, stage);
    gone.t = end.max(leave + FRAME);
    keys.push(gone);
    store_path(scene, what, keys);
}

fn store_path(scene: &mut Scene, what: &Selection, keys: Vec<MotionPoint>) {
    let start = Placement::of_key(&keys[0]);
    match what {
        Selection::Actor(id) => {
            if let Some(a) = scene.actor_mut(id) {
                a.motion = Some(MotionPath::new(keys));
                start.write_actor(a);
            }
        }
        Selection::Prop(id) => {
            if let Some(p) = scene.props.iter_mut().find(|p| p.id == *id) {
                p.motion = Some(MotionPath::new(keys));
                start.write_prop(p);
            }
        }
        _ => {}
    }
}

/// Stop moving. The object stays where it was on screen the longest: where it
/// slid in to, or where it set off from.
pub fn remove_movement(scene: &mut Scene, what: &Selection, stage: (f32, f32)) {
    let Some(keys) = keys_of(scene, what) else { return };
    let seen = |k: &&MotionPoint| k.x > -20.0 && k.x < stage.0 + 20.0 && k.y > 0.0 && k.y < stage.1 + 60.0;
    let rest = *keys.iter().find(seen).unwrap_or(&keys[0]);
    store_path(scene, what, vec![rest]);
    if let Some(motion) = motion_mut(scene, what) {
        *motion = None;
    }
}

/// Every object of a scene in drawing order, the front one last.
fn draw_order(scene: &Scene) -> Vec<(i32, Selection)> {
    let mut all: Vec<(i32, Selection)> = Vec::new();
    all.extend(scene.props.iter().map(|p| (p.layer, Selection::Prop(p.id.clone()))));
    all.extend(scene.actors.iter().map(|a| (a.layer, Selection::Actor(a.id.clone()))));
    all.extend(scene.bubbles.iter().map(|b| (b.layer, Selection::Bubble(b.id.clone()))));
    all.extend(scene.effects.iter().map(|e| (e.layer, Selection::Effect(e.id.clone()))));
    all.sort_by_key(|(layer, _)| *layer);
    all
}

/// Swap an object with the one just in front of or behind it.
pub fn change_layer(scene: &mut Scene, what: &Selection, forward: bool) -> bool {
    let mut order = draw_order(scene);
    let Some(i) = order.iter().position(|(_, s)| s == what) else {
        return false;
    };
    let j = if forward { i + 1 } else { i.wrapping_sub(1) };
    if j >= order.len() {
        return false;
    }
    order.swap(i, j);
    for (n, (_, s)) in order.iter().enumerate() {
        let layer = n as i32 + 1;
        match s {
            Selection::Prop(id) => scene.props.iter_mut().filter(|p| p.id == *id).for_each(|p| p.layer = layer),
            Selection::Actor(id) => scene.actors.iter_mut().filter(|a| a.id == *id).for_each(|a| a.layer = layer),
            Selection::Bubble(id) => scene.bubbles.iter_mut().filter(|b| b.id == *id).for_each(|b| b.layer = layer),
            Selection::Effect(id) => scene.effects.iter_mut().filter(|e| e.id == *id).for_each(|e| e.layer = layer),
            _ => {}
        }
    }
    true
}

/// Something the user copied.
#[derive(Clone)]
pub enum Copied {
    Actor(Box<Actor>),
    Prop(Box<PropObject>),
    Bubble(Box<Bubble>),
    Effect(Box<EffectObject>),
    Sound(Box<SoundClip>),
    Scene(Box<Scene>),
}

pub fn copy(project: &Project, scene: &Scene, what: &Selection) -> Option<Copied> {
    Some(match what {
        Selection::Actor(id) => Copied::Actor(Box::new(scene.actor(id)?.clone())),
        Selection::Prop(id) => {
            Copied::Prop(Box::new(scene.props.iter().find(|p| p.id == *id)?.clone()))
        }
        Selection::Bubble(id) => {
            Copied::Bubble(Box::new(scene.bubbles.iter().find(|b| b.id == *id)?.clone()))
        }
        Selection::Effect(id) => {
            Copied::Effect(Box::new(scene.effects.iter().find(|e| e.id == *id)?.clone()))
        }
        Selection::Sound(id) => {
            let (i, n) = find_sound(project, id)?;
            Copied::Sound(Box::new(project.scenes[i].sounds[n].clone()))
        }
        Selection::Backdrop | Selection::BackdropPart(_) => return None,
        Selection::None | Selection::Scene | Selection::Camera(_) => {
            Copied::Scene(Box::new(scene.clone()))
        }
    })
}

/// Put a copy into a scene, a little to the side, and say what to select.
/// Scenes are not handled here: they go into the project.
pub fn paste(scene: &mut Scene, copied: &Copied, at: f32) -> Option<Selection> {
    const ASIDE: f32 = 12.0;
    let aside = |p: &mut Placement| {
        p.x += ASIDE;
        p.y += ASIDE;
    };
    let layer = scene.next_layer();
    let selection = match copied {
        Copied::Actor(a) => {
            let mut a = (**a).clone();
            a.id = new_id("actor");
            a.layer = layer;
            let s = Selection::Actor(a.id.clone());
            scene.actors.push(a);
            s
        }
        Copied::Prop(p) => {
            let mut p = (**p).clone();
            p.id = new_id("prop");
            p.layer = layer;
            let s = Selection::Prop(p.id.clone());
            scene.props.push(p);
            s
        }
        Copied::Bubble(b) => {
            let mut b = (**b).clone();
            b.id = new_id("bubble");
            let s = Selection::Bubble(b.id.clone());
            scene.bubbles.push(b);
            s
        }
        Copied::Effect(e) => {
            let mut e = (**e).clone();
            e.id = new_id("effect");
            let s = Selection::Effect(e.id.clone());
            scene.effects.push(e);
            return Some(s);
        }
        Copied::Sound(sound) => {
            let mut sound = (**sound).clone();
            sound.id = new_id("sound");
            sound.start = at;
            let s = Selection::Sound(sound.id.clone());
            scene.sounds.push(sound);
            return Some(s);
        }
        Copied::Scene(_) => return None,
    };
    place(scene, &selection, End::Both, aside);
    Some(selection)
}

/// Scene and position of a sound, wherever it is in the movie.
pub fn find_sound(project: &Project, id: &str) -> Option<(usize, usize)> {
    project
        .scenes
        .iter()
        .enumerate()
        .find_map(|(i, s)| Some((i, s.sounds.iter().position(|c| c.id == id)?)))
}

/// Move a sound to a moment of the movie. It belongs to the scene it starts
/// in, so it moves along when that scene does.
pub fn move_sound(project: &mut Project, id: &str, movie_time: f32) {
    let Some((i, n)) = find_sound(project, id) else {
        return;
    };
    let time = movie_time.clamp(0.0, (project.duration() - FRAME).max(0.0));
    let Some((to, local)) = project.scene_at(time) else {
        return;
    };
    project.scenes[i].sounds[n].start = local;
    if to != i {
        let sound = project.scenes[i].sounds.remove(n);
        project.scenes[to].sounds.push(sound);
    }
}

/// An exact copy of a scene whose sounds can be edited on their own.
pub fn duplicate(scene: &Scene) -> Scene {
    let mut copy = scene.clone();
    copy.id = new_id("scene");
    for s in &mut copy.sounds {
        s.id = new_id("sound");
    }
    copy
}

/// The scene that follows: same place, everybody where they ended up.
pub fn continued(scene: &Scene, project: &Project, catalog: &ThemeCatalog) -> Scene {
    let end = scene.duration;
    let mut next = Scene {
        id: new_id("scene"),
        duration: NEW_SCENE,
        background: scene.background.clone(),
        ..Default::default()
    };
    let shot = scene.camera.sampled(end);
    next.camera = Camera {
        keys: Vec::new(),
        ..shot
    };
    for actor in &scene.actors {
        if !actor.visible_at(end, end) {
            continue;
        }
        let local = (end - actor.start).max(0.0);
        let mut a = actor.clone();
        let (x, y, w, h, rotation, flip) = actor.transform_at(local, end);
        Placement { x, y, scale_x: w, scale_y: h, rotation, flip }.write_actor(&mut a);
        a.motion = None;
        a.speech.clear();
        (a.start, a.duration) = (0.0, 0.0);
        if let Some(cue) = actor.cue_at(local) {
            let mut cue = cue.clone();
            cue.phase += (local - cue.time).max(0.0);
            cue.time = 0.0;
            if let Some(rest) = resting_action(project, catalog, actor, &cue) {
                (cue.action_id, cue.phase) = (rest, 0.0);
            }
            a.cues = vec![cue];
        }
        next.actors.push(a);
    }
    for prop in &scene.props {
        if !prop.visible_at(end, end) {
            continue;
        }
        let mut p = prop.clone();
        let (x, y, w, h, rotation, flip) = prop.transform_at(end, end);
        Placement { x, y, scale_x: w, scale_y: h, rotation, flip }.write_prop(&mut p);
        p.motion = None;
        (p.start, p.duration) = (0.0, 0.0);
        next.props.push(p);
    }
    for bubble in &scene.bubbles {
        // Signs and captions stay; what somebody said does not.
        let stays = matches!(bubble.kind, BubbleKind::Caption | BubbleKind::Sign | BubbleKind::Blank);
        if stays && bubble.visible_at(end) {
            let mut b = bubble.clone();
            (b.start, b.duration) = (0.0, next.duration);
            next.bubbles.push(b);
        }
    }
    for effect in &scene.effects {
        if effect.visible_at(end, end) && carries_over(&effect.asset_id) {
            let mut e = effect.clone();
            (e.start, e.duration) = (0.0, 0.0);
            next.effects.push(e);
        }
    }
    next
}

/// Walking ends with the scene: the next one starts standing.
fn resting_action(
    project: &Project,
    catalog: &ThemeCatalog,
    actor: &Actor,
    cue: &ActionCue,
) -> Option<String> {
    let character = project.character(&actor.character_id)?;
    if let Some(id) = &character.prebuilt_id {
        let pb = catalog.prebuilt(id)?;
        let moving = pb.actions.iter().any(|a| a.id == cue.action_id && a.file == pb.motion);
        return (moving && pb.motion != pb.default_action).then(|| pb.default_action.clone());
    }
    let shape = catalog.bodyshape(&character.bodyshape)?;
    let moving = catalog.action_for(Some(&shape.id), &cue.action_id)?.is_motion;
    let rest = match shape.default_action.as_str() {
        "" => "stand",
        id => id,
    };
    moving.then(|| rest.to_string())
}

/// Effects the classic editor kept when a scene was continued. The others are
/// one-off moments such as an explosion.
fn carries_over(asset_id: &str) -> bool {
    const KEPT: &[&str] = &[
        "ncc_ninja_fx04", "ncc_ninja_fx03", "ncc_ninja_fx01", "ncc_fx", "ncc_sci", "ncc_jp",
        "circle_fade", "black_bar", "earthquake", "upsideDown", "bumpyride", "hovering",
        "effect_gray", "effect_spedia", "dra", "DV_screen", "water_flood", "bomb", "ppl", "aud",
        "crowd_music", "flash_light", "gnn_news", "old_film", "snow", "hyper_snow", "lightening",
        "fire", "ncc_transition01", "hp_bar_fx",
    ];
    let name = asset_id.strip_prefix("common.").unwrap_or(asset_id);
    KEPT.iter().any(|k| name.starts_with(k))
}

/// Make a scene long enough for everything said in it.
pub fn fit_speech(scene: &mut Scene) {
    let last = scene
        .actors
        .iter()
        .flat_map(|a| a.speech.iter().map(move |s| a.start + s.time + s.duration))
        .fold(0.0, f32::max);
    if last > scene.duration {
        scene.duration = (last / SNAP).ceil() * SNAP;
    }
}

/// The part of the scene a camera shot shows: centre, width and height.
pub fn shot_frame(shot: &CameraKey, stage: (f32, f32)) -> (f32, f32, f32, f32) {
    let zoom = shot.zoom.max(0.05);
    let (sin, cos) = (-shot.rotation.to_radians()).sin_cos();
    let (dx, dy) = (-shot.x / zoom, -shot.y / zoom);
    (
        stage.0 * 0.5 + dx * cos - dy * sin,
        stage.1 * 0.5 + dx * sin + dy * cos,
        stage.0 / zoom,
        stage.1 / zoom,
    )
}

/// Point a camera shot at a part of the scene.
pub fn frame_shot(shot: &mut CameraKey, stage: (f32, f32), center: (f32, f32), width: f32) {
    shot.zoom = (stage.0 / width.max(1.0)).clamp(0.2, 20.0);
    let (sin, cos) = shot.rotation.to_radians().sin_cos();
    let (dx, dy) = (center.0 - stage.0 * 0.5, center.1 - stage.1 * 0.5);
    // Adding zero turns -0 into 0.
    shot.x = -shot.zoom * (dx * cos - dy * sin) + 0.0;
    shot.y = -shot.zoom * (dx * sin + dy * cos) + 0.0;
}

/// The scene's camera as a list of shots, always at least one.
pub fn shots(camera: &Camera) -> Vec<CameraKey> {
    if camera.keys.is_empty() {
        let c = camera.sanitized();
        return vec![CameraKey {
            time: 0.0,
            x: c.x,
            y: c.y,
            zoom: c.zoom,
            rotation: c.rotation,
        }];
    }
    camera.keys.clone()
}

pub fn set_shots(camera: &mut Camera, shots: Vec<CameraKey>) {
    let Some(first) = shots.first().copied() else {
        *camera = Camera::default();
        return;
    };
    *camera = Camera {
        x: first.x,
        y: first.y,
        zoom: first.zoom,
        rotation: first.rotation,
        keys: if shots.len() > 1 { shots } else { Vec::new() },
    };
}

pub fn has_camera(camera: &Camera) -> bool {
    shots(camera)
        .iter()
        .any(|s| (s.zoom - 1.0).abs() > 0.001 || s.x.abs() > 0.1 || s.y.abs() > 0.1 || s.rotation != 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zapper_core::{Character, SpeechCue};

    fn actor() -> Actor {
        let mut a = Actor::new(&Character::default(), 1);
        a.id = "a".into();
        (a.x, a.y) = (100.0, 200.0);
        a
    }

    fn scene() -> Scene {
        Scene {
            duration: 4.0,
            actors: vec![actor()],
            ..Default::default()
        }
    }

    #[test]
    fn each_end_of_a_movement_is_edited_on_its_own() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        add_movement(&mut s, &who, 550.0);
        let ends = |s: &Scene| {
            let keys = &s.actors[0].motion.as_ref().unwrap().keys;
            (keys[0].x, keys[1].x, keys[1].scale_x)
        };
        assert_eq!(ends(&s), (100.0, 230.0, 1.0));
        place(&mut s, &who, End::Finish, |p| {
            p.x += 20.0;
            p.scale_x *= 2.0;
        });
        assert_eq!(ends(&s), (100.0, 250.0, 2.0));
        assert_eq!((s.actors[0].x, s.actors[0].scale), (100.0, 1.0));
        place(&mut s, &who, End::Start, |p| p.x -= 10.0);
        assert_eq!(ends(&s), (90.0, 250.0, 2.0));
        assert_eq!(s.actors[0].x, 90.0);
        place(&mut s, &who, End::Both, |p| p.x += 5.0);
        assert_eq!(ends(&s), (95.0, 255.0, 2.0));
    }

    #[test]
    fn objects_slide_in_and_out() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        let stage = (550.0, 360.0);
        slide_in(&mut s, &who, Side::Left, stage);
        slide_out(&mut s, &who, Side::Right, stage);
        let keys = s.actors[0].motion.clone().unwrap().keys;
        let path: Vec<(f32, f32)> = keys.iter().map(|k| (k.t, k.x)).collect();
        assert_eq!(path, [(0.0, -120.0), (0.5, 100.0), (3.5, 100.0), (4.0, 670.0)]);
        assert_eq!(s.actors[0].x, -120.0);
        remove_movement(&mut s, &who, stage);
        assert!(s.actors[0].motion.is_none());
        assert_eq!(s.actors[0].x, 100.0);
    }

    #[test]
    fn uneven_sizes_survive_an_edit() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        place(&mut s, &who, End::Both, |p| p.scale_y = 2.5);
        let (_, _, w, h, _, _) = s.actors[0].transform_at(0.0, 4.0);
        assert_eq!((w, h), (1.0, 2.5));
    }

    #[test]
    fn layers_swap_with_their_neighbour() {
        let mut s = scene();
        let mut front = actor();
        (front.id, front.layer) = ("b".into(), 5);
        s.actors.push(front);
        let (a, b) = (Selection::Actor("a".into()), Selection::Actor("b".into()));
        assert!(!change_layer(&mut s, &b, true), "already in front");
        assert!(change_layer(&mut s, &a, true));
        assert!(s.actors[0].layer > s.actors[1].layer);
    }

    #[test]
    fn a_continued_scene_starts_where_the_last_one_ended() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        add_movement(&mut s, &who, 550.0);
        s.actors[0].speech.push(SpeechCue::default());
        let mut gone = actor();
        (gone.id, gone.duration) = ("gone".into(), 1.0);
        s.actors.push(gone);
        s.sounds.push(SoundClip::new("a.mp3", "A", 2.0));
        let next = continued(&s, &Project::default(), &ThemeCatalog::default());
        assert_eq!(next.actors.len(), 1);
        let a = &next.actors[0];
        assert_eq!(a.x, 230.0);
        assert!(a.motion.is_none() && a.speech.is_empty() && next.sounds.is_empty());
        // The pose carries on instead of starting over.
        assert_eq!(a.cues[0].phase, 4.0);
        assert_eq!(next.duration, 2.5);
    }

    #[test]
    fn sounds_move_between_scenes() {
        let mut p = Project {
            scenes: vec![scene(), scene()],
            ..Default::default()
        };
        let sound = SoundClip::new("a.mp3", "A", 2.0);
        let id = sound.id.clone();
        p.scenes[0].sounds.push(sound);
        move_sound(&mut p, &id, 5.5);
        assert!(p.scenes[0].sounds.is_empty());
        assert_eq!(p.scenes[1].sounds[0].start, 1.5);
        move_sound(&mut p, &id, -3.0);
        assert_eq!((find_sound(&p, &id), p.scenes[0].sounds[0].start), (Some((0, 0)), 0.0));
    }

    #[test]
    fn a_scene_grows_to_fit_a_long_line() {
        let mut s = scene();
        s.actors[0].speech.push(SpeechCue {
            time: 1.0,
            duration: 5.0,
            ..Default::default()
        });
        fit_speech(&mut s);
        assert!(s.duration >= 6.0 && s.duration < 6.2);
    }

    #[test]
    fn camera_frames_and_shots_agree() {
        for rotation in [0.0, 20.0] {
            let mut shot = CameraKey {
                rotation,
                ..Default::default()
            };
            frame_shot(&mut shot, (550.0, 310.0), (150.0, 90.0), 275.0);
            let (x, y, w, h) = shot_frame(&shot, (550.0, 310.0));
            assert!((x - 150.0).abs() < 0.01 && (y - 90.0).abs() < 0.01, "{x} {y}");
            assert!((w - 275.0).abs() < 0.01 && (h - 155.0).abs() < 0.01);
        }
    }
}
