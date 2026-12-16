//! Putting modular characters together.
//!
//! An action is a *rig*: a file that moves invisible places ("slots") around.
//! The character's own parts fill them. There are two kinds of rig:
//!
//! * Comedy World and Toon Adventure: `skeleton/<shape>/<action>.swf` with one
//!   slot each for `upper_body`, `lower_body` and the head. The clothes have a
//!   drawing of their own for every action.
//! * The newer themes (Urban, Anime, Chibi, Ninja, Space Citizens):
//!   `freeaction/<shape>/<action>.swf` with a slot for every hand, foot and
//!   body. Each slot names the drawing it needs from the character's set.
//!
//! The head is a stack of parts in the order of the original's
//! `CcHeadComponent`.

use std::collections::BTreeMap;
use std::sync::Arc;

use tiny_skia::Pixmap;
use zapper_assets::swf_import::{Clip, ClipSymbol, DrawOp, Mark, Mat, Slot};
use zapper_core::{Figure, PartChoice};

use crate::draw::{ops_bounds, Palette};
use crate::layers::{draw_sections, Section};

/// Y of the feet when a character's own cannot be measured.
pub const DEFAULT_GROUND: f32 = 114.5;

/// Below this loudness a voice is between words.
const QUIET: f32 = 2.5;

/// Head parts from back to front. Pairs have a side each.
pub const HEAD_ORDER: &[&str] = &[
    "backhair",
    "faceshape",
    "mouth",
    "beard",
    "mustache",
    "hair",
    "ear",
    "eyeRight",
    "glassesRight",
    "eyebrowRight",
    "nose",
    "eyeLeft",
    "glassesLeft",
    "eyebrowLeft",
    "fronthair",
    "facedecoration",
];

/// Everything needed to draw one character doing one action.
#[derive(Clone, Debug, Default)]
pub struct CharacterAssets {
    pub rig: Option<Arc<Clip>>,
    /// Clothes and limbs, by the kind of slot they fill.
    pub body: BTreeMap<String, Arc<Clip>>,
    /// Head parts, back to front.
    pub head: Vec<HeadPart>,
    pub figure: Figure,
    /// Something worn on the head: a hat, glasses, a mask.
    pub wear: Option<Arc<Clip>>,
}

/// One drawing on the head.
#[derive(Clone, Debug)]
pub struct HeadPart {
    /// The design's name for the part: `eye`, `hair`, `facedecoration_2`.
    pub category: String,
    clip: Arc<Clip>,
    art: Art,
    place: Mat,
    colors: BTreeMap<String, String>,
    mouth: Mouth,
    /// Not affected by the placement in the design.
    pub fixed: bool,
}

/// How a drawing follows the voice.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mouth {
    /// Not at all: it is animated like everything else.
    Still,
    /// It has a drawing for every loudness.
    Loudness,
    /// It keeps moving, and closes in the breaks.
    Babble,
}

#[derive(Clone, Debug)]
enum Art {
    /// The file as a whole.
    Main,
    /// A drawing looked up by name.
    Symbol(usize),
    /// Like `Symbol`, with its pieces resized and turned.
    Placed(Vec<Vec<DrawOp>>),
}

/// When to draw a character.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    /// Frames since the action began.
    pub frame: usize,
    /// Repeat the action. Otherwise it holds its last frame.
    pub looped: bool,
    /// How loud they are speaking, from 0 to 100.
    pub loudness: f32,
}

pub(crate) fn translate(x: f32, y: f32) -> Mat {
    Mat { tx: x, ty: y, ..Mat::IDENTITY }
}

pub(crate) fn scale(x: f32, y: f32) -> Mat {
    Mat { a: x, d: y, ..Mat::IDENTITY }
}

pub(crate) fn rotate(degrees: f32) -> Mat {
    let (s, c) = degrees.to_radians().sin_cos();
    Mat { a: c, b: s, c: -s, d: c, ..Mat::IDENTITY }
}

impl HeadPart {
    /// The drawings that one part of a design puts on the head, with the place
    /// each takes in [`HEAD_ORDER`].
    pub fn from_part(
        category: &str,
        part: &PartChoice,
        clip: &Arc<Clip>,
        look_at_camera: bool,
    ) -> Vec<(usize, HeadPart)> {
        let kind = category.split('_').next().unwrap_or(category);
        let whole = translate(part.x, part.y)
            * rotate(part.rotation)
            * scale(part.scale_x, part.scale_y);
        let new = |slot: &str, art: Art, place: Mat| {
            let at = HEAD_ORDER.iter().position(|s| *s == slot)?;
            let part = HeadPart {
                category: category.to_string(),
                clip: clip.clone(),
                art,
                place,
                colors: part.colors.clone(),
                mouth: Mouth::Still,
                fixed: false,
            };
            Some((at, part))
        };
        let named = |name: &str| clip.exports.iter().position(|s| s.class_name == name);

        if matches!(kind, "eye" | "eyebrow" | "glasses") {
            let find = |name: &str| {
                let camera = look_at_camera.then(|| named(&format!("{name}_Cam"))).flatten();
                camera.or_else(|| named(name))
            };
            // Themes drawn from the side have one drawing for both, which the
            // design cannot move.
            let (left, right) = (find(&format!("{kind}Left")), find(&format!("{kind}Right")));
            if left.is_none() && right.is_none() {
                let art = find(kind).map_or(Art::Main, Art::Symbol);
                let mut only = new(&format!("{kind}Right"), art, Mat::IDENTITY);
                only.iter_mut().for_each(|(_, part)| part.fixed = true);
                return only.into_iter().collect();
            }
            let side = |symbol: Option<usize>, name: &str, apart: f32, turn: f32| {
                let art = turned(&clip.exports[symbol?], turn, part.scale_x, part.scale_y);
                new(&format!("{kind}{name}"), art, translate(part.x + apart, part.y))
            };
            return [
                side(right, "Right", -part.offset / 2.0, part.rotation),
                side(left, "Left", part.offset / 2.0, -part.rotation),
            ]
            .into_iter()
            .flatten()
            .collect();
        }
        let mut out: Vec<_> = new(kind, Art::Main, whole).into_iter().collect();
        if kind == "hair" {
            for name in ["backhair", "fronthair"] {
                out.extend(named(name).and_then(|s| new(name, Art::Symbol(s), whole)));
            }
        }
        out
    }

    /// Use this part as a mouth that opens with the voice.
    pub fn speaking(mut self) -> Self {
        self.mouth = Mouth::Loudness;
        self
    }

    /// Use this part as a mouth that only knows how to keep talking.
    pub fn babbling(mut self) -> Self {
        self.mouth = Mouth::Babble;
        self
    }

    fn ops(&self, pose: &Pose) -> &[DrawOp] {
        let pick = |n: usize| match self.mouth {
            Mouth::Loudness => (pose.loudness.max(0.0) as usize).min(n.saturating_sub(1)),
            Mouth::Babble if pose.loudness < QUIET => 0,
            _ => pose.frame % n.max(1),
        };
        match &self.art {
            Art::Main => {
                let n = self.clip.frames.len();
                let at = match self.clip.stop_frame {
                    Some(stop) if self.mouth == Mouth::Still => pose.frame.min(stop as usize).min(n - 1),
                    _ => pick(n),
                };
                self.clip.frames.get(at).map_or(&[], |f| &f.ops)
            }
            Art::Symbol(i) => symbol_ops(&self.clip.exports[*i], pose.frame),
            Art::Placed(frames) => frames.get(pick(frames.len())).map_or(&[], Vec::as_slice),
        }
    }
}

/// Resize and turn the pieces inside a drawing. Each stays where the artist put
/// it, but its own size and angle are replaced, not added to.
fn turned(symbol: &ClipSymbol, angle: f32, sx: f32, sy: f32) -> Art {
    let set = rotate(angle) * scale(sx, sy);
    let frames = symbol.frames.iter().map(|frame| {
        let mut ops = frame.ops.clone();
        for piece in &frame.pieces {
            let Some(undo) = piece.matrix.inverse() else {
                continue;
            };
            let change = translate(piece.matrix.tx, piece.matrix.ty) * set * undo;
            for op in &mut ops[piece.start..piece.end] {
                op.matrix = change * op.matrix;
            }
        }
        ops
    });
    Art::Placed(frames.collect())
}

fn symbol_ops(symbol: &ClipSymbol, frame: usize) -> &[DrawOp] {
    symbol.frames.get(frame % symbol.frames.len().max(1)).map_or(&[], |f| &f.ops)
}

/// Frame of an action's clip. Clips that stop themselves hold that frame.
fn action_frame(clip: &Clip, pose: &Pose) -> usize {
    let last = clip.frames.len().saturating_sub(1);
    match clip.stop_frame {
        Some(stop) => pose.frame.min(stop as usize).min(last),
        None if pose.looped => pose.frame % (last + 1),
        None => pose.frame.min(last),
    }
}

/// A drawing and which part of the design it came from.
struct Piece<'a> {
    category: &'a str,
    ops: &'a [DrawOp],
    clip: &'a Clip,
    place: Mat,
    alpha: f32,
    colors: Option<&'a BTreeMap<String, String>>,
}

impl CharacterAssets {
    /// Everything that is drawn, back to front, in the character's own space.
    fn pieces<'a>(&'a self, pose: &Pose) -> Vec<Piece<'a>> {
        let mut out = Vec::new();
        let Some(rig) = self.rig.as_deref() else {
            return out;
        };
        let Some(frame) = rig.frames.get(action_frame(rig, pose)) else {
            return out;
        };
        let size = scale(self.figure.body.0, self.figure.body.1);
        let mut from = 0;
        let mut own = |out: &mut Vec<Piece<'a>>, to: usize, next: usize| {
            if to > from {
                out.push(Piece {
                    category: "",
                    ops: &frame.ops[from..to],
                    clip: rig,
                    place: size,
                    alpha: 1.0,
                    colors: None,
                });
            }
            from = next;
        };
        for (i, op) in frame.ops.iter().enumerate() {
            if let Mark::Slot(slot) = &op.mark {
                own(&mut out, i, i + 1);
                self.fill(slot, size * op.matrix, op.alpha, pose, &mut out);
            }
        }
        own(&mut out, frame.ops.len(), frame.ops.len());
        out
    }

    fn fill<'a>(
        &'a self,
        slot: &Slot,
        place: Mat,
        alpha: f32,
        pose: &Pose,
        out: &mut Vec<Piece<'a>>,
    ) {
        let (head_x, head_y) = self.figure.head;
        if slot.kind == "theHead" {
            // The head's container; the design moves and sizes the head in it.
            let neck = slot.own.inverse().map_or(place, |undo| place * undo);
            let mut place = place;
            if self.figure.head != (1.0, 1.0) || self.figure.head_at != (0.0, 0.0) {
                let (dx, dy) = self.figure.head_at;
                place = neck * translate(dx, dy) * scale(head_x, head_y);
            }
            let first = out.len();
            out.extend(self.head.iter().map(|part| Piece {
                category: &part.category,
                ops: part.ops(pose),
                clip: &part.clip,
                place: place * part.place,
                alpha,
                colors: (!part.colors.is_empty()).then_some(&part.colors),
            }));
            if let Some(wear) = &self.wear {
                // The top of the drawn head, in the container's own units.
                let undo = neck.inverse().unwrap_or(Mat::IDENTITY);
                let top = out[first..]
                    .iter()
                    .filter_map(|p| ops_bounds(p.ops, undo * p.place))
                    .map(|b| b.1)
                    .reduce(f32::min)
                    .unwrap_or(0.0);
                out.extend(wear_pieces(wear, pose.frame, unscaled(neck), top, alpha));
            }
            return;
        }
        let Some((category, clip)) = self.body.get_key_value(&slot.kind) else {
            return;
        };
        let (ops, place) = match slot.kind.as_str() {
            "theUpper" | "theLower" => {
                let frame = clip.frames.get(action_frame(clip, pose));
                (frame.map_or(&[][..], |f| &f.ops), place)
            }
            "GoProp" => {
                let frame = pose.frame % clip.frames.len().max(1);
                (clip.frames.get(frame).map_or(&[][..], |f| &f.ops), unscaled(place))
            }
            kind => {
                let Some(symbol) = drawing(clip, &slot.drawing) else {
                    return;
                };
                // Hair on the back belongs to the head.
                let place = if kind == "GoHair" { place * scale(head_x, head_x) } else { place };
                (symbol_ops(symbol, pose.frame), place)
            }
        };
        // Clothes of the older themes are drawn with the hands, and show where
        // a hand would hold something.
        let held = self.body.get("GoProp").zip(hand(ops)).filter(|_| slot.kind == "theUpper");
        let whole = Piece { category, ops, clip, place, alpha, colors: None };
        let Some((prop, (at, spot))) = held else {
            out.push(whole);
            return;
        };
        let frame = pose.frame % prop.frames.len().max(1);
        out.push(Piece { ops: &ops[..at], ..whole });
        out.push(Piece {
            category: "GoProp",
            ops: prop.frames.get(frame).map_or(&[], |f| &f.ops),
            clip: prop,
            place: place * spot,
            alpha,
            colors: None,
        });
        out.push(Piece { category, ops: &ops[at..], clip, place, alpha, colors: None });
    }

    /// The box around one part of the design, or around everything.
    pub fn bounds(&self, pose: &Pose, category: Option<&str>) -> Option<(f32, f32, f32, f32)> {
        self.pieces(pose)
            .iter()
            .filter(|p| category.is_none_or(|c| c == p.category))
            .filter_map(|p| ops_bounds(p.ops, p.place))
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
    }

    /// The box around each part of the design, back to front.
    pub fn boxes(&self, pose: &Pose) -> Vec<(String, (f32, f32, f32, f32))> {
        let mut out: Vec<(String, _)> = Vec::new();
        for p in self.pieces(pose) {
            if !p.category.is_empty() && !out.iter().any(|(c, _)| c == p.category) {
                if let Some(b) = self.bounds(pose, Some(p.category)) {
                    out.push((p.category.to_string(), b));
                }
            }
        }
        for (name, _) in &mut out {
            match name.as_str() {
                "theUpper" => *name = "upper_body".into(),
                "theLower" => *name = "lower_body".into(),
                _ => {}
            }
        }
        out
    }

    /// Draw one part of the design alone, as large as it fits.
    pub fn part_picture(
        &self,
        category: &str,
        palette: &Palette,
        pose: &Pose,
        side: u32,
    ) -> Option<Pixmap> {
        let kind = match category {
            "upper_body" => "theUpper",
            "lower_body" => "theLower",
            other => other,
        };
        let mut pieces = self.pieces(pose);
        pieces.retain(|p| p.category == kind);
        let (x0, y0, x1, y1) = self.bounds(pose, Some(kind))?;
        let (w, h) = ((x1 - x0).max(0.5), (y1 - y0).max(0.5));
        let s = side as f32 * 0.68 / w.max(h);
        let middle = side as f32 * 0.5;
        let place = translate(middle, middle) * scale(s, s) * translate(-(x0 + x1) * 0.5, -(y0 + y1) * 0.5);
        let mut canvas = Pixmap::new(side, side)?;
        draw_pieces(&mut canvas, &pieces, palette, place, 1.0);
        Some(canvas)
    }

    /// Where the head sits, without the design's own move and size.
    pub fn neck(&self, pose: &Pose) -> Option<Mat> {
        let rig = self.rig.as_deref()?;
        let ops = &rig.frames.get(action_frame(rig, pose))?.ops;
        ops.iter().find_map(|op| match &op.mark {
            Mark::Slot(slot) if slot.kind == "theHead" => {
                let size = scale(self.figure.body.0, self.figure.body.1);
                Some(size * op.matrix * slot.own.inverse().unwrap_or(Mat::IDENTITY))
            }
            _ => None,
        })
    }
}

/// A worn prop, the way the original put it on: in the head's container, at
/// one size whatever the head's size (`at` has no scale), with its part named
/// `theTop` moved to `top`, the top of the head in the container's units.
fn wear_pieces(wear: &Clip, frame: usize, at: Mat, top: f32, alpha: f32) -> Vec<Piece<'_>> {
    let i = frame % wear.frames.len().max(1);
    let Some(ops) = wear.frames.get(i).map(|f| f.ops.as_slice()) else {
        return Vec::new();
    };
    let lift = wear_lift(wear, i, top);
    ops.chunk_by(|a, b| a.wear_top == b.wear_top)
        .map(|run| Piece {
            category: "GoWear",
            ops: run,
            clip: wear,
            place: if run[0].wear_top { at * lift } else { at },
            alpha,
            colors: None,
        })
        .collect()
}

/// How far the drawing named `theTop` in frame `i` of a worn prop moves, so
/// that its own `y` is `top`. It sits in the part named `theWear`.
pub(crate) fn wear_lift(wear: &Clip, i: usize, top: f32) -> Mat {
    let nodes = wear.nodes.get(i);
    let node = |name: &str| nodes.and_then(|n| n.get(name)).map(|n| n.matrix);
    let Some(the_top) = node("theTop") else {
        return Mat::IDENTITY;
    };
    let parent = node("theWear").unwrap_or(Mat::IDENTITY);
    let own = parent.inverse().map_or(the_top, |undo| undo * the_top);
    let dy = top - own.ty;
    translate(parent.c * dy, parent.d * dy)
}

/// Where a hand in a drawing holds something, and after how many steps it is
/// drawn there. Never inside a mask or a layer, which must stay in one piece.
fn hand(ops: &[DrawOp]) -> Option<(usize, Mat)> {
    let mut depth = 0;
    let mut found = None;
    for (i, op) in ops.iter().enumerate() {
        match &op.mark {
            Mark::MaskBegin | Mark::LayerBegin(_) | Mark::FillsBegin => depth += 1,
            Mark::MaskEnd | Mark::LayerEnd | Mark::FillsEnd => depth -= 1,
            Mark::Slot(slot) if slot.kind == "theProp" && found.is_none() => found = Some(op.matrix),
            _ => {}
        }
        if depth == 0 {
            if let Some(spot) = found {
                return Some((i + 1, spot));
            }
        }
    }
    None
}

/// The same place and angle without the size. Hands hold things in the size
/// they were drawn.
fn unscaled(m: Mat) -> Mat {
    let (x, y) = (m.a.hypot(m.b).max(1e-4), m.c.hypot(m.d).max(1e-4));
    Mat { a: m.a / x, b: m.b / x, c: m.c / y, d: m.d / y, ..m }
}

/// A drawing from a set of limbs or clothes. Sets may have one for everything.
/// A hand the set lacks is shown as another of its hands, as the original kept
/// the one it showed before.
fn drawing<'a>(clip: &'a Clip, name: &str) -> Option<&'a ClipSymbol> {
    let half = ["_lower", "_upper"].into_iter().find(|h| name.ends_with(h));
    clip.export(name).or_else(|| clip.export("default")).or_else(|| {
        let hand = |s: &&ClipSymbol| {
            s.class_name.starts_with("hand")
                && half.map_or(!s.class_name.contains("er"), |h| s.class_name.ends_with(h))
        };
        clip.exports.iter().filter(hand).min_by_key(|s| &s.class_name)
    })
}

/// Character-local → stage transform for one actor.
pub fn actor_transform(x: f32, y: f32, scale_factor: f32, flip: bool, ground: f32) -> Mat {
    let s = if scale_factor <= 0.0 { 1.0 } else { scale_factor };
    let mirror = if flip { -s } else { s };
    translate(x, y) * scale(mirror, s) * translate(0.0, -ground)
}

/// Y of the feet, measured from the start of the action.
pub fn character_ground(assets: &CharacterAssets) -> f32 {
    let pose = Pose::default();
    ["theLower", "GoFeet", "GoLower"]
        .iter()
        .filter_map(|kind| Some(assets.bounds(&pose, Some(kind))?.3))
        .filter(|bottom| bottom.is_finite() && *bottom > 0.0)
        .reduce(f32::max)
        .unwrap_or(DEFAULT_GROUND)
}

/// Bounds of the assembled character in its own space.
pub fn character_bounds(
    assets: &CharacterAssets,
    pose: &Pose,
) -> Option<(f32, f32, f32, f32)> {
    assets.bounds(pose, None)
}

/// Draw an assembled character. `xform` maps the character's own space to
/// canvas pixels, usually with [`actor_transform`].
pub fn render_character(
    canvas: &mut Pixmap,
    assets: &CharacterAssets,
    palette: &Palette,
    xform: Mat,
    pose: &Pose,
    alpha: f32,
) {
    draw_pieces(canvas, &assets.pieces(pose), palette, xform, alpha);
}

fn draw_pieces(canvas: &mut Pixmap, pieces: &[Piece], palette: &Palette, xform: Mat, alpha: f32) {
    let own: Vec<Option<Palette>> = pieces
        .iter()
        .map(|p| Some(palette.clone().with_colors(p.colors?)))
        .collect();
    let sections: Vec<Section> = pieces
        .iter()
        .zip(&own)
        .map(|(p, own)| Section {
            alpha: p.alpha,
            palette: own.as_ref(),
            ..Section::new(p.ops, &p.clip.images, xform * p.place)
        })
        .collect();
    draw_sections(canvas, &sections, alpha, palette);
}

/// Measure a clip's transformed bounds.
pub fn clip_bounds(clip: &Clip, xform: Mat) -> Option<(f32, f32, f32, f32)> {
    ops_bounds(&clip.frames.first()?.ops, xform)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zapper_assets::swf_import::{ClipFrame, Piece as Placed};

    fn symbol(name: &str, matrix: Mat) -> ClipSymbol {
        let mut op: DrawOp = serde_json::from_str(
            r#"{"path":[{"Move":[-1,-1]},{"Line":[1,-1]},{"Line":[1,1]},"Close"],
                "matrix":{"a":1,"b":0,"c":0,"d":1,"tx":0,"ty":0},
                "fill":{"Solid":[0,0,0,255]},"stroke":null,"role":null,"alpha":1}"#,
        )
        .unwrap();
        op.matrix = matrix;
        let pieces = vec![Placed { start: 0, end: 1, matrix, depth: 1 }];
        ClipSymbol {
            class_name: name.into(),
            frame_count: 1,
            frames: vec![ClipFrame { ops: vec![op], pieces }],
            ..Default::default()
        }
    }

    /// The design sets the size of each eye. Multiplying it with the artist's
    /// own size made nearly every eye of the newer themes too small.
    #[test]
    fn eye_size_replaces_the_drawn_size() {
        let drawn = translate(5.0, -30.0) * scale(0.8, 0.8);
        let clip = Arc::new(Clip {
            frames: vec![ClipFrame::default()],
            exports: vec![
                symbol("eyeLeft", drawn),
                symbol("eyeRight", drawn),
                symbol("eyeLeft_Cam", translate(9.0, 0.0)),
            ],
            ..Default::default()
        });
        let part = PartChoice { scale_x: 1.5, scale_y: 2.0, x: 1.0, offset: 4.0, ..Default::default() };
        let parts = HeadPart::from_part("eye", &part, &clip, false);
        assert_eq!(parts.len(), 2);
        let (at, left) = &parts[1];
        assert_eq!(HEAD_ORDER[*at], "eyeLeft");
        let b = ops_bounds(left.ops(&Pose::default()), left.place).unwrap();
        assert_eq!(b, (6.5, -32.0, 9.5, -28.0), "1 + 2 + 5, and 1.5 by 2 around it");

        let camera = HeadPart::from_part("eye", &part, &clip, true);
        let b = ops_bounds(camera[1].1.ops(&Pose::default()), camera[1].1.place).unwrap();
        assert_eq!((b.0 + b.2) / 2.0, 12.0, "the other drawing is used");
    }
}
