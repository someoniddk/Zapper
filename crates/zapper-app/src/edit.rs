//! Changes to scenes and the objects in them, without any drawing.

use std::sync::Arc;

use zapper_core::{
    new_id, ActionCue, Actor, Bubble, BubbleKind, Camera, CameraKey, EffectObject, MotionPath,
    MotionPoint, Project, PropObject, Scene, ScriptedEffect, SoundClip, ThemeCatalog, Ease, Transition,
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

/// The nearest whole frame, never before the start.
pub fn frame_of(t: f32) -> f32 {
    ((t / FRAME).round() * FRAME).max(0.0)
}

/// Which end of a moving object an edit is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Start,
    Finish,
    /// The whole path at once.
    Both,
    /// One keyframe in the middle; the others stay where they are.
    Key(usize),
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
            ..MotionPoint::default()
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
    if let End::Key(i) = end {
        if let Some(key) = path.keys.get_mut(i) {
            let mut at = Placement::of_key(key);
            change(&mut at);
            *key = MotionPoint { t: key.t, opacity: key.opacity, ease: key.ease, ..at.key(0.0) };
        }
        return Placement::of_key(&path.keys[0]);
    }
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
            End::Both | End::Key(_) => 1.0,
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

/// How something enters and leaves: its two effects.
pub fn transitions_mut<'a>(
    scene: &'a mut Scene,
    what: &Selection,
) -> Option<(&'a mut Option<Transition>, &'a mut Option<Transition>)> {
    match what {
        Selection::Actor(id) => scene.actor_mut(id).map(|a| (&mut a.enter, &mut a.exit)),
        Selection::Prop(id) => scene.props.iter_mut().find(|p| p.id == *id).map(|p| (&mut p.enter, &mut p.exit)),
        Selection::Bubble(id) => scene.bubbles.iter_mut().find(|b| b.id == *id).map(|b| (&mut b.enter, &mut b.exit)),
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

/// Give the object a slide towards the roomier side of the stage. Like in the
/// classic editor it lasts as long as the scene.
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
    let mut to = base.key((length - FRAME).max(FRAME));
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

/// When the scene ends on the object's own clock. Keyframes of a character
/// count from when it appears; those of a prop from the start of the scene.
pub fn clock_end(scene: &Scene, what: &Selection) -> f32 {
    let start = match what {
        Selection::Actor(id) => scene.actor(id).map_or(0.0, |a| a.start),
        _ => 0.0,
    };
    (scene.duration - start).max(0.0)
}

/// The keyframe within half a frame of `t`, the nearest one if two are.
pub fn key_at(path: &MotionPath, t: f32) -> Option<usize> {
    let gap = |k: &MotionPoint| (k.t - t).abs();
    let (i, key) = path.keys.iter().enumerate().min_by(|a, b| gap(a.1).total_cmp(&gap(b.1)))?;
    (gap(key) <= FRAME * 0.5).then_some(i)
}

/// Store the object as it is at `t` in a keyframe, and say which one it is.
/// A key that is already there, or less than a frame away, is used as it is.
/// An object that does not move yet gets a second key, so there is always
/// something to move from: at the start, or at the end for a key at the start.
pub fn add_key(scene: &mut Scene, what: &Selection, t: f32) -> Option<usize> {
    let length = clock_end(scene, what).max(2.0 * FRAME);
    let t = t.clamp(0.0, length);
    if let Some(path) = motion(scene, what).filter(|m| m.keys.len() >= 2) {
        let near = |k: &MotionPoint| (k.t - t).abs() < FRAME - 1e-4;
        if let Some(i) = key_at(path, t).or_else(|| path.keys.iter().position(near)) {
            return Some(i);
        }
        let mut key = path.sample(t)?;
        key.t = t;
        let mut keys = path.keys.clone();
        let i = keys.iter().position(|k| k.t > t).unwrap_or(keys.len());
        keys.insert(i, key);
        *motion_mut(scene, what)? = Some(MotionPath::new(keys));
        return Some(i);
    }
    let here = keys_of(scene, what)?[0];
    let (keys, i) = if t >= FRAME {
        (vec![MotionPoint { t: 0.0, ..here }, MotionPoint { t, ..here }], 1)
    } else {
        (vec![MotionPoint { t: 0.0, ..here }, MotionPoint { t: (length - FRAME).max(FRAME), ..here }], 0)
    };
    *motion_mut(scene, what)? = Some(MotionPath::new(keys));
    Some(i)
}

/// Retime a keyframe. It stays a frame away from its neighbours and inside
/// the scene. Returns the time it got.
pub fn move_key(scene: &mut Scene, what: &Selection, i: usize, t: f32) -> f32 {
    let length = clock_end(scene, what);
    let Some(Some(path)) = motion_mut(scene, what) else { return t };
    let n = path.keys.len();
    if i >= n {
        return t;
    }
    let low = if i > 0 { path.keys[i - 1].t + FRAME } else { 0.0 };
    let high = if i + 1 < n { path.keys[i + 1].t - FRAME } else { length };
    let t = t.clamp(low, high.max(low));
    path.keys[i].t = t;
    t
}

/// Remove a keyframe. With one key left the object simply stands there.
pub fn delete_key(scene: &mut Scene, what: &Selection, i: usize) {
    let Some(mut keys) = motion(scene, what).map(|m| m.keys.clone()) else { return };
    if i >= keys.len() {
        return;
    }
    keys.remove(i);
    if keys.len() >= 2 {
        if let Some(motion) = motion_mut(scene, what) {
            *motion = Some(MotionPath::new(keys));
        }
        return;
    }
    let Some(rest) = keys.first().copied() else { return };
    store_path(scene, what, vec![rest]);
    if let Some(motion) = motion_mut(scene, what) {
        *motion = None;
    }
}

/// How the object goes on from keyframe `i`.
pub fn set_ease(scene: &mut Scene, what: &Selection, i: usize, ease: Ease) {
    if let Some(Some(path)) = motion_mut(scene, what) {
        if let Some(key) = path.keys.get_mut(i) {
            key.ease = ease;
        }
    }
}

/// How visible the object is at keyframe `i`, 0 to 1.
pub fn set_key_opacity(scene: &mut Scene, what: &Selection, i: usize, opacity: f32) {
    if let Some(Some(path)) = motion_mut(scene, what) {
        if let Some(key) = path.keys.get_mut(i) {
            key.opacity = opacity.clamp(0.0, 1.0);
        }
    }
}

/// Every object of a scene, the front one first.
pub fn layer_list(scene: &Scene) -> Vec<Selection> {
    draw_order(scene).into_iter().rev().map(|(_, s)| s).collect()
}

/// Put objects in the given order, the first one in front.
pub fn restack(scene: &mut Scene, front_first: &[Selection]) {
    let n = front_first.len();
    for (i, what) in front_first.iter().enumerate() {
        set_layer(scene, what, (n - i) as i32);
    }
}

fn set_layer(scene: &mut Scene, what: &Selection, layer: i32) {
    match what {
        Selection::Prop(id) => scene.props.iter_mut().filter(|p| p.id == *id).for_each(|p| p.layer = layer),
        Selection::Actor(id) => scene.actors.iter_mut().filter(|a| a.id == *id).for_each(|a| a.layer = layer),
        Selection::Bubble(id) => scene.bubbles.iter_mut().filter(|b| b.id == *id).for_each(|b| b.layer = layer),
        Selection::Effect(id) => scene.effects.iter_mut().filter(|e| e.id == *id).for_each(|e| e.layer = layer),
        _ => {}
    }
}

/// Whether the object is locked against picking and dragging on the stage.
pub fn is_locked(scene: &Scene, what: &Selection) -> bool {
    match what {
        Selection::Prop(id) => scene.props.iter().any(|p| p.id == *id && p.locked),
        Selection::Actor(id) => scene.actors.iter().any(|a| a.id == *id && a.locked),
        Selection::Bubble(id) => scene.bubbles.iter().any(|b| b.id == *id && b.locked),
        Selection::Effect(id) => scene.effects.iter().any(|e| e.id == *id && e.locked),
        _ => false,
    }
}

pub fn set_locked(scene: &mut Scene, what: &Selection, locked: bool) {
    match what {
        Selection::Prop(id) => scene.props.iter_mut().filter(|p| p.id == *id).for_each(|p| p.locked = locked),
        Selection::Actor(id) => scene.actors.iter_mut().filter(|a| a.id == *id).for_each(|a| a.locked = locked),
        Selection::Bubble(id) => scene.bubbles.iter_mut().filter(|b| b.id == *id).for_each(|b| b.locked = locked),
        Selection::Effect(id) => scene.effects.iter_mut().filter(|e| e.id == *id).for_each(|e| e.locked = locked),
        _ => {}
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
        set_layer(scene, s, n as i32 + 1);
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

/// The theme each character comes from.
pub type Themes<'a> = &'a dyn Fn(&zapper_core::Character) -> Arc<ThemeCatalog>;

/// The scene that follows: same place, everybody where they ended up.
pub fn continued(scene: &Scene, project: &Project, themes: Themes) -> Scene {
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
        // Already there, and staying.
        (a.enter, a.exit) = (None, None);
        a.speech.clear();
        (a.start, a.duration) = (0.0, 0.0);
        if let Some(cue) = actor.cue_at(local) {
            let mut cue = cue.clone();
            cue.phase = cue.played(local);
            cue.time = 0.0;
            if let Some(rest) = resting_action(project, themes, actor, &cue) {
                (cue.action_id, cue.phase, cue.speed) = (rest, 0.0, 1.0);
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
        (p.enter, p.exit) = (None, None);
        (p.start, p.duration) = (0.0, 0.0);
        next.props.push(p);
    }
    for bubble in &scene.bubbles {
        // Signs and captions stay; what somebody said does not.
        let stays = matches!(bubble.kind, BubbleKind::Caption | BubbleKind::Sign | BubbleKind::Blank);
        if stays && bubble.visible_at(end) {
            let mut b = bubble.clone();
            (b.start, b.duration) = (0.0, next.duration);
            (b.enter, b.exit) = (None, None);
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
pub fn resting_action(project: &Project, themes: Themes, actor: &Actor, cue: &ActionCue) -> Option<String> {
    let character = project.character(&actor.character_id)?;
    let catalog = &themes(character);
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
pub fn carries_over(asset_id: &str) -> bool {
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

/// How far from the end of the scene something may stop and still belong to it.
const NEAR_END: f32 = 2.5 * FRAME;

/// Change the length of a scene. Nothing in it plays slower or faster: what
/// lasted until the end still does, what happens at the end (walking off, fading
/// out) still happens there, and everything else keeps its time. `rest` names
/// the action somebody stands still with after walking.
pub fn resize(
    scene: &mut Scene,
    length: f32,
    stage: (f32, f32),
    rest: impl Fn(&Actor, &ActionCue) -> Option<String>,
) {
    let old = scene.duration;
    let length = length.max(SHORTEST_SCENE);
    let by = length - old;
    scene.duration = length;
    // Things with a time of their own that stopped with the scene.
    let last = |start: f32, duration: &mut f32| {
        if *duration > 0.0 && (start + *duration - old).abs() < NEAR_END {
            *duration = (length - start).max(FRAME);
        }
    };
    for a in &mut scene.actors {
        last(a.start, &mut a.duration);
        let Some(path) = &mut a.motion else { continue };
        let arrives = path.keys.last().map_or(0.0, |k| k.t);
        if (a.start + arrives - old).abs() >= NEAR_END || move_exit(path, by, stage) {
            continue;
        }
        // There earlier than the scene ends: no walking on the spot.
        if by > 0.0 {
            let standing = a.cue_at(arrives).and_then(|c| Some(ActionCue { action_id: rest(a, c)?, ..c.clone() }));
            if let Some(cue) = standing {
                a.cues.push(ActionCue { time: arrives, phase: 0.0, speed: 1.0, ..cue });
            }
        }
    }
    for p in &mut scene.props {
        last(p.start, &mut p.duration);
        if let Some(path) = &mut p.motion {
            if path.keys.last().is_some_and(|k| (k.t - old).abs() < NEAR_END) {
                move_exit(path, by, stage);
            }
        }
    }
    for b in &mut scene.bubbles {
        last(b.start, &mut b.duration);
    }
    for e in &mut scene.effects {
        if leaves_with_scene(e, old) {
            e.start = (e.start + by).max(0.0);
        } else if carries_over(&e.asset_id) || e.scripted().is_some() {
            last(e.start, &mut e.duration);
        }
    }
}

fn leaves_with_scene(e: &EffectObject, length: f32) -> bool {
    e.scripted() == Some(ScriptedEffect::FadeOut)
        && e.duration > 0.0
        && (e.start + e.duration - length).abs() < NEAR_END
}

/// The key where an object sets off to leave the stage at the end of its path.
fn exit_of(path: &MotionPath, stage: (f32, f32)) -> Option<usize> {
    let keys = &path.keys;
    let gone = keys.last()?;
    let outside = gone.x < -20.0 || gone.x > stage.0 + 20.0 || gone.y < 0.0 || gone.y > stage.1 + 80.0;
    let still = |a: &MotionPoint, b: &MotionPoint| (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5;
    let from = keys.windows(2).rposition(|k| still(&k[0], &k[1])).map_or(0, |i| i + 1);
    let waits = from > 0 || keys[0].t > 0.01;
    (outside && waits && from + 1 < keys.len()).then_some(from)
}

/// Let an object leave earlier or later, as fast as before.
fn move_exit(path: &mut MotionPath, by: f32, stage: (f32, f32)) -> bool {
    let Some(from) = exit_of(path, stage) else { return false };
    let before = if from > 0 { path.keys[from - 1].t } else { 0.0 };
    let by = by.max(before - path.keys[from].t);
    path.keys[from..].iter_mut().for_each(|k| k.t += by);
    true
}

/// When everything in a scene is over, or 0 if nothing in it has an end: lines,
/// effects, movements, texts, camera shots, and the sounds that count. What
/// simply lasts as long as the scene does not need it to be any longer, and
/// what already goes on after `within` seconds is left out.
pub fn content_end(
    scene: &Scene,
    stage: (f32, f32),
    within: f32,
    counts: impl Fn(&SoundClip) -> bool,
) -> f32 {
    let length = scene.duration;
    let mut ends: Vec<f32> = Vec::new();
    let timed = |start: f32, duration: f32| match duration {
        d if d <= 0.0 => 0.0,
        d if (start + d - length).abs() < NEAR_END => start,
        d => start + d,
    };
    let path = |path: &Option<MotionPath>, start: f32| {
        let Some((path, last)) = path.as_ref().and_then(|p| Some((p, p.keys.last()?.t))) else {
            return 0.0;
        };
        let at_end = (start + last - length).abs() < NEAR_END;
        match exit_of(path, stage).filter(|_| at_end) {
            Some(0) => start + last - path.keys[0].t,
            Some(from) => start + last - (path.keys[from].t - path.keys[from - 1].t),
            None => start + last,
        }
    };
    for a in &scene.actors {
        ends.push(timed(a.start, a.duration));
        ends.push(path(&a.motion, a.start));
        ends.extend(a.speech.iter().map(|s| a.start + s.time + s.duration));
        ends.extend(a.cues.iter().filter(|c| c.time > 0.0).map(|c| a.start + c.time));
    }
    for p in &scene.props {
        ends.push(timed(p.start, p.duration));
        ends.push(path(&p.motion, 0.0));
    }
    ends.extend(scene.bubbles.iter().map(|b| timed(b.start, b.duration)));
    for e in &scene.effects {
        ends.push(if leaves_with_scene(e, length) {
            e.duration
        } else if carries_over(&e.asset_id) || e.scripted().is_some() {
            timed(e.start, e.duration)
        } else if e.duration > 0.0 {
            e.start + e.duration
        } else {
            e.start
        });
    }
    ends.extend(scene.camera.keys.iter().skip(1).map(|k| k.time));
    ends.extend(scene.sounds.iter().filter(|s| counts(s)).map(|s| s.start + s.duration));
    let end = ends.into_iter().filter(|e| *e <= within + 0.001).fold(0.0, f32::max);
    (end / SNAP - 0.01).ceil().max(0.0) * SNAP
}

/// When the last line of a scene ends, or 0 if nobody speaks.
pub fn speech_end(scene: &Scene) -> f32 {
    let lines = scene.actors.iter().flat_map(|a| a.speech.iter().map(|s| a.start + s.time + s.duration));
    (lines.fold(0.0, f32::max) / SNAP - 0.01).ceil().max(0.0) * SNAP
}

/// Whether anything in a scene plays slower or faster than it was drawn.
pub fn has_speeds(scene: &Scene) -> bool {
    let other = |speed: f32| (speed - 1.0).abs() > 0.005;
    scene.actors.iter().flat_map(|a| &a.cues).any(|c| other(c.speed)) || scene.props.iter().any(|p| other(p.speed))
}

pub fn normal_speeds(scene: &mut Scene) {
    scene.actors.iter_mut().flat_map(|a| &mut a.cues).for_each(|c| c.speed = 1.0);
    scene.props.iter_mut().for_each(|p| p.speed = 1.0);
}

/// Which edge of a bar on the timeline is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

/// Drag one edge of an object's time to `at` seconds of the scene. It is there
/// for more or less of the scene; what it does keeps its speed.
pub fn drag_edge(scene: &mut Scene, what: &Selection, edge: Edge, at: f32) {
    const SHORTEST: f32 = 3.0 * FRAME;
    let length = scene.duration;
    let times = |start: f32, duration: f32| {
        let end = if duration > 0.0 { start + duration } else { length.max(start + SHORTEST) };
        let (from, to) = match edge {
            Edge::Left => (at.clamp(0.0, (end - SHORTEST).max(0.0)), end),
            Edge::Right => (start, at.max(start + SHORTEST)),
        };
        // Back at the end of the scene it lasts until the end again.
        let open = duration <= 0.0 && edge == Edge::Left || (to - length).abs() < FRAME * 0.5;
        (from, if open { 0.0 } else { to - from }, from - start)
    };
    match what {
        Selection::Actor(id) => {
            let Some(a) = scene.actor_mut(id) else { return };
            let (start, duration, cut) = times(a.start, a.duration);
            let before = a.start;
            crop_path(&mut a.motion, cut);
            crop_cues(&mut a.cues, cut);
            (a.start, a.duration) = (start, duration);
            for line in &mut a.speech {
                line.time = (line.time + before - start).max(0.0);
            }
        }
        // The movement of a prop counts from the start of the scene.
        Selection::Prop(id) => {
            let Some(p) = scene.props.iter_mut().find(|p| p.id == *id) else { return };
            (p.start, p.duration, _) = times(p.start, p.duration);
        }
        Selection::Bubble(id) => {
            let Some(b) = scene.bubbles.iter_mut().find(|b| b.id == *id) else { return };
            (b.start, b.duration, ..) = times(b.start, b.duration);
        }
        Selection::Effect(id) => {
            let Some(e) = scene.effects.iter_mut().find(|e| e.id == *id) else { return };
            (e.start, e.duration, ..) = times(e.start, e.duration);
        }
        _ => {}
    }
}

/// Leave out the first seconds of a movement.
fn crop_path(path: &mut Option<MotionPath>, cut: f32) {
    let Some(motion) = path else { return };
    if cut > 0.0 {
        if let Some(mut first) = motion.sample(cut) {
            first.t = cut;
            motion.keys.retain(|k| k.t > cut + 0.001);
            motion.keys.insert(0, first);
        }
        if motion.keys.len() < 2 {
            let mut last = motion.keys[0];
            last.t += FRAME;
            motion.keys.push(last);
        }
    }
    motion.keys.iter_mut().for_each(|k| k.t -= cut);
}

/// Leave out the first seconds of what a character does.
fn crop_cues(cues: &mut Vec<ActionCue>, cut: f32) {
    cues.sort_by(|a, b| a.time.total_cmp(&b.time));
    // The last one before the cut is what goes on after it.
    let first = cues.iter().rposition(|c| c.time <= cut + 0.0001).unwrap_or(0);
    cues.drain(..first);
    for (i, cue) in cues.iter_mut().enumerate() {
        if i == 0 && cue.time <= cut {
            (cue.phase, cue.time) = (cue.played(cut), 0.0);
        } else if i > 0 || cue.time > 0.0 {
            cue.time -= cut;
        }
    }
}

/// Drag one edge of a sound to `at` seconds of its scene. The sound itself
/// stays where it is; less or more of it is heard. `whole` is the length of its
/// file, if that is known.
pub fn crop_sound(s: &mut SoundClip, edge: Edge, at: f32, whole: Option<f32>) {
    const SHORTEST: f32 = 6.0 * FRAME;
    match edge {
        Edge::Left => {
            let first = if s.looped { 0.0 } else { (s.start - s.trim).max(0.0) };
            let start = at.clamp(first, (s.start + s.duration - SHORTEST).max(first));
            let cut = start - s.start;
            s.trim = (s.trim + cut).max(0.0);
            if let Some(whole) = whole.filter(|w| *w > 0.0) {
                s.trim %= whole;
            }
            (s.start, s.duration) = (start, s.duration - cut);
        }
        Edge::Right => {
            s.duration = (at - s.start).max(SHORTEST);
            // Pulled past its end, a sound starts over.
            if whole.is_some_and(|w| s.duration > w - s.trim + 3.0 * FRAME) {
                s.looped = true;
            }
        }
    }
}

/// Cut a sound in two at a moment of its scene.
pub fn split_sound(scene: &mut Scene, n: usize, at: f32) -> Option<String> {
    let s = scene.sounds.get_mut(n)?;
    let first = at - s.start;
    if first < 3.0 * FRAME || s.duration - first < 3.0 * FRAME || s.looped {
        return None;
    }
    let mut rest = s.clone();
    rest.id = new_id("sound");
    (rest.start, rest.trim, rest.duration) = (at, s.trim + first, s.duration - first);
    rest.fade_in = 0.0;
    (s.duration, s.fade_out) = (first, 0.0);
    let id = rest.id.clone();
    scene.sounds.push(rest);
    Some(id)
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
        let next = continued(&s, &Project::default(), &|_| Arc::new(ThemeCatalog::default()));
        assert_eq!(next.actors.len(), 1);
        let a = &next.actors[0];
        assert_eq!(a.x, 230.0);
        assert!(a.motion.is_none() && a.speech.is_empty() && next.sounds.is_empty());
        // The pose carries on instead of starting over.
        assert_eq!(a.cues[0].phase, 4.0);
        assert_eq!(next.duration, 2.5);
    }

    #[test]
    fn who_carries_on_does_not_enter_or_leave_again() {
        let mut s = scene();
        let fade = Some(zapper_core::Transition::new(zapper_core::TransitionKind::Fade));
        (s.actors[0].enter, s.actors[0].exit) = (fade, fade);
        let mut prop = PropObject::new("p.swf", "P", 1);
        (prop.enter, prop.exit) = (fade, fade);
        s.props.push(prop);
        let sign = Bubble { kind: BubbleKind::Sign, enter: fade, exit: fade, duration: s.duration, ..Bubble::default() };
        s.bubbles.push(sign);
        let next = continued(&s, &Project::default(), &|_| Arc::new(ThemeCatalog::default()));
        assert!(next.actors[0].enter.is_none() && next.actors[0].exit.is_none());
        assert!(next.props[0].enter.is_none() && next.props[0].exit.is_none());
        assert!(next.bubbles[0].enter.is_none() && next.bubbles[0].exit.is_none());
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

    const STAGE: (f32, f32) = (550.0, 310.0);

    #[test]
    fn a_longer_scene_keeps_its_speed() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        add_movement(&mut s, &who, 550.0);
        s.actors[0].speech.push(SpeechCue { time: 1.0, ..Default::default() });
        s.camera.keys = vec![CameraKey::default(), CameraKey { time: 2.0, ..Default::default() }];
        s.bubbles.push(Bubble { start: 1.0, duration: 3.0, ..Default::default() });
        let before = s.clone();
        for length in [8.0, 100.0, 3.0] {
            let mut s = before.clone();
            resize(&mut s, length, STAGE, |_, _| Some("rest".into()));
            for t in [0.5, 1.0, 2.0, 2.9] {
                let place = |s: &Scene| s.actors[0].transform_at(t, s.duration);
                assert_eq!(place(&s), place(&before), "{length} {t}");
                let played = |s: &Scene| s.actors[0].cue_at(t).unwrap().played(t);
                assert_eq!(played(&s), played(&before));
            }
            assert_eq!((s.camera.keys[1].time, s.actors[0].speech[0].time), (2.0, 1.0));
            assert_eq!(s.bubbles[0].duration, length - 1.0, "texts stay until the end");
            let resting = s.actors[0].cue_at(length).unwrap().action_id == "rest";
            assert_eq!(resting, length > 4.0, "no walking on the spot");
        }
    }

    #[test]
    fn leaving_and_fading_out_stay_at_the_end() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        slide_in(&mut s, &who, Side::Left, STAGE);
        slide_out(&mut s, &who, Side::Right, STAGE);
        s.effects.push(EffectObject {
            asset_id: ScriptedEffect::FadeOut.id().into(),
            start: 3.0,
            duration: 1.0,
            ..effect()
        });
        let times = |s: &Scene| s.actors[0].motion.as_ref().unwrap().keys.iter().map(|k| k.t).collect::<Vec<_>>();
        assert_eq!(content_end(&s, STAGE, 4.0, |_| true), 1.0);
        resize(&mut s, 6.0, STAGE, |_, _| None);
        assert_eq!(times(&s), [0.0, 0.5, 5.5, 6.0]);
        assert_eq!((s.effects[0].start, s.effects[0].duration), (5.0, 1.0));
        resize(&mut s, 1.0, STAGE, |_, _| None);
        assert_eq!(times(&s), [0.0, 0.5, 0.5, 1.0]);
        assert_eq!((s.effects[0].start, s.effects[0].duration), (0.0, 1.0));
    }

    fn effect() -> EffectObject {
        EffectObject {
            id: "e".into(),
            asset_id: "common.explosion".into(),
            name: String::new(),
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            rotation: 0.0,
            opacity: 1.0,
            layer: 0,
            start: 0.0,
            duration: 0.0,
            hidden: false,
            locked: false,
            inside_camera: false,
        }
    }

    #[test]
    fn a_scene_knows_how_long_it_has_to_be() {
        let mut s = scene();
        assert_eq!(content_end(&s, STAGE, 4.0, |_| true), 0.0);
        s.effects.push(EffectObject { start: 1.0, duration: 1.5, ..effect() });
        assert_eq!(content_end(&s, STAGE, 4.0, |_| true), 2.5);
        s.sounds.push(SoundClip::new("bang.mp3", "Bang", 3.0));
        assert_eq!(content_end(&s, STAGE, 4.0, |_| true), 3.0);
        assert_eq!(content_end(&s, STAGE, 4.0, |_| false), 2.5, "music does not count");
        s.sounds[0].start = 2.0;
        assert_eq!(content_end(&s, STAGE, 4.0, |_| true), 2.5, "is cut off already");
        assert_eq!(content_end(&s, STAGE, f32::INFINITY, |_| true), 5.0);
        s.actors[0].speech.push(SpeechCue { time: 1.0, duration: 5.0, ..Default::default() });
        assert_eq!(speech_end(&s), 6.0);
    }

    #[test]
    fn cropping_the_front_keeps_the_rest_in_its_place() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        add_movement(&mut s, &who, 550.0);
        let wave = ActionCue { time: 2.0, action_id: "wave".into(), ..s.actors[0].cues[0].clone() };
        s.actors[0].cues.push(wave);
        s.actors[0].speech.push(SpeechCue { time: 1.5, ..Default::default() });
        let before = s.clone();
        let at = |s: &Scene, t: f32| {
            let a = &s.actors[0];
            let cue = a.cue_at(t - a.start).unwrap();
            (a.transform_at(t - a.start, s.duration).0, cue.action_id.clone(), cue.played(t - a.start))
        };
        drag_edge(&mut s, &who, Edge::Left, 1.0);
        assert_eq!((s.actors[0].start, s.actors[0].speech[0].time), (1.0, 0.5));
        for t in [1.0, 1.5, 2.5, 3.5] {
            let (old, new) = (at(&before, t), at(&s, t));
            assert!((old.0 - new.0).abs() < 0.01 && old.1 == new.1 && (old.2 - new.2).abs() < 0.01, "{t}");
        }
        drag_edge(&mut s, &who, Edge::Right, 2.0);
        assert_eq!(s.actors[0].duration, 1.0);
        assert_eq!(at(&s, 1.5).1, "stand");
    }

    #[test]
    fn a_longer_bar_keeps_its_speed() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        s.actors[0].duration = 2.0;
        drag_edge(&mut s, &who, Edge::Right, 3.0);
        assert_eq!((s.actors[0].duration, s.actors[0].cues[0].speed), (3.0, 1.0));
        drag_edge(&mut s, &who, Edge::Right, 4.0);
        assert_eq!(s.actors[0].duration, 0.0, "until the scene ends");
    }

    #[test]
    fn speeds_can_be_put_back() {
        let mut s = scene();
        assert!(!has_speeds(&s));
        s.actors[0].cues[0].speed = 2.5;
        assert!(has_speeds(&s));
        normal_speeds(&mut s);
        assert_eq!(s.actors[0].cues[0].speed, 1.0);
    }

    #[test]
    fn sounds_can_be_cropped_and_split() {
        let mut s = scene();
        s.sounds.push(SoundClip::new("a.mp3", "A", 3.0));
        crop_sound(&mut s.sounds[0], Edge::Left, 1.0, Some(3.0));
        let times = |c: &SoundClip| (c.start, c.trim, c.duration);
        assert_eq!(times(&s.sounds[0]), (1.0, 1.0, 2.0));
        crop_sound(&mut s.sounds[0], Edge::Left, 0.0, Some(3.0));
        assert_eq!(times(&s.sounds[0]), (0.0, 0.0, 3.0), "nothing is lost");
        assert!(split_sound(&mut s, 0, 1.0).is_some());
        assert_eq!(times(&s.sounds[0]), (0.0, 0.0, 1.0));
        assert_eq!(times(&s.sounds[1]), (1.0, 1.0, 2.0));
        assert!(split_sound(&mut s, 0, 0.0).is_none());
        crop_sound(&mut s.sounds[1], Edge::Right, 2.5, Some(3.0));
        assert!(!s.sounds[1].looped);
        crop_sound(&mut s.sounds[1], Edge::Right, 9.0, Some(3.0));
        assert!(s.sounds[1].looped);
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

    fn path_of(s: &Scene) -> &MotionPath {
        s.actors[0].motion.as_ref().expect("a movement")
    }

    /// An actor sliding from x 0 to x 100 over the first two seconds.
    fn sliding() -> Scene {
        let mut s = scene();
        let key = |t, x| MotionPoint { t, x, y: 200.0, ..MotionPoint::default() };
        s.actors[0].motion = Some(MotionPath::new(vec![key(0.0, 0.0), key(2.0, 100.0)]));
        s
    }

    #[test]
    fn adding_a_key_keeps_the_movement() {
        let mut s = sliding();
        let who = Selection::Actor("a".into());
        let before: Vec<f32> = (0..=40).map(|i| path_of(&s).sample(i as f32 * 0.05).unwrap().x).collect();
        assert_eq!(add_key(&mut s, &who, 1.0), Some(1));
        assert_eq!(path_of(&s).keys.len(), 3);
        assert!((path_of(&s).keys[1].x - 50.0).abs() < 1e-4);
        let after: Vec<f32> = (0..=40).map(|i| path_of(&s).sample(i as f32 * 0.05).unwrap().x).collect();
        for (a, b) in before.iter().zip(&after) {
            assert!((a - b).abs() < 1e-3, "{a} became {b}");
        }
        // A key that is already there is not added twice.
        assert_eq!(add_key(&mut s, &who, 1.0 + FRAME * 0.4), Some(1));
        assert_eq!(path_of(&s).keys.len(), 3);
    }

    #[test]
    fn adding_a_key_to_a_still_object() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        assert_eq!(add_key(&mut s, &who, 1.5), Some(1));
        let keys = &path_of(&s).keys;
        assert_eq!(keys.len(), 2);
        assert_eq!((keys[0].t, keys[1].t), (0.0, 1.5));
        assert!(keys.iter().all(|k| k.x == 100.0 && k.y == 200.0));
        // At the very start the second key goes to the end of the scene.
        let mut s = scene();
        assert_eq!(add_key(&mut s, &who, 0.0), Some(0));
        let keys = &path_of(&s).keys;
        assert_eq!(keys.len(), 2);
        assert!((keys[1].t - (4.0 - FRAME)).abs() < 1e-5);
    }

    #[test]
    fn keys_never_cross() {
        let mut s = sliding();
        let who = Selection::Actor("a".into());
        add_key(&mut s, &who, 1.0);
        let used = move_key(&mut s, &who, 1, 3.0);
        assert!((used - (2.0 - FRAME)).abs() < 1e-5);
        let used = move_key(&mut s, &who, 1, -1.0);
        assert!((used - FRAME).abs() < 1e-5);
        let used = move_key(&mut s, &who, 2, 9.0);
        assert!((used - 4.0).abs() < 1e-5, "stays inside the scene");
        let keys = &path_of(&s).keys;
        assert!(keys.windows(2).all(|w| w[1].t - w[0].t >= FRAME - 1e-5));
    }

    #[test]
    fn deleting_to_one_key_removes_the_motion() {
        let mut s = sliding();
        let who = Selection::Actor("a".into());
        delete_key(&mut s, &who, 0);
        let a = &s.actors[0];
        assert!(a.motion.is_none());
        assert_eq!((a.x, a.y), (100.0, 200.0));
    }

    #[test]
    fn dragging_on_a_middle_key_changes_only_it() {
        let mut s = sliding();
        let who = Selection::Actor("a".into());
        add_key(&mut s, &who, 1.0);
        set_ease(&mut s, &who, 1, Ease::Smooth);
        set_key_opacity(&mut s, &who, 1, 1.7);
        place(&mut s, &who, End::Key(1), |p| p.x += 10.0);
        let keys = &path_of(&s).keys;
        assert_eq!((keys[0].x, keys[2].x), (0.0, 100.0));
        assert!((keys[1].x - 60.0).abs() < 1e-4);
        assert_eq!((keys[1].ease, keys[1].opacity), (Ease::Smooth, 1.0));
        assert_eq!(key_at(path_of(&s), 1.0 + FRAME * 0.4), Some(1));
        assert_eq!(key_at(path_of(&s), 1.5), None);
    }

    #[test]
    fn restack_renumbers_in_order() {
        let mut s = scene();
        s.actors[0].layer = 5;
        let mut p = PropObject::new("x", "x", 5);
        p.id = "p".into();
        s.props.push(p);
        let b = Bubble { id: "b".into(), layer: 9, ..Bubble::default() };
        s.bubbles.push(b);
        let (a, p, b) = (Selection::Actor("a".into()), Selection::Prop("p".into()), Selection::Bubble("b".into()));
        // Ties are drawn props first, so the actor is in front of the prop.
        assert_eq!(layer_list(&s), vec![b.clone(), a.clone(), p.clone()]);
        restack(&mut s, &[p.clone(), b.clone(), a.clone()]);
        assert_eq!((s.props[0].layer, s.bubbles[0].layer, s.actors[0].layer), (3, 2, 1));
        assert_eq!(layer_list(&s), vec![p, b, a]);
    }

    #[test]
    fn locking_is_remembered() {
        let mut s = scene();
        let who = Selection::Actor("a".into());
        assert!(!is_locked(&s, &who));
        let json = serde_json::to_string(&s.actors[0]).unwrap();
        assert!(!json.contains("locked"));
        set_locked(&mut s, &who, true);
        assert!(is_locked(&s, &who));
        assert!(s.actors[0].locked);
    }

    #[test]
    fn a_late_characters_keys_end_with_the_scene() {
        // Its clock starts when it appears, one second into a four second scene.
        let mut s = sliding();
        s.actors[0].start = 1.0;
        let who = Selection::Actor("a".into());
        assert!((move_key(&mut s, &who, 1, 9.0) - 3.0).abs() < 1e-5);
        let mut s = scene();
        s.actors[0].start = 1.0;
        add_key(&mut s, &who, 0.0);
        assert!((path_of(&s).keys[1].t - (3.0 - FRAME)).abs() < 1e-5);
    }
}

