//! Character assembly: skeleton articulation + modular CC parts.
//!
//! Comedy World style characters are assembled from independent SWFs:
//!
//! * `skeleton/<shape>/<action>.swf` — invisible articulation nodes
//!   (`theLower`, `theUpper`, `theHead`, `theChar`).
//! * `upper_body/<id>/<action>.swf`, `lower_body/<id>/<action>.swf` — body art.
//! * Head components (`faceshape`, `mouth`, `hair`, `ear`, `eye`, `eyebrow`,
//!   `nose`, ...) — art authored in head-local space.
//!
//! The head components are layered in the same order the original
//! `CcHeadComponent` used.

use std::collections::BTreeMap;
use std::sync::Arc;

use tiny_skia::Pixmap;
use zapper_assets::swf_import::{Clip, Mat};

use crate::draw::{self, draw_clip, draw_clip_inner, draw_symbol, draw_symbol_inner, ops_bounds, Palette};

/// Local Y of the character's feet in assembled character space.
///
/// Comedy World art is authored around the hip; the default lower body ends at
/// `+114.5`. Bodyshapes can differ, so callers can measure with
/// [`character_ground`].
pub const DEFAULT_GROUND: f32 = 114.5;

/// Head component draw order, matching `CcLibConstant.GET_COMPONENT_ORDER_IN_HEAD`.
pub const HEAD_ORDER: &[(&str, Option<&str>)] = &[
    ("backhair", None),
    ("faceshape", None),
    ("mouth", None),
    ("beard", None),
    ("mustache", None),
    ("hair", None),
    ("ear", None),
    ("eye", Some("eyeRight")),
    ("glasses", Some("glassesRight")),
    ("eyebrow", Some("eyebrowRight")),
    ("nose", None),
    ("eyeLeft", Some("eyeLeft")),
    ("glassesLeft", Some("glassesLeft")),
    ("eyebrowLeft", Some("eyebrowLeft")),
    ("fronthair", None),
    ("facedecoration", None),
];

/// Loaded clips needed to draw one character pose.
#[derive(Clone, Debug, Default)]
pub struct CharacterAssets {
    /// Skeleton clip for the current action (`stand.swf`, `walk.swf`, ...).
    pub skeleton: Option<Arc<Clip>>,
    /// Body and head component clips keyed by component category.
    pub parts: BTreeMap<String, Arc<Clip>>,
    /// Per-component offsets/scales/rotation from a legacy `cc_char` file.
    pub part_xforms: BTreeMap<String, Mat>,
    /// Pair-component separation (`cc_char` `offset`) keyed by category.
    pub part_offsets: BTreeMap<String, f32>,
    /// Frame the action clip stops on, from its ActionScript frame script.
    pub action_stop: Option<u32>,
}

impl CharacterAssets {
    pub fn insert(&mut self, category: impl Into<String>, clip: Arc<Clip>) {
        self.parts.insert(category.into(), clip);
    }

    pub fn get(&self, category: &str) -> Option<&Clip> {
        self.parts.get(category).map(|c| c.as_ref())
    }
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

fn rotate_rad(rad: f32) -> Mat {
    let (s, c) = rad.sin_cos();
    Mat {
        a: c,
        b: s,
        c: -s,
        d: c,
        ..Mat::IDENTITY
    }
}

/// Character-local → stage transform for one actor.
pub fn actor_transform(x: f32, y: f32, scale_factor: f32, flip: bool, ground: f32) -> Mat {
    let s = if scale_factor <= 0.0 { 1.0 } else { scale_factor };
    let mut m = translate(x, y) * scale(s, s) * translate(0.0, -ground);
    if flip {
        m = m * scale(-1.0, 1.0);
    }
    m
}

/// Measure the feet position from the lower body's first frame.
pub fn character_ground(assets: &CharacterAssets) -> f32 {
    let Some(skeleton) = assets.skeleton.as_deref() else {
        return DEFAULT_GROUND;
    };
    let nodes = skeleton.nodes.first();
    let lower = nodes
        .and_then(|n| n.get("theLower"))
        .map(|n| n.matrix)
        .unwrap_or(Mat::IDENTITY);
    if let Some(clip) = assets.get("lower_body") {
        let mut bounds = ops_bounds(&clip.frames[0].ops, lower);
        if let Some(sym) = clip
            .exports
            .iter()
            .find(|s| s.class_name.contains("theLower") && !s.frames.is_empty())
        {
            if let Some(b) = ops_bounds(&sym.frames[0].ops, lower) {
                bounds = Some(match bounds {
                    Some((x0, y0, x1, y1)) => (x0.min(b.0), y0.min(b.1), x1.max(b.2), y1.max(b.3)),
                    None => b,
                });
            }
        }
        if let Some((_, _, _, bottom)) = bounds {
            if bottom.is_finite() && bottom > 0.0 {
                return bottom;
            }
        }
    }
    DEFAULT_GROUND
}

/// Pair components (`eye`, `eyebrow`, `glasses`) are one clip with two
/// exported halves. `cc_char` scales each half's content around its own origin
/// and separates them with `offset`; treat their `*Left` slots specially.
fn pair_base(category: &str) -> Option<(&str, bool)> {
    let base = category.strip_suffix("Left").unwrap_or(category);
    matches!(base, "eye" | "eyebrow" | "glasses").then_some((base, base != category))
}

/// Root placement and per-op inner transform for a head component.
fn part_placement(assets: &CharacterAssets, category: &str) -> (Mat, Mat) {
    if let Some((base, is_left)) = pair_base(category) {
        let m = part_xform(assets, base);
        let offset = assets.part_offsets.get(base).copied().unwrap_or(0.0);
        let dx = if is_left { offset / 2.0 } else { -offset / 2.0 };
        let sx = (m.a * m.a + m.b * m.b).sqrt();
        let sy = (m.c * m.c + m.d * m.d).sqrt();
        let angle = m.b.atan2(m.a);
        let inner = rotate_rad(if is_left { -angle } else { angle }) * scale(sx, sy);
        (translate(m.tx + dx, m.ty), inner)
    } else {
        (part_xform(assets, category), Mat::IDENTITY)
    }
}

fn part_xform(assets: &CharacterAssets, category: &str) -> Mat {
    assets
        .part_xforms
        .get(category)
        .copied()
        .unwrap_or(Mat::IDENTITY)
}

fn skeleton_node(assets: &CharacterAssets, frame: usize, name: &str) -> Mat {    let Some(skeleton) = assets.skeleton.as_deref() else {
        return Mat::IDENTITY;
    };
    // Articulated actions (walk/run/dance) keep the root timeline at one
    // frame and animate the exported `theChar` symbol instead. Prefer that
    // symbol's node timeline, then fall back to the root timeline.
    if let Some(sym) = skeleton
        .exports
        .iter()
        .find(|s| s.class_name.contains("theChar") && !s.nodes.is_empty())
    {
        if let Some(nodes) = sym.nodes.get(frame % sym.nodes.len()) {
            if let Some(n) = nodes.get(name) {
                return n.matrix;
            }
        }
    }
    skeleton
        .nodes
        .get(frame.min(skeleton.nodes.len().saturating_sub(1)))
        .and_then(|n| n.get(name))
        .map(|n| n.matrix)
        .unwrap_or(Mat::IDENTITY)
}

/// Draw a fully assembled character into `canvas`.
///
/// `stage_xform` maps character-local space (hip at the origin, feet at
/// `+ground`) to canvas pixels — usually from [`actor_transform`].
pub fn render_character(
    canvas: &mut Pixmap,
    assets: &CharacterAssets,
    palette: &Palette,
    stage_xform: Mat,
    frame: usize,
    head_frame: usize,
    alpha: f32,
) {
    if let Some(skeleton) = assets.skeleton.as_deref() {
        let f = frame.min(skeleton.frames.len().saturating_sub(1));
        draw_clip(canvas, skeleton, f, stage_xform, alpha, palette);
    }

    let lower = skeleton_node(assets, frame, "theLower");
    let upper = skeleton_node(assets, frame, "theUpper");
    let head = skeleton_node(assets, frame, "theHead");

    // Lower body sits behind the upper body in the skeleton display list.
    if let Some(clip) = assets.get("lower_body") {
        let mut lower_pal = palette.clone();
        if let Some(&color) = palette.roles.get("ccLowerMain") {
            lower_pal.roles.insert("shaderObj".into(), color);
        }
        let lower_xform = stage_xform * lower * part_xform(assets, "lower_body");
        if !draw_body_symbol(
            canvas,
            clip,
            "theLower",
            frame,
            lower_xform,
            alpha,
            &lower_pal,
        ) {
            draw_clip(canvas, clip, frame, lower_xform, alpha, &lower_pal);
        }
    }
    if let Some(clip) = assets.get("upper_body") {
        let mut upper_pal = palette.clone();
        // The silhouette mask is the shirt body; authored detail fills
        // (`#336699`) sit on top, so paint it with the main garment color.
        if let Some(&color) = palette.roles.get("ccUpperMain") {
            upper_pal.roles.insert("shaderObj".into(), color);
        }
        let upper_xform = stage_xform * upper * part_xform(assets, "upper_body");
        if !draw_body_symbol(
            canvas,
            clip,
            "theUpper",
            frame,
            upper_xform,
            alpha,
            &upper_pal,
        ) {
            draw_clip(canvas, clip, frame, upper_xform, alpha, &upper_pal);
        }
    }

    // Invisible head anchor groups everything in head-local space.
    let head_xform = stage_xform * head;
    for (category, export) in HEAD_ORDER {
        let Some(clip) = part_clip(assets, category) else {
            continue;
        };
        let (offset, inner) = part_placement(assets, category);
        let mut xform = head_xform * offset;
        // Facial parts that wrap an animated exported clip (mouths, eyes)
        // must play that clip; the flattened root is only frame 0. Use the
        // root placement recorded by the importer to keep the authored
        // offset/scale.
        let root = clip.root_symbol();
        let chosen: Option<&str> = match *export {
            Some(name) => Some(name),
            None => root.map(|s| s.class_name.as_str()),
        };
        if let (Some(name), Some(sym)) = (chosen, root) {
            if name == sym.class_name.as_str() {
                if let Some(t) = sym.root_xform {
                    xform = xform * t;
                }
            }
        }
        if let Some(name) = chosen {
            if draw_symbol_inner(canvas, clip, name, head_frame, xform, inner, alpha, palette) {
                continue;
            }
        }
        // Fall back to the clip's flattened main timeline.
        if !clip.frames.is_empty() {
            draw_clip_inner(canvas, clip, head_frame, xform, inner, alpha, palette);
        }
    }

    // Some themes carry extra face decorations as numbered categories.
    for (category, clip) in &assets.parts {
        if let Some(rest) = category.strip_prefix("facedecoration_") {
            if !rest.is_empty() {
                let xform = head_xform * part_xform(assets, category);
                draw_clip(canvas, clip, head_frame, xform, alpha, palette);
            }
        }
    }
}

/// Resolve a head-order slot to its clip. Paired components (`eye`,
/// `eyebrow`, `glasses`) live in one clip whose exports hold both halves;
/// the `*Left` slots reuse that clip.
fn part_clip<'a>(assets: &'a CharacterAssets, category: &str) -> Option<&'a Clip> {
    assets.get(category).or_else(|| {
        category
            .strip_suffix("Left")
            .and_then(|base| assets.get(base))
    })
}

/// Body art is authored inside an exported symbol (`walk_fla.theLower_1`);
/// the main timeline only holds the registration node.
fn draw_body_symbol(
    canvas: &mut Pixmap,
    clip: &Clip,
    needle: &str,
    frame: usize,
    xform: Mat,
    alpha: f32,
    palette: &Palette,
) -> bool {
    let Some(sym) = clip
        .exports
        .iter()
        .find(|s| s.class_name.contains(needle) && !s.frames.is_empty())
    else {
        return false;
    };
    draw_symbol(canvas, clip, &sym.class_name, frame, xform, alpha, palette)
}

/// Draw just the head (useful for the Character Creator preview).
pub fn render_head(
    canvas: &mut Pixmap,
    assets: &CharacterAssets,
    palette: &Palette,
    xform: Mat,
    frame: usize,
    alpha: f32,
) {
    for (category, export) in HEAD_ORDER {
        let Some(clip) = part_clip(assets, category) else {
            continue;
        };
        let (offset, inner) = part_placement(assets, category);
        let mut xform = xform * offset;
        let root = clip.root_symbol();
        let export = export.or_else(|| root.map(|s| s.class_name.as_str()));
        if let Some(t) = root.and_then(|s| s.root_xform) {
            if export == root.map(|s| s.class_name.as_str()) {
                xform = xform * t;
            }
        }
        if let Some(export) = export {
            if draw_symbol_inner(canvas, clip, export, frame, xform, inner, alpha, palette) {
                continue;
            }
        }
        if !clip.frames.is_empty() {
            draw_clip_inner(canvas, clip, frame, xform, inner, alpha, palette);
        }
    }
}

/// Bounds of the assembled character in character-local space.
pub fn character_bounds(assets: &CharacterAssets, frame: usize) -> Option<(f32, f32, f32, f32)> {
    let mut out: Option<(f32, f32, f32, f32)> = None;
    let mut merge = |b: (f32, f32, f32, f32)| {
        out = Some(match out {
            None => b,
            Some(o) => (o.0.min(b.0), o.1.min(b.1), o.2.max(b.2), o.3.max(b.3)),
        });
    };
    if let Some(clip) = assets.get("lower_body") {
        if let Some(b) = ops_bounds(&clip.frames[0].ops, skeleton_node(assets, frame, "theLower")) {
            merge(b);
        }
    }
    if let Some(clip) = assets.get("upper_body") {
        if let Some(b) = ops_bounds(&clip.frames[0].ops, skeleton_node(assets, frame, "theUpper")) {
            merge(b);
        }
    }
    let head = skeleton_node(assets, frame, "theHead");
    for (category, export) in HEAD_ORDER {
        let Some(clip) = part_clip(assets, category) else {
            continue;
        };
        let (offset, inner) = part_placement(assets, category);
        let xform = head * offset;
        let mut b = None;
        if let Some(export) = export {
            if let Some(symbol) = clip.export(export) {
                if let Some(f) = symbol.frames.first() {
                    b = draw::ops_bounds_inner(&f.ops, xform, inner);
                }
            }
        }
        if b.is_none() {
            b = draw::ops_bounds_inner(&clip.frames[0].ops, xform, inner);
        }
        if let Some(b) = b {
            merge(b);
        }
    }
    out
}

/// Measure a clip's transformed bounds.
pub fn clip_bounds(clip: &Clip, xform: Mat) -> Option<(f32, f32, f32, f32)> {
    ops_bounds(&clip.frames.first()?.ops, xform)
}

pub use draw::{compose, to_transform};
