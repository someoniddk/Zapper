//! SWF → Clip importer.
//!
//! This is the only place in Zapper that understands the legacy SWF format.
//! It converts Flash vector art into Zapper's own flat display-list format
//! ([`Clip`]), which the renderer and animation engine consume. Nothing in the
//! runtime executes Flash content: no ActionScript, no bytecode, no player
//! semantics beyond the timeline bookkeeping needed to resolve frames.
//!
//! Coordinate contract
//! -------------------
//! * Every [`DrawOp`] stores its path **in the defining shape's local space**
//!   (pixels, y-down) and the **full placement transform** on `matrix`.
//! * Gradient / bitmap fill matrices stay in the same shape-local space; the
//!   renderer must apply `op.matrix` to path points *and* gradient coordinates.
//! * Stroke widths are stored in shape-local units; the renderer multiplies by
//!   `op.matrix.scale_factor()`.
//! * Per-op `alpha` is the cumulative alpha multiplier from all enclosing
//!   placements; color alpha channels keep their authored values.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use swf::{FillStyle, ShapeRecord, Tag};

use crate::decrypt::decrypt_asset_owned;

pub const TWIPS_PER_PX: f32 = 20.0;

// ---------------------------------------------------------------------------
// Clip data model
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Clip {
    pub id: String,
    pub frame_rate: f32,
    pub frame_count: u32,
    /// Stage bounds in px [x_min, y_min, x_max, y_max].
    pub bounds: [f32; 4],
    pub frames: Vec<ClipFrame>,
    pub labels: BTreeMap<String, u32>,
    /// Named display-list nodes ("theUpper", "theHead", ...) per frame.
    pub nodes: Vec<BTreeMap<String, ClipNode>>,
    /// Exported symbols (`SymbolClass`), e.g. `eyeLeft` / `eyeRight`.
    ///
    /// CC facial components do not place their art on the SWF main timeline;
    /// the original loader instantiated these exported classes instead. Each
    /// entry carries the symbol's own timelines so the compositor can render
    /// blink and talk cycles without executing Flash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exports: Vec<ClipSymbol>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<u16, BitmapImage>,
    /// Last frame held by an ActionScript `stop()` frame script, if the clip
    /// declares one. One-shot character actions (sad, cry, taunt) end with
    /// `stop`; looping actions (walk, excited) do not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_frame: Option<u32>,
    /// Alternate artwork for a character facing the other way.
    ///
    /// Characters whose design is not symmetrical (Ben 10's watch, Star Trek
    /// badges) ship a second drawing, `theCharFlip`. Exactly one of the two is
    /// ever visible, so it is kept out of `frames`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flipped: Option<Box<FlippedArt>>,
}

/// See [`Clip::flipped`].
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct FlippedArt {
    pub frames: Vec<ClipFrame>,
    pub nodes: Vec<BTreeMap<String, ClipNode>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ClipSymbol {
    pub class_name: String,
    pub character_id: u16,
    pub frame_count: u32,
    pub frames: Vec<ClipFrame>,
    pub nodes: Vec<BTreeMap<String, ClipNode>>,
    /// Placement of this symbol on the SWF's main timeline, when it is
    /// instantiated there directly (mouth/face components are wrappers around
    /// an animated exported clip). `None` when the symbol is library-only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_xform: Option<Mat>,
}

impl Clip {
    pub fn export(&self, class_name: &str) -> Option<&ClipSymbol> {
        self.exports.iter().find(|e| e.class_name == class_name)
    }

    /// The exported symbol placed directly on the main timeline, if any.
    ///
    /// Facial component SWFs (`mouth/201/cry.swf`) wrap their animated
    /// timeline in an exported class and instantiate it from the root. The
    /// flattened root only exposes frame 0, so the renderer plays the export
    /// through this placement instead.
    pub fn root_symbol(&self) -> Option<&ClipSymbol> {
        self.exports.iter().find(|e| e.root_xform.is_some())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ClipFrame {
    pub ops: Vec<DrawOp>,
    /// For eyes, eyebrows and glasses: which entries each piece directly
    /// inside the symbol drew, and how it was placed. A character design
    /// resizes and turns these pieces. For art that is drawn as a whole: the
    /// separate drawings on its main timeline, which can be moved in backdrops.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Piece>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Piece {
    pub start: usize,
    pub end: usize,
    pub matrix: Mat,
    /// Its place in the pile, the same in every frame.
    #[serde(default)]
    pub depth: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipNode {
    pub matrix: Mat,
    pub character_id: u16,
}

/// 2×3 affine matrix: `[a c tx; b d ty]`, same layout as the SWF spec.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct Mat {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Mat {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        )
    }

    /// The matrix that undoes this one, or `None` if it flattens everything.
    pub fn inverse(&self) -> Option<Self> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-9 {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Self {
            a,
            b,
            c,
            d,
            tx: -(a * self.tx + c * self.ty),
            ty: -(b * self.tx + d * self.ty),
        })
    }

    /// Uniform scale factor implied by the matrix (sqrt of |det|).
    pub fn scale_factor(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }
}

impl std::ops::Mul for Mat {
    type Output = Mat;
    /// parent * child
    fn mul(self, rhs: Self) -> Self {
        Mat {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            tx: self.a * rhs.tx + self.c * rhs.ty + self.tx,
            ty: self.b * rhs.tx + self.d * rhs.ty + self.ty,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PathSeg {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Close,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Fill {
    Solid([u8; 4]),
    Gradient(GradientFill),
    Bitmap {
        image_id: u16,
        /// Bitmap space → shape-local space (see module docs).
        matrix: Mat,
        /// Tile the picture instead of stretching its edge pixels outwards.
        repeat: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GradientFill {
    pub radial: bool,
    /// `(ratio 0..1, rgba)` stops, sorted by ratio.
    pub stops: Vec<(f32, [u8; 4])>,
    /// Gradient space → shape-local space (see module docs).
    pub matrix: Mat,
    pub focal: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stroke {
    pub color: [u8; 4],
    /// Width in shape-local units; scale with `op.matrix` when rendering.
    pub width: f32,
    pub cap_round: bool,
    pub join_round: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DrawOp {
    /// Path in the defining shape's local space (px, y-down).
    ///
    /// Shared: the same artwork is placed on many frames, so frames only copy
    /// a pointer rather than every point.
    pub path: Arc<Vec<PathSeg>>,
    /// Full placement transform, shape-local → stage space.
    pub matrix: Mat,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
    /// Semantic color slot ("ccHairMajor", ...) from a `theColor_*` placement.
    pub role: Option<String>,
    /// Cumulative alpha multiplier from enclosing placements.
    pub alpha: f32,
    /// Part of a ready-made character's built-in head, which a separate facial
    /// expression clip replaces.
    #[serde(default)]
    pub default_head: bool,
    /// Part of the drawing named `theTop` in a headgear prop. The original
    /// moved it to the top of the wearer's head.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wear_top: bool,
    /// What this entry does. Most draw their path; the others group the
    /// entries between them.
    #[serde(default)]
    pub mark: Mark,
}

/// The job of one [`DrawOp`]. Groups are always balanced within a list:
///
/// * `MaskBegin` _shapes_ `MaskApply` _art_ `MaskEnd`: the art only shows
///   inside the shapes, which are not drawn themselves.
/// * `LayerBegin` _art_ `LayerEnd`: the art is drawn on its own first, then
///   given the layer's effects.
/// * `FillsBegin` _fills_ `FillsEnd`: areas that share edges, like pieces of a
///   jigsaw. Nothing behind them may shine through where they meet.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub enum Mark {
    #[default]
    Draw,
    MaskBegin,
    MaskApply,
    MaskEnd,
    LayerBegin(Arc<LayerStyle>),
    LayerEnd,
    FillsBegin,
    FillsEnd,
    /// Only in character rigs: a place for art from another file.
    Slot(Arc<Slot>),
}

/// The role of flat colours that stand for a character's own colours, such as
/// the skin and the parts of a shirt. Every other colour is kept.
pub const KEYED: &str = "keyed";

/// A place in a character's action that one of their body parts fills.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct Slot {
    /// `theUpper`, `theLower` and `theHead`, or the kind of part that fills it
    /// in the newer themes: `GoUpper`, `GoHands` and so on.
    pub kind: String,
    /// Name of the drawing within that part, such as `hand_04`.
    pub drawing: String,
    /// For the head: its own placement, which the design replaces.
    pub own: Mat,
}

/// Effects given to a group of art as a whole.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct LayerStyle {
    pub filters: Vec<LayerFilter>,
    pub blend: LayerBlend,
}

/// Sizes are in pixels at the art's own scale.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum LayerFilter {
    Blur {
        x: f32,
        y: f32,
        passes: u8,
    },
    /// Glows and drop shadows. The bold outline around the Cartoon Classics
    /// characters is a small, strong black glow.
    Glow {
        color: [u8; 4],
        x: f32,
        y: f32,
        passes: u8,
        strength: f32,
        offset: (f32, f32),
        inner: bool,
        knockout: bool,
        hide_art: bool,
    },
    /// Rows of five for red, green, blue and alpha, as in Flash.
    Colors(Vec<f32>),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum LayerBlend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Lighten,
    Darken,
    Difference,
    Add,
    Overlay,
    HardLight,
}

impl DrawOp {
    pub fn is_empty(&self) -> bool {
        self.mark == Mark::Draw && self.path.len() < 2
    }

    fn marker(mark: Mark) -> Self {
        Self {
            path: Arc::default(),
            matrix: Mat::IDENTITY,
            fill: None,
            stroke: None,
            role: None,
            alpha: 1.0,
            default_head: false,
            wear_top: false,
            mark,
        }
    }
}

/// The entry that closes the group opened at `start`, and for masks the entry
/// where the masked art begins.
pub fn group_end(ops: &[DrawOp], start: usize) -> (usize, usize) {
    let mut depth = 0;
    let mut apply = start;
    for (i, op) in ops.iter().enumerate().skip(start) {
        match op.mark {
            Mark::MaskBegin | Mark::LayerBegin(_) | Mark::FillsBegin => depth += 1,
            Mark::MaskApply if depth == 1 => apply = i,
            Mark::MaskEnd | Mark::LayerEnd | Mark::FillsEnd => {
                depth -= 1;
                if depth == 0 {
                    return (apply, i);
                }
            }
            _ => {}
        }
    }
    (apply, ops.len())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BitmapImage {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA, the form both SWF files and the renderer use.
    pub rgba: Vec<u8>,
}

// ---------------------------------------------------------------------------
// Color transform (rgb multiply/add, composed down the display tree)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Cx {
    mul: [f32; 3],
    add: [f32; 3],
}

impl Cx {
    const IDENTITY: Self = Self {
        mul: [1.0, 1.0, 1.0],
        add: [0.0, 0.0, 0.0],
    };

    fn from_swf(ct: &swf::ColorTransform) -> Self {
        Cx {
            mul: [
                ct.r_multiply.to_f32(),
                ct.g_multiply.to_f32(),
                ct.b_multiply.to_f32(),
            ],
            add: [
                ct.r_add as f32 / 255.0,
                ct.g_add as f32 / 255.0,
                ct.b_add as f32 / 255.0,
            ],
        }
    }

    fn is_identity(&self) -> bool {
        self.mul == [1.0; 3] && self.add == [0.0; 3]
    }

    fn apply(&self, c: [u8; 4]) -> [u8; 4] {
        [
            (c[0] as f32 * self.mul[0] + self.add[0] * 255.0).round().clamp(0.0, 255.0) as u8,
            (c[1] as f32 * self.mul[1] + self.add[1] * 255.0).round().clamp(0.0, 255.0) as u8,
            (c[2] as f32 * self.mul[2] + self.add[2] * 255.0).round().clamp(0.0, 255.0) as u8,
            c[3],
        ]
    }
}

fn apply_cx_to_fill(fill: &mut Option<Fill>, cx: &Cx) {
    let Some(f) = fill else { return };
    if cx.is_identity() {
        return;
    }
    match f {
        Fill::Solid(c) => *c = cx.apply(*c),
        Fill::Gradient(g) => {
            for (_, c) in g.stops.iter_mut() {
                *c = cx.apply(*c);
            }
        }
        Fill::Bitmap { .. } => {}
    }
}

fn apply_cx_to_stroke(stroke: &mut Option<Stroke>, cx: &Cx) {
    if let (Some(s), false) = (stroke, cx.is_identity()) {
        s.color = cx.apply(s.color);
    }
}

fn apply_cx_to_draw_op(op: &mut DrawOp, cx: &Cx) {
    if cx.is_identity() {
        return;
    }
    apply_cx_to_fill(&mut op.fill, cx);
    apply_cx_to_stroke(&mut op.stroke, cx);
}

// ---------------------------------------------------------------------------
// Shape building
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StyleTarget {
    Fill1(u32),
    Line(u32),
}

/// One point of an edge run. `ctrl` marks a quadratic control point; the
/// following point is its anchor.
#[derive(Clone, Copy, Debug)]
struct EdgePoint {
    x: f32,
    y: f32,
    ctrl: bool,
}

/// A continuous run of edges in a shape. Fill runs are directed: the winding
/// determines which side is filled.
#[derive(Clone, Debug, Default)]
struct EdgeRun {
    points: Vec<EdgePoint>,
}

impl EdgeRun {
    fn reset(&mut self, x: f32, y: f32) {
        self.points.clear();
        self.points.push(EdgePoint { x, y, ctrl: false });
    }

    fn add(&mut self, x: f32, y: f32, ctrl: bool) {
        self.points.push(EdgePoint { x, y, ctrl });
    }

    fn is_empty(&self) -> bool {
        self.points.len() <= 1
    }

    fn start(&self) -> Option<EdgePoint> {
        self.points.first().copied()
    }

    fn end(&self) -> Option<EdgePoint> {
        self.points.last().copied()
    }

    /// Reverse the run. Quadratic controls stay attached to their anchor, so
    /// simply reversing the point list yields the mirrored curve.
    fn flip(&mut self) {
        self.points.reverse();
    }

    fn to_path(&self, close: bool) -> Vec<PathSeg> {
        let mut out = Vec::with_capacity(self.points.len() + 1);
        let Some(first) = self.points.first() else {
            return out;
        };
        out.push(PathSeg::Move(first.x, first.y));
        let mut i = 1;
        while i < self.points.len() {
            let p = self.points[i];
            if p.ctrl {
                if let Some(anchor) = self.points.get(i + 1) {
                    out.push(PathSeg::Quad(p.x, p.y, anchor.x, anchor.y));
                    i += 2;
                } else {
                    i += 1;
                }
            } else {
                out.push(PathSeg::Line(p.x, p.y));
                i += 1;
            }
        }
        if close {
            out.push(PathSeg::Close);
        }
        out
    }
}

fn same_point(a: EdgePoint, b: EdgePoint) -> bool {
    (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
}

/// Edges for one fill or stroke style. Flash stores shapes as an unordered
/// edge soup; edges have to be linked back into continuous runs.
#[derive(Clone, Debug, Default)]
struct PendingPath {
    runs: Vec<EdgeRun>,
}

impl PendingPath {
    fn add_run(&mut self, mut new_run: EdgeRun) {
        if new_run.is_empty() {
            return;
        }
        let mut start_open = true;
        let mut end_open = true;
        let mut i = 0;
        while (start_open || end_open) && i < self.runs.len() {
            let other = &mut self.runs[i];
            let other_end = other.end();
            let other_start = other.start();
            if start_open && new_run.start().zip(other_end).is_some_and(|(a, b)| same_point(a, b)) {
                other.points.extend_from_slice(&new_run.points[1..]);
                new_run = self.runs.swap_remove(i);
                start_open = false;
            } else if end_open
                && new_run.end().zip(other_start).is_some_and(|(a, b)| same_point(a, b))
            {
                std::mem::swap(&mut other.points, &mut new_run.points);
                other.points.extend_from_slice(&new_run.points[1..]);
                new_run = self.runs.swap_remove(i);
                end_open = false;
            } else {
                i += 1;
            }
        }
        self.runs.push(new_run);
    }

    fn path(&self, close: bool) -> Vec<PathSeg> {
        self.runs
            .iter()
            .flat_map(|r| r.to_path(close))
            .collect()
    }

    fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
}

/// One of the three style slots that receive edges as the pen moves.
#[derive(Clone, Debug, Default)]
struct ActivePath {
    style: u32,
    run: EdgeRun,
}

/// Port of the SWF shape conversion algorithm used by Flash-compatible
/// renderers: gather directed edges per fill style, flip style-0 edges so the
/// filled side is consistent, link runs by matching endpoints, then fill each
/// style as a single non-zero path. Strokes are emitted open.
struct ShapeConverter {
    fills: Vec<PendingPath>,
    strokes: Vec<PendingPath>,
    fill0: ActivePath,
    fill1: ActivePath,
    line: ActivePath,
    x: f32,
    y: f32,
}

impl ShapeConverter {
    fn new(styles: &swf::ShapeStyles) -> Self {
        Self {
            fills: vec![PendingPath::default(); styles.fill_styles.len()],
            strokes: vec![PendingPath::default(); styles.line_styles.len()],
            fill0: ActivePath::default(),
            fill1: ActivePath::default(),
            line: ActivePath::default(),
            x: 0.0,
            y: 0.0,
        }
    }

    fn reset_styles(&mut self, styles: &swf::ShapeStyles) {
        self.fills = vec![PendingPath::default(); styles.fill_styles.len()];
        self.strokes = vec![PendingPath::default(); styles.line_styles.len()];
    }

    fn visit(&mut self, x: f32, y: f32, ctrl: bool) {
        if self.fill0.style > 0 {
            self.fill0.run.add(x, y, ctrl);
        }
        if self.fill1.style > 0 {
            self.fill1.run.add(x, y, ctrl);
        }
        if self.line.style > 0 {
            self.line.run.add(x, y, ctrl);
        }
    }

    fn flush_fill1(&mut self) {
        if self.fill1.style > 0 && !self.fill1.run.is_empty() {
            let run = std::mem::take(&mut self.fill1.run);
            let idx = self.fill1.style as usize - 1;
            self.fills[idx].add_run(run);
        }
        self.fill1.run.reset(self.x, self.y);
    }

    fn flush_fill0(&mut self) {
        if self.fill0.style > 0 && !self.fill0.run.is_empty() {
            let mut run = std::mem::take(&mut self.fill0.run);
            run.flip();
            let idx = self.fill0.style as usize - 1;
            self.fills[idx].add_run(run);
        }
        self.fill0.run.reset(self.x, self.y);
    }

    fn flush_stroke(&mut self) {
        if self.line.style > 0 && !self.line.run.is_empty() {
            let run = std::mem::take(&mut self.line.run);
            let idx = self.line.style as usize - 1;
            self.strokes[idx].runs.push(run);
        }
        self.line.run.reset(self.x, self.y);
    }

    fn flush_paths(&mut self) {
        self.flush_fill1();
        self.flush_fill0();
        self.flush_stroke();
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_layer(
        &mut self,
        styles: &swf::ShapeStyles,
        matrix: Mat,
        cx: &Cx,
        role: Option<&str>,
        alpha: f32,
        out: &mut Vec<DrawOp>,
    ) {
        let touching = self.fills.iter().filter(|f| !f.is_empty()).count() > 1;
        if touching {
            out.push(DrawOp::marker(Mark::FillsBegin));
        }
        // Fill styles are painted in style order, then stroke styles on top.
        for i in 0..self.fills.len() {
            if self.fills[i].is_empty() {
                continue;
            }
            let path = self.fills[i].path(true);
            self.fills[i].runs.clear();
            let (fill, _) = style_fill(styles, StyleTarget::Fill1(i as u32 + 1));
            push_draw_op(out, path, fill, None, matrix, cx, role, alpha);
        }
        if touching {
            out.push(DrawOp::marker(Mark::FillsEnd));
        }
        for i in 0..self.strokes.len() {
            if self.strokes[i].is_empty() {
                continue;
            }
            let path = self.strokes[i].path(false);
            self.strokes[i].runs.clear();
            let (_, stroke) = style_fill(styles, StyleTarget::Line(i as u32 + 1));
            push_draw_op(out, path, None, stroke, matrix, cx, role, alpha);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_draw_op(
    out: &mut Vec<DrawOp>,
    path: Vec<PathSeg>,
    mut fill: Option<Fill>,
    mut stroke: Option<Stroke>,
    matrix: Mat,
    cx: &Cx,
    role: Option<&str>,
    alpha: f32,
) {
    if path.len() < 2 || (fill.is_none() && stroke.is_none()) {
        return;
    }
    apply_cx_to_fill(&mut fill, cx);
    apply_cx_to_stroke(&mut stroke, cx);
    out.push(DrawOp {
        path: Arc::new(path),
        default_head: false,
        wear_top: false,
        mark: Mark::Draw,
        matrix,
        fill,
        stroke,
        role: role.map(|s| s.to_string()),
        alpha,
    });
}

fn color_of(c: swf::Color) -> [u8; 4] {
    [c.r, c.g, c.b, c.a]
}

fn swf_matrix(m: swf::Matrix) -> Mat {
    Mat {
        a: m.a.to_f32(),
        b: m.b.to_f32(),
        c: m.c.to_f32(),
        d: m.d.to_f32(),
        tx: m.tx.to_pixels() as f32,
        ty: m.ty.to_pixels() as f32,
    }
}

fn gradient_fill(g: &swf::Gradient, radial: bool) -> GradientFill {
    GradientFill {
        radial,
        stops: g
            .records
            .iter()
            .map(|r| (r.ratio as f32 / 255.0, color_of(r.color)))
            .collect(),
        matrix: swf_matrix(g.matrix),
        focal: 0.0,
    }
}

/// Resolve a style target into concrete fill / stroke values, in shape-local
/// space. Gradients and bitmap matrices are stored raw (see module docs).
fn style_fill(styles: &swf::ShapeStyles, target: StyleTarget) -> (Option<Fill>, Option<Stroke>) {
    match target {
        StyleTarget::Fill1(i) => match styles.fill_styles.get(i as usize - 1)
        {
            Some(FillStyle::Color(c)) => (Some(Fill::Solid(color_of(*c))), None),
            Some(FillStyle::LinearGradient(g)) => {
                (Some(Fill::Gradient(gradient_fill(g, false))), None)
            }
            Some(FillStyle::RadialGradient(g)) => {
                (Some(Fill::Gradient(gradient_fill(g, true))), None)
            }
            Some(FillStyle::FocalGradient {
                gradient,
                focal_point,
            }) => {
                let mut gf = gradient_fill(gradient, true);
                gf.focal = focal_point.to_f32();
                (Some(Fill::Gradient(gf)), None)
            }
            Some(FillStyle::Bitmap {
                id,
                matrix,
                is_repeating,
                ..
            }) => (
                Some(Fill::Bitmap {
                    image_id: *id,
                    matrix: swf_matrix(*matrix),
                    repeat: *is_repeating,
                }),
                None,
            ),
            None => (None, None),
        },
        StyleTarget::Line(i) => {
            let Some(ls) = styles.line_styles.get(i as usize - 1) else {
                return (None, None);
            };
            let color = match ls.fill_style() {
                FillStyle::Color(c) => color_of(*c),
                FillStyle::LinearGradient(g) => {
                    average_gradient(g.records.iter().map(|r| color_of(r.color)))
                }
                FillStyle::RadialGradient(g) => {
                    average_gradient(g.records.iter().map(|r| color_of(r.color)))
                }
                FillStyle::FocalGradient { gradient, .. } => {
                    average_gradient(gradient.records.iter().map(|r| color_of(r.color)))
                }
                FillStyle::Bitmap { .. } => [0, 0, 0, 255],
            };
            (
                None,
                Some(Stroke {
                    // to_pixels() already converts twips → px.
                    width: (ls.width().to_pixels() as f32).max(0.35),
                    color,
                    cap_round: true,
                    join_round: true,
                }),
            )
        }
    }
}

fn average_gradient<I: Iterator<Item = [u8; 4]>>(stops: I) -> [u8; 4] {
    let (mut r, mut g, mut b, mut a, mut n) = (0f32, 0f32, 0f32, 0f32, 0f32);
    for c in stops {
        let w = c[3] as f32;
        r += c[0] as f32 * w;
        g += c[1] as f32 * w;
        b += c[2] as f32 * w;
        a += w;
        n += w;
    }
    if n <= 0.0 {
        return [0, 0, 0, 255];
    }
    [
        (r / n).round() as u8,
        (g / n).round() as u8,
        (b / n).round() as u8,
        (a / n).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Convert shape records into [`DrawOp`]s in the shape's local space.
///
/// * `matrix` — placement transform stored on every op (paths untouched).
/// * `cx` — rgb color transform applied to solid colors and gradients.
/// * `alpha` — cumulative alpha multiplier stored on each op.
/// * `role` — semantic color slot inherited from `theColor_*` placements.
fn shape_records_to_ops(
    records: &[ShapeRecord],
    initial_styles: &swf::ShapeStyles,
    matrix: Mat,
    cx: &Cx,
    role: Option<&str>,
    alpha: f32,
) -> Vec<DrawOp> {
    let mut out = Vec::new();
    let mut styles = initial_styles.clone();
    let mut conv = ShapeConverter::new(&styles);

    for rec in records {
        match rec {
            ShapeRecord::StyleChange(d) => {
                if let Some(pt) = &d.move_to {
                    conv.x = pt.x.to_pixels() as f32;
                    conv.y = pt.y.to_pixels() as f32;
                    conv.flush_paths();
                }
                if let Some(ns) = &d.new_styles {
                    conv.flush_paths();
                    conv.emit_layer(&styles, matrix, cx, role, alpha, &mut out);
                    styles = ns.clone();
                    conv.reset_styles(&styles);
                }
                if let Some(id) = d.fill_style_1 {
                    conv.flush_fill1();
                    conv.fill1.style = if id as usize <= styles.fill_styles.len() {
                        id
                    } else {
                        0
                    };
                }
                if let Some(id) = d.fill_style_0 {
                    conv.flush_fill0();
                    conv.fill0.style = if id as usize <= styles.fill_styles.len() {
                        id
                    } else {
                        0
                    };
                }
                if let Some(id) = d.line_style {
                    conv.flush_stroke();
                    conv.line.style = if id as usize <= styles.line_styles.len() {
                        id
                    } else {
                        0
                    };
                }
            }
            ShapeRecord::StraightEdge { delta } => {
                conv.x += delta.dx.to_pixels() as f32;
                conv.y += delta.dy.to_pixels() as f32;
                let (x, y) = (conv.x, conv.y);
                conv.visit(x, y, false);
            }
            ShapeRecord::CurvedEdge {
                control_delta,
                anchor_delta,
            } => {
                conv.x += control_delta.dx.to_pixels() as f32;
                conv.y += control_delta.dy.to_pixels() as f32;
                let (cx0, cy0) = (conv.x, conv.y);
                conv.visit(cx0, cy0, true);
                conv.x += anchor_delta.dx.to_pixels() as f32;
                conv.y += anchor_delta.dy.to_pixels() as f32;
                let (ax, ay) = (conv.x, conv.y);
                conv.visit(ax, ay, false);
            }
        }
    }

    conv.flush_paths();
    conv.emit_layer(&styles, matrix, cx, role, alpha, &mut out);
    out
}

/// Lettering drawn into the art, such as the sign over a cafeteria.
fn text_ops(text: &swf::Text, fonts: &HashMap<u16, Font>) -> Vec<DrawOp> {
    let base = swf_matrix(text.matrix);
    let mut out = Vec::new();
    let (mut font, mut color) = (None, [0, 0, 0, 255]);
    let (mut x, mut y, mut height) = (0.0, 0.0, 12.0);
    for record in &text.records {
        font = record.font_id.and_then(|id| fonts.get(&id)).or(font);
        color = record.color.map(color_of).unwrap_or(color);
        x = record.x_offset.map_or(x, |v| v.to_pixels() as f32);
        y = record.y_offset.map_or(y, |v| v.to_pixels() as f32);
        height = record.height.map_or(height, |v| v.to_pixels() as f32);
        let Some(font) = font else { continue };
        let [r, g, b, a] = color;
        let styles = swf::ShapeStyles {
            fill_styles: vec![FillStyle::Color(swf::Color { r, g, b, a })],
            line_styles: Vec::new(),
        };
        let size = height / font.em;
        for glyph in &record.glyphs {
            if let Some(letter) = font.glyphs.get(glyph.index as usize) {
                let place = Mat { a: size, d: size, tx: x, ty: y, ..Mat::IDENTITY };
                let m = base * place;
                out.extend(shape_records_to_ops(letter, &styles, m, &Cx::IDENTITY, None, 1.0));
            }
            x += glyph.advance as f32 / TWIPS_PER_PX;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Timeline
// ---------------------------------------------------------------------------

enum Symbol {
    Text(swf::Text),
    Shape(swf::Shape),
    Morph(swf::DefineMorphShape),
    Sprite {
        tags: Vec<Tag<'static>>,
        num_frames: u32,
    },
}

/// Letter shapes of an embedded font.
struct Font {
    glyphs: Vec<Vec<ShapeRecord>>,
    /// Size of the square the letters were drawn in, in px.
    em: f32,
}

#[derive(Clone)]
struct Placement {
    depth: u16,
    character_id: u16,
    matrix: Mat,
    alpha: f32,
    cx: Cx,
    ratio: u16,
    name: Option<String>,
    /// Set when this placement masks the sibling depths up to this depth.
    /// A mask is never drawn itself.
    clip_depth: Option<u16>,
    visible: bool,
    /// Filters or blending for everything inside this placement.
    style: Option<Arc<LayerStyle>>,
}

impl Placement {
    fn update_style(&mut self, p: &swf::PlaceObject<'_>) {
        if let Some(visible) = p.is_visible {
            self.visible = visible;
        }
        if p.filters.is_none() && p.blend_mode.is_none() {
            return;
        }
        let mut style = self.style.as_deref().cloned().unwrap_or_default();
        if let Some(filters) = &p.filters {
            style.filters = filters.iter().filter_map(layer_filter).collect();
        }
        if let Some(blend) = p.blend_mode {
            style.blend = layer_blend(blend);
        }
        self.style = (style != LayerStyle::default()).then(|| Arc::new(style));
    }
}

fn layer_filter(f: &swf::Filter) -> Option<LayerFilter> {
    Some(match f {
        swf::Filter::BlurFilter(b) => LayerFilter::Blur {
            x: b.blur_x.to_f32(),
            y: b.blur_y.to_f32(),
            passes: b.num_passes(),
        },
        swf::Filter::GlowFilter(g) => LayerFilter::Glow {
            color: color_of(g.color),
            x: g.blur_x.to_f32(),
            y: g.blur_y.to_f32(),
            passes: g.num_passes(),
            strength: g.strength.to_f32(),
            offset: (0.0, 0.0),
            inner: g.is_inner(),
            knockout: g.is_knockout(),
            hide_art: !g.composite_source(),
        },
        swf::Filter::DropShadowFilter(d) => {
            let (sin, cos) = d.angle.to_f32().sin_cos();
            let far = d.distance.to_f32();
            LayerFilter::Glow {
                color: color_of(d.color),
                x: d.blur_x.to_f32(),
                y: d.blur_y.to_f32(),
                passes: d.num_passes(),
                strength: d.strength.to_f32(),
                offset: (cos * far, sin * far),
                inner: d.is_inner(),
                knockout: d.is_knockout(),
                hide_art: d.hide_object(),
            }
        }
        swf::Filter::ColorMatrixFilter(c) if !c.impotent() => {
            LayerFilter::Colors(c.matrix.to_vec())
        }
        _ => return None,
    })
}

fn layer_blend(mode: swf::BlendMode) -> LayerBlend {
    use swf::BlendMode as B;
    match mode {
        B::Multiply => LayerBlend::Multiply,
        B::Screen => LayerBlend::Screen,
        B::Lighten => LayerBlend::Lighten,
        B::Darken => LayerBlend::Darken,
        B::Difference => LayerBlend::Difference,
        B::Add => LayerBlend::Add,
        B::Overlay => LayerBlend::Overlay,
        B::HardLight => LayerBlend::HardLight,
        _ => LayerBlend::Normal,
    }
}

struct Importer {
    /// Read an action of a character, keeping places for body parts.
    rig: bool,
    /// Read clothes, keeping the place of the hand.
    part: bool,
    /// Symbols that stand for a body part, with the kind of part.
    slots: HashMap<u16, (String, String)>,
    symbols: HashMap<u16, Symbol>,
    fonts: HashMap<u16, Font>,
    ops_cache: HashMap<(u16, u32), Arc<Vec<DrawOp>>>,
    node_cache: HashMap<(u16, u32), Arc<BTreeMap<String, ClipNode>>>,
    placements_cache: HashMap<(u16, u32), Arc<Vec<Placement>>>,
    shape_cache: HashMap<u16, Arc<Vec<DrawOp>>>,
    cycle_cache: HashMap<u16, u32>,
}

/// Longest combined loop worth flattening. Beyond this, sprites with unrelated
/// lengths are cut to the longest single one.
const MAX_CYCLE: u32 = 480;

fn combined_cycle(a: u32, b: u32) -> u32 {
    let (mut x, mut y) = (a.max(1), b.max(1));
    while y != 0 {
        (x, y) = (y, x % y);
    }
    let lcm = (a.max(1) as u64 / x as u64) * b.max(1) as u64;
    if lcm <= MAX_CYCLE as u64 {
        lcm as u32
    } else {
        a.max(b)
    }
}

/// True for display-list names that identify skeleton / articulation nodes.
fn node_worthy(name: &str) -> bool {
    name.starts_with("the")
        && !name.starts_with("theColor")
        && name != "theProp"
        && name != "shaderObj"
}

fn role_of(p: &Placement) -> Option<String> {
    p.name
        .as_deref()
        .and_then(|n| n.strip_prefix("theColor_"))
        .map(normalize_role)
}

fn normalize_role(r: &str) -> String {
    match r {
        "skin" => "ccSkinColor".to_string(),
        other => other.to_string(),
    }
}

/// GoAnimate authored morph ratios in 0..100; the SWF spec says 0..65535.
fn ratio_norm(ratio: u16) -> f32 {
    if ratio <= 100 {
        (ratio as f32 / 100.0).clamp(0.0, 1.0)
    } else {
        (ratio as f32 / 65535.0).clamp(0.0, 1.0)
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Replay a sprite's timeline up to `frame` and return the visible placements.
fn run_timeline(tags: &[Tag<'static>], frame: u32) -> Vec<Placement> {
    let mut placements: BTreeMap<u16, Placement> = BTreeMap::new();
    let mut current = 0u32;
    for tag in tags {
        match tag {
            Tag::ShowFrame => {
                if current == frame {
                    break;
                }
                current += 1;
            }
            Tag::PlaceObject(p) => {
                let depth = p.depth;
                match &p.action {
                    swf::PlaceObjectAction::Place(id) | swf::PlaceObjectAction::Replace(id) => {
                        let replace = matches!(p.action, swf::PlaceObjectAction::Replace(_));
                        let entry = placements.entry(depth).or_insert(Placement {
                            depth,
                            character_id: *id,
                            matrix: Mat::IDENTITY,
                            alpha: 1.0,
                            cx: Cx::IDENTITY,
                            ratio: 0,
                            name: None,
                            clip_depth: None,
                            visible: true,
                            style: None,
                        });
                        if !replace {
                            entry.style = None;
                            entry.visible = true;
                        }
                        entry.update_style(p);
                        entry.character_id = *id;
                        if let Some(m) = p.matrix {
                            entry.matrix = swf_matrix(m);
                        } else if !replace {
                            entry.matrix = Mat::IDENTITY;
                        }
                        if let Some(ct) = &p.color_transform {
                            entry.alpha = ct.a_multiply.to_f32();
                            entry.cx = Cx::from_swf(ct);
                        } else if !replace {
                            entry.alpha = 1.0;
                            entry.cx = Cx::IDENTITY;
                        }
                        if let Some(r) = p.ratio {
                            entry.ratio = r;
                        } else if !replace {
                            entry.ratio = 0;
                        }
                        if let Some(n) = p.name {
                            entry.name = Some(n.to_string_lossy(swf::SwfStr::encoding_for_version(6)));
                        }
                        if !replace || p.clip_depth.is_some() {
                            entry.clip_depth = p.clip_depth;
                        }
                    }
                    swf::PlaceObjectAction::Modify => {
                        if let Some(entry) = placements.get_mut(&depth) {
                            if let Some(m) = p.matrix {
                                entry.matrix = swf_matrix(m);
                            }
                            if let Some(ct) = &p.color_transform {
                                entry.alpha = ct.a_multiply.to_f32();
                                entry.cx = Cx::from_swf(ct);
                            }
                            if let Some(r) = p.ratio {
                                entry.ratio = r;
                            }
                            if let Some(n) = p.name {
                                entry.name =
                                    Some(n.to_string_lossy(swf::SwfStr::encoding_for_version(6)));
                            }
                            if p.clip_depth.is_some() {
                                entry.clip_depth = p.clip_depth;
                            }
                            entry.update_style(p);
                        }
                    }
                    swf::PlaceObjectAction::None => {}
                }
            }
            Tag::RemoveObject(r) => {
                placements.remove(&r.depth);
            }
            _ => {}
        }
    }
    placements.into_values().filter(|p| p.visible).collect()
}

/// Recursively register every DefineShape / DefineMorphShape / DefineSprite in
/// `tags` (including definitions nested inside sprites) and return the
/// remaining timeline tags with definitions stripped.
fn register_definitions(
    tags: Vec<Tag<'static>>,
    symbols: &mut HashMap<u16, Symbol>,
    fonts: &mut HashMap<u16, Font>,
) -> Vec<Tag<'static>> {
    let mut timeline = Vec::with_capacity(tags.len());
    for tag in tags {
        match tag {
            Tag::DefineShape(s) => {
                let shape = *s;
                symbols.insert(shape.id, Symbol::Shape(shape));
            }
            Tag::DefineMorphShape(m) => {
                let morph = *m;
                symbols.insert(morph.id, Symbol::Morph(morph));
            }
            Tag::DefineSprite(sp) => {
                let swf::Sprite {
                    id,
                    num_frames,
                    tags,
                } = sp;
                let timeline_tags = register_definitions(tags, symbols, fonts);
                symbols.insert(
                    id,
                    Symbol::Sprite {
                        tags: timeline_tags,
                        num_frames: num_frames.max(1) as u32,
                    },
                );
            }
            Tag::DefineText(t) | Tag::DefineText2(t) => {
                symbols.insert(t.id, Symbol::Text(*t));
            }
            Tag::DefineFont(f) => {
                fonts.insert(f.id, Font { glyphs: f.glyphs, em: 1024.0 / TWIPS_PER_PX });
            }
            Tag::DefineFont2(f) => {
                // Version 3 fonts are drawn twenty times finer.
                let em = if f.version >= 3 { 1024.0 } else { 1024.0 / TWIPS_PER_PX };
                let glyphs = f.glyphs.into_iter().map(|g| g.shape_records).collect();
                fonts.insert(f.id, Font { glyphs, em });
            }
            other => timeline.push(other),
        }
    }
    timeline
}

impl Importer {
    fn sprite_frames(&self, id: u16) -> Option<u32> {
        match self.symbols.get(&id) {
            Some(Symbol::Sprite { num_frames, .. }) => Some(*num_frames),
            _ => None,
        }
    }

    fn is_sprite(&self, id: u16) -> bool {
        matches!(self.symbols.get(&id), Some(Symbol::Sprite { .. }))
    }

    /// Frames until a sprite *and everything animating inside it* repeats.
    fn cycle(&mut self, id: u16) -> u32 {
        if let Some(c) = self.cycle_cache.get(&id) {
            return *c;
        }
        let (children, own) = match self.symbols.get(&id) {
            Some(Symbol::Sprite { tags, num_frames }) => (placed_ids(tags), *num_frames),
            _ => return 1,
        };
        // Guards against self-referencing sprites.
        self.cycle_cache.insert(id, own);
        let cycle = children
            .into_iter()
            .fold(own, |acc, child| combined_cycle(acc, self.cycle(child)));
        self.cycle_cache.insert(id, cycle);
        cycle
    }

    /// A shape's drawing in its own space, parsed once.
    fn shape_ops(&mut self, id: u16) -> Arc<Vec<DrawOp>> {
        if let Some(ops) = self.shape_cache.get(&id) {
            return ops.clone();
        }
        let ops = match self.symbols.get(&id) {
            Some(Symbol::Shape(shape)) => shape_records_to_ops(
                &shape.shape,
                &shape.styles,
                Mat::IDENTITY,
                &Cx::IDENTITY,
                None,
                1.0,
            ),
            Some(Symbol::Text(text)) => text_ops(text, &self.fonts),
            _ => Vec::new(),
        };
        let ops = Arc::new(ops);
        self.shape_cache.insert(id, ops.clone());
        ops
    }

    fn placements(&mut self, id: u16, frame: u32) -> Arc<Vec<Placement>> {
        let nf = self.sprite_frames(id).unwrap_or(1).max(1);
        let local = if nf > 1 { frame % nf } else { 0 };
        let key = (id, local);
        if let Some(p) = self.placements_cache.get(&key) {
            return p.clone();
        }
        let tags: &[Tag<'static>] = match self.symbols.get(&id) {
            Some(Symbol::Sprite { tags, .. }) => tags,
            _ => &[],
        };
        let arc = Arc::new(run_timeline(tags, local));
        self.placements_cache.insert(key, arc.clone());
        arc
    }

    /// Flat draw list of a sprite at `frame`, in the sprite's local space.
    fn sprite_frame(&mut self, id: u16, frame: u32) -> Arc<Vec<DrawOp>> {
        let frame = frame % self.cycle(id).max(1);
        let key = (id, frame);
        if let Some(ops) = self.ops_cache.get(&key) {
            return ops.clone();
        }
        // Recursion guard: reserve the slot so self-referencing sprites don't
        // blow the stack; a recursive hit just renders nothing.
        self.ops_cache.insert(key, Arc::new(Vec::new()));
        let placements = self.placements(id, frame);
        let mut ops = Vec::new();
        self.compose_all(&placements, frame, &mut ops, None);
        let arc = Arc::new(ops);
        self.ops_cache.insert(key, arc.clone());
        arc
    }

    /// Draw everything on one timeline frame, honouring masks.
    fn compose_all(
        &mut self,
        placements: &[Placement],
        frame: u32,
        out: &mut Vec<DrawOp>,
        mut pieces: Option<&mut Vec<Piece>>,
    ) {
        let first = out.len();
        let sorted = placements.iter().filter(|p| p.clip_depth.is_none());
        let masks: Vec<&Placement> =
            placements.iter().filter(|p| p.clip_depth.is_some()).collect();
        let mut open: Vec<u16> = Vec::new();
        for p in sorted {
            let covers = |m: &&&Placement| {
                m.depth < p.depth && m.clip_depth.is_some_and(|last| p.depth <= last)
            };
            let wanted: Vec<&&Placement> = masks.iter().filter(covers).collect();
            // Close masks that end before this object, and any opened since.
            let keep = open
                .iter()
                .zip(&wanted)
                .take_while(|(a, b)| **a == b.depth)
                .count();
            while open.len() > keep {
                open.pop();
                out.push(DrawOp::marker(Mark::MaskEnd));
            }
            for mask in &wanted[keep..] {
                out.push(DrawOp::marker(Mark::MaskBegin));
                self.compose_placement(mask, frame, None, out);
                out.push(DrawOp::marker(Mark::MaskApply));
                open.push(mask.depth);
            }
            if p.name.as_deref() == Some("shaderObj") {
                // Never seen itself. It marks art below it whose flat colours
                // the original swapped for the character's own.
                for op in &mut out[first..] {
                    op.role.get_or_insert_with(|| KEYED.to_string());
                }
                continue;
            }
            let start = out.len();
            self.compose_placement(p, frame, None, out);
            if let Some(pieces) = pieces.as_deref_mut() {
                pieces.push(Piece { start, end: out.len(), matrix: p.matrix, depth: p.depth });
            }
        }
        out.extend(open.iter().map(|_| DrawOp::marker(Mark::MaskEnd)));
    }

    /// Collect named node transforms for a sprite frame, composed with `ts`.
    fn collect_nodes(
        &mut self,
        id: u16,
        frame: u32,
        ts: Mat,
        depth_left: u32,
        out: &mut BTreeMap<String, ClipNode>,
    ) {
        if depth_left == 0 {
            return;
        }
        let frame = frame % self.cycle(id).max(1);
        let key = (id, frame);
        let nodes = match self.node_cache.get(&key) {
            Some(nodes) => nodes.clone(),
            None => {
                self.node_cache.insert(key, Arc::new(BTreeMap::new()));
                let placements = self.placements(id, frame);
                // Nodes are cached in sprite-local space; callers compose.
                let mut local = BTreeMap::new();
                for p in placements.iter() {
                    if self.is_sprite(p.character_id) {
                        self.collect_nodes(
                            p.character_id,
                            frame,
                            p.matrix,
                            depth_left - 1,
                            &mut local,
                        );
                    }
                }
                for p in placements.iter() {
                    if let Some(name) = p.name.as_ref().filter(|n| node_worthy(n)) {
                        local.entry(name.clone()).or_insert(ClipNode {
                            matrix: p.matrix,
                            character_id: p.character_id,
                        });
                    }
                }
                let nodes = Arc::new(local);
                self.node_cache.insert(key, nodes.clone());
                nodes
            }
        };
        for (name, node) in nodes.iter() {
            out.entry(name.clone()).or_insert(ClipNode {
                matrix: ts * node.matrix,
                character_id: node.character_id,
            });
        }
    }

    fn compose_placement(
        &mut self,
        p: &Placement,
        frame: u32,
        parent_role: Option<&str>,
        out: &mut Vec<DrawOp>,
    ) {
        let (ts, alpha, cx) = (p.matrix, p.alpha, p.cx);
        let role = role_of(p).or_else(|| parent_role.map(|s| s.to_string()));
        let role = role.as_deref();

        let first_new = out.len();
        if let Some(style) = &p.style {
            out.push(DrawOp::marker(Mark::LayerBegin(style.clone())));
        }
        if let Some(slot) = self.slot_of(p) {
            out.push(DrawOp {
                matrix: ts,
                alpha,
                ..DrawOp::marker(Mark::Slot(Arc::new(slot)))
            });
            if p.style.is_some() {
                out.push(DrawOp::marker(Mark::LayerEnd));
            }
            return;
        }
        // Where a hand holds something. The drawing there is kept.
        if self.part && p.name.as_deref() == Some("theProp") {
            let hand = Slot { kind: "theProp".into(), ..Default::default() };
            out.push(DrawOp { matrix: ts, alpha, ..DrawOp::marker(Mark::Slot(Arc::new(hand))) });
        }
        let still = matches!(
            self.symbols.get(&p.character_id),
            Some(Symbol::Shape(_) | Symbol::Text(_))
        );
        if still {
            for mut op in self.shape_ops(p.character_id).iter().cloned() {
                op.matrix = ts * op.matrix;
                op.alpha = alpha;
                op.role = role.map(str::to_string);
                apply_cx_to_draw_op(&mut op, &cx);
                out.push(op);
            }
        }

        match self.symbols.get(&p.character_id) {
            // Drawn above, from the shape cache.
            Some(Symbol::Shape(_) | Symbol::Text(_)) => {}
            Some(Symbol::Morph(morph)) => {
                let t = ratio_norm(p.ratio);
                let start_styles = swf::ShapeStyles {
                    fill_styles: morph.start.fill_styles.clone(),
                    line_styles: morph.start.line_styles.clone(),
                };
                let end_styles = swf::ShapeStyles {
                    fill_styles: morph.end.fill_styles.clone(),
                    line_styles: morph.end.line_styles.clone(),
                };
                let mut start_ops = shape_records_to_ops(
                    &morph.start.shape,
                    &start_styles,
                    ts,
                    &cx,
                    role,
                    alpha,
                );
                let end_ops =
                    shape_records_to_ops(&morph.end.shape, &end_styles, ts, &cx, role, alpha);
                if start_ops.len() == end_ops.len() && !start_ops.is_empty() {
                    for (s, e) in start_ops.iter_mut().zip(end_ops.iter()) {
                        interpolate_ops(s, e, t);
                    }
                    out.extend(start_ops);
                } else if t < 0.5 {
                    out.extend(start_ops);
                } else {
                    out.extend(end_ops);
                }
            }
            _ if self.is_sprite(p.character_id) => {
                let id = p.character_id;
                let child = self.sprite_frame(id, frame);
                for mut op in child.iter().cloned() {
                    op.matrix = ts * op.matrix;
                    if op.role.is_none() {
                        op.role = role.map(|s| s.to_string());
                    }
                    op.alpha *= alpha;
                    apply_cx_to_draw_op(&mut op, &cx);
                    let grouping = op.mark != Mark::Draw;
                    if grouping || !op.is_empty() {
                        out.push(op);
                    }
                }
            }
            None => {}
            Some(Symbol::Sprite { .. }) => {}
        }
        if p.style.is_some() {
            out.push(DrawOp::marker(Mark::LayerEnd));
        }
        if p.name.as_deref() == Some("defaultHead") {
            for op in &mut out[first_new..] {
                op.default_head = true;
            }
        }
        if p.name.as_deref() == Some("theTop") {
            for op in &mut out[first_new..] {
                op.wear_top = true;
            }
        }
    }

    /// The body part that belongs in this place, if it is one.
    fn slot_of(&self, p: &Placement) -> Option<Slot> {
        if !self.rig {
            return None;
        }
        match p.name.as_deref() {
            Some(name @ ("theUpper" | "theLower")) => {
                return Some(Slot { kind: name.into(), ..Default::default() });
            }
            Some("defaultHead") => {
                return Some(Slot { kind: "theHead".into(), own: p.matrix, ..Default::default() });
            }
            _ => {}
        }
        let (kind, drawing) = self.slots.get(&p.character_id)?.clone();
        Some(Slot { kind, drawing, own: Mat::IDENTITY })
    }

    /// One frame of an exported symbol, remembering its direct pieces.
    fn symbol_frame(&mut self, id: u16, frame: u32) -> ClipFrame {
        let placements = self.placements(id, frame);
        let (mut ops, mut pieces) = (Vec::new(), Vec::new());
        self.compose_all(&placements, frame, &mut ops, Some(&mut pieces));
        ClipFrame { ops, pieces }
    }

    /// The drawings that can be moved on their own. Art behind one mask stays
    /// together. A picture that is one big clip is looked into.
    fn separate_pieces(
        &mut self,
        placements: &[Placement],
        frame: u32,
        ops: &[DrawOp],
        pieces: Vec<Piece>,
    ) -> Vec<Piece> {
        let mut pieces = pieces;
        if let ([piece], [placed]) = (pieces.as_slice(), placements) {
            if self.is_sprite(placed.character_id) {
                let (outer, matrix) = (piece.clone(), placed.matrix);
                let inner = self.symbol_frame(placed.character_id, frame);
                // A clip with effects of its own is wrapped in a layer.
                let spare = (outer.end - outer.start).saturating_sub(inner.ops.len());
                if inner.pieces.len() > 1 && spare % 2 == 0 {
                    let first = outer.start + spare / 2;
                    pieces = inner.pieces;
                    for p in &mut pieces {
                        (p.start, p.end) = (p.start + first, p.end + first);
                        p.matrix = matrix * p.matrix;
                    }
                }
            }
        }
        let mut out: Vec<Piece> = Vec::with_capacity(pieces.len());
        let mut groups = Vec::new();
        let (mut open, mut begun) = (0, 0);
        for (i, op) in ops.iter().enumerate() {
            match op.mark {
                Mark::MaskBegin => {
                    if open == 0 {
                        begun = i;
                    }
                    open += 1;
                }
                Mark::MaskEnd => {
                    open -= 1;
                    if open == 0 {
                        groups.push((begun, i + 1));
                    }
                }
                _ => {}
            }
        }
        for mut p in pieces {
            if let Some(&(start, end)) = groups.iter().find(|g| g.0 < p.start && p.end < g.1) {
                if out.last().is_some_and(|last| last.start == start) {
                    continue;
                }
                (p.start, p.end) = (start, end);
            }
            if p.end > p.start {
                out.push(p);
            }
        }
        out
    }

    /// Flatten the main timeline, leaving out the root object named `skip`.
    fn flatten_root(
        &mut self,
        root_tags: &[Tag<'static>],
        total_frames: u32,
        skip: &str,
        keep_pieces: bool,
    ) -> (Vec<ClipFrame>, Vec<BTreeMap<String, ClipNode>>) {
        let own_frames = root_tags
            .iter()
            .filter(|t| matches!(t, Tag::ShowFrame))
            .count()
            .max(1) as u32;
        let mut frames = Vec::with_capacity(total_frames as usize);
        let mut nodes = Vec::with_capacity(total_frames as usize);
        for f in 0..total_frames {
            let mut placements = run_timeline(root_tags, f % own_frames);
            placements.retain(|p| p.name.as_deref() != Some(skip));
            let (mut ops, mut pieces) = (Vec::new(), Vec::new());
            self.compose_all(&placements, f, &mut ops, keep_pieces.then_some(&mut pieces));
            let pieces = self.separate_pieces(&placements, f, &ops, pieces);
            let mut frame_nodes = BTreeMap::new();
            for p in &placements {
                if let Some(name) = p.name.as_ref().filter(|n| node_worthy(n)) {
                    frame_nodes.insert(
                        name.clone(),
                        ClipNode {
                            matrix: p.matrix,
                            character_id: p.character_id,
                        },
                    );
                }
                if self.is_sprite(p.character_id) {
                    self.collect_nodes(p.character_id, f, p.matrix, 8, &mut frame_nodes);
                }
            }
            frames.push(ClipFrame { ops, pieces });
            nodes.push(frame_nodes);
        }
        (frames, nodes)
    }
}

/// Ids of every character a timeline places.
fn placed_ids(tags: &[Tag<'static>]) -> Vec<u16> {
    let mut ids: Vec<u16> = tags
        .iter()
        .filter_map(|t| match t {
            Tag::PlaceObject(p) => match p.action {
                swf::PlaceObjectAction::Place(id) | swf::PlaceObjectAction::Replace(id) => Some(id),
                _ => None,
            },
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn interpolate_ops(s: &mut DrawOp, e: &DrawOp, t: f32) {
    if s.path.len() == e.path.len() {
        for (a, b) in Arc::make_mut(&mut s.path).iter_mut().zip(e.path.iter()) {
            match (a, b) {
                (PathSeg::Move(x1, y1), PathSeg::Move(x2, y2))
                | (PathSeg::Line(x1, y1), PathSeg::Line(x2, y2)) => {
                    *x1 = lerp(*x1, *x2, t);
                    *y1 = lerp(*y1, *y2, t);
                }
                (PathSeg::Quad(cx1, cy1, ax1, ay1), PathSeg::Quad(cx2, cy2, ax2, ay2)) => {
                    *cx1 = lerp(*cx1, *cx2, t);
                    *cy1 = lerp(*cy1, *cy2, t);
                    *ax1 = lerp(*ax1, *ax2, t);
                    *ay1 = lerp(*ay1, *ay2, t);
                }
                _ => {}
            }
        }
    }
    if let (Some(Fill::Solid(a)), Some(Fill::Solid(b))) = (&mut s.fill, &e.fill) {
        *a = mix_rgba(*a, *b, t);
    }
    if let (Some(sa), Some(sb)) = (&mut s.stroke, &e.stroke) {
        sa.color = mix_rgba(sa.color, sb.color, t);
        sa.width = lerp(sa.width, sb.width, t);
    }
}

fn mix_rgba(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8,
        (a[3] as f32 + (b[3] as f32 - a[3] as f32) * t) as u8,
    ]
}

// ---------------------------------------------------------------------------
// Top-level import
// ---------------------------------------------------------------------------

fn decode_lossless(b: &swf::DefineBitsLossless) -> Option<BitmapImage> {
    use std::io::Read;
    let mut decoder = flate2::read::ZlibDecoder::new(&b.data[..]);
    let mut raw = Vec::new();
    decoder.read_to_end(&mut raw).ok()?;
    let w = b.width as u32;
    let h = b.height as u32;
    if w == 0 || h == 0 || (w as u64) * (h as u64) > 64 * 1024 * 1024 {
        return None;
    }
    let v2 = b.version >= 2;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    match b.format {
        // Pix24: v1 packs XRGB (first byte unused), v2 packs ARGB.
        swf::BitmapFormat::Rgb32 => {
            for px in raw.chunks_exact(4) {
                let a = if v2 { px[0] } else { 255 };
                rgba.extend_from_slice(&[px[1], px[2], px[3], a]);
            }
        }
        swf::BitmapFormat::Rgb15 => {
            let row_bytes = ((w as usize) * 2 + 3) / 4 * 4;
            for y in 0..h as usize {
                let start = y * row_bytes;
                if start + 1 >= raw.len() {
                    break;
                }
                let row = &raw[start..(start + row_bytes).min(raw.len())];
                for x in 0..w as usize {
                    if x * 2 + 1 >= row.len() {
                        break;
                    }
                    let v = u16::from_be_bytes([row[x * 2], row[x * 2 + 1]]);
                    let r = ((v >> 10) & 0x1F) as u8;
                    let g = ((v >> 5) & 0x1F) as u8;
                    let bl = (v & 0x1F) as u8;
                    rgba.extend_from_slice(&[
                        (r << 3) | (r >> 2),
                        (g << 3) | (g >> 2),
                        (bl << 3) | (bl >> 2),
                        255,
                    ]);
                }
            }
        }
        swf::BitmapFormat::ColorMap8 { num_colors } => {
            let bpp = if v2 { 4 } else { 3 };
            // The file stores the palette size minus one.
            let table_len = (num_colors as usize + 1) * bpp;
            if raw.len() < table_len {
                return None;
            }
            let table = &raw[..table_len];
            let stride = (w as usize + 3) / 4 * 4;
            for y in 0..h as usize {
                let start = table_len + y * stride;
                if start >= raw.len() {
                    break;
                }
                let row = &raw[start..(start + stride).min(raw.len())];
                for x in 0..w as usize {
                    if x >= row.len() {
                        break;
                    }
                    let idx = row[x] as usize * bpp;
                    if idx + 2 < table.len() {
                        let (r, g, bl) = (table[idx], table[idx + 1], table[idx + 2]);
                        let a = if v2 { table[idx + 3] } else { 255 };
                        rgba.extend_from_slice(&[r, g, bl, a]);
                    } else {
                        rgba.extend_from_slice(&[0, 0, 0, 255]);
                    }
                }
            }
        }
    }
    rgba.resize((w * h * 4) as usize, 0);
    // SWF stores these premultiplied already; just enforce it for bad files.
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        for c in &mut px[..3] {
            *c = (*c).min(a);
        }
    }
    Some(BitmapImage {
        width: w,
        height: h,
        rgba,
    })
}

/// Root object holding the art for a character that faces the other way.
const FLIPPED_ART: &str = "theCharFlip";

/// Decode every bitmap a clip embeds.
fn decode_images(tags: &[Tag<'_>]) -> BTreeMap<u16, BitmapImage> {
    let mut images = BTreeMap::new();
    let mut tables: &[u8] = &[];
    for tag in tags {
        let (id, image) = match tag {
            Tag::JpegTables(data) => {
                tables = data;
                continue;
            }
            Tag::DefineBitsLossless(b) => (b.id, decode_lossless(b)),
            Tag::DefineBits { id, jpeg_data } => {
                (*id, decode_encoded(&[tables, jpeg_data].concat(), None))
            }
            Tag::DefineBitsJpeg2 { id, jpeg_data } => (*id, decode_encoded(jpeg_data, None)),
            Tag::DefineBitsJpeg3(b) => (b.id, decode_encoded(b.data, Some(b.alpha_data))),
            _ => continue,
        };
        if let Some(image) = image {
            images.insert(id, image);
        }
    }
    images
}

/// Decode an embedded JPEG (or PNG/GIF) with an optional zlib alpha plane.
fn decode_encoded(data: &[u8], alpha: Option<&[u8]>) -> Option<BitmapImage> {
    use std::io::Read;
    // Old Flash files put a stray end/start marker pair ahead of, or between,
    // the tables and the picture.
    let clean;
    let data = if data.windows(4).any(|w| w == [0xFF, 0xD9, 0xFF, 0xD8]) {
        let mut out = Vec::with_capacity(data.len());
        let mut i = 0;
        while i < data.len() {
            if data[i..].starts_with(&[0xFF, 0xD9, 0xFF, 0xD8]) {
                i += 4;
            } else {
                out.push(data[i]);
                i += 1;
            }
        }
        if !out.starts_with(&[0xFF, 0xD8]) {
            out.splice(0..0, [0xFF, 0xD8]);
        }
        clean = out;
        &clean[..]
    } else {
        data
    };
    let img = image::load_from_memory(data).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    let mut rgba = img.into_raw();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        for c in &mut px[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
    if let Some(alpha) = alpha.filter(|a| !a.is_empty()) {
        let mut plane = Vec::new();
        if flate2::read::ZlibDecoder::new(alpha).read_to_end(&mut plane).is_ok() {
            // The colours of these are premultiplied already.
            for (px, a) in rgba.chunks_exact_mut(4).zip(plane) {
                px[3] = a;
                for c in &mut px[..3] {
                    *c = (*c).min(a);
                }
            }
        }
    }
    Some(BitmapImage {
        width,
        height,
        rgba,
    })
}

/// Import an SWF (possibly encrypted) into Zapper's clip format.
pub fn import_clip(id: &str, data: &[u8]) -> anyhow::Result<Clip> {
    import(id, data, Purpose::Still)
}

/// Import a part of a modular character: clothes, a head part or a set of
/// limbs. Frames cover nested animation, and `exports` holds the drawings the
/// original looked up by name.
pub fn import_part(id: &str, data: &[u8]) -> anyhow::Result<Clip> {
    import(id, data, Purpose::Part)
}

/// Import an action of a modular character. Its frames have a [`Mark::Slot`]
/// wherever one of the character's own parts belongs.
pub fn import_rig(id: &str, data: &[u8]) -> anyhow::Result<Clip> {
    import(id, data, Purpose::Rig)
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Still,
    Whole,
    Part,
    Rig,
}

/// Like [`import_clip`], for art that is drawn as a whole: props, effects and
/// ready-made characters.
///
/// Many of these have a one-frame main timeline with the animation in a nested
/// clip. Flash plays nested clips on their own, so `frames` is extended here to
/// cover the nested animation instead of freezing on the first frame.
pub fn import_animated_clip(id: &str, data: &[u8]) -> anyhow::Result<Clip> {
    import(id, data, Purpose::Whole)
}

fn import(id: &str, data: &[u8], purpose: Purpose) -> anyhow::Result<Clip> {
    let bytes = decrypt_asset_owned(data)?;
    let buf = swf::decompress_swf(&bytes[..])
        .map_err(|e| anyhow::anyhow!("decompress {}: {e}", id))?;
    let mut parsed = swf::parse_swf(&buf).map_err(|e| anyhow::anyhow!("parse {}: {e}", id))?;

    let stage = parsed.header.stage_size();
    let bounds = [
        stage.x_min.to_pixels() as f32,
        stage.y_min.to_pixels() as f32,
        stage.x_max.to_pixels() as f32,
        stage.y_max.to_pixels() as f32,
    ];
    let frame_rate = parsed.header.frame_rate().to_f32().max(1.0);
    let stop_frame = detect_stop_frame(&parsed.tags);

    // Consume the parsed tags and detach their lifetimes from `buf`.
    //
    // SAFETY: every borrowed byte lives inside `buf`, which outlives the
    // importer and the constructed clip in this function; nothing `Tag<'static>`
    // escapes this function, so this is sound.
    let mut tags: Vec<Tag<'static>> = Vec::with_capacity(parsed.tags.len());
    for tag in parsed.tags.drain(..) {
        tags.push(unsafe { std::mem::transmute(tag) });
    }

    let rig = purpose == Purpose::Rig;
    let slots = if rig { body_slots(&tags) } else { HashMap::new() };
    let mut importer = Importer {
        rig,
        part: purpose == Purpose::Part,
        slots,
        symbols: HashMap::new(),
        fonts: HashMap::new(),
        ops_cache: HashMap::new(),
        node_cache: HashMap::new(),
        placements_cache: HashMap::new(),
        shape_cache: HashMap::new(),
        cycle_cache: HashMap::new(),
    };
    let images = decode_images(&tags);
    let root_tags = register_definitions(tags, &mut importer.symbols, &mut importer.fonts);

    // Root labels and frame count.
    let encoding = swf::SwfStr::encoding_for_version(parsed.header.version());
    let mut labels = BTreeMap::new();
    let mut show_frames = 0u32;
    for tag in &root_tags {
        match tag {
            Tag::FrameLabel(l) => {
                let name = l.label.to_string_lossy(encoding);
                if !name.is_empty() {
                    labels.entry(name).or_insert(show_frames);
                }
            }
            Tag::ShowFrame => show_frames += 1,
            _ => {}
        }
    }
    let mut total_frames = show_frames.clamp(1, 2048);
    if purpose != Purpose::Still && total_frames == 1 {
        for p in run_timeline(&root_tags, 0) {
            total_frames = combined_cycle(total_frames, importer.cycle(p.character_id));
        }
        total_frames = total_frames.min(2048);
    }

    let has_flip = run_timeline(&root_tags, 0)
        .iter()
        .any(|p| p.name.as_deref() == Some(FLIPPED_ART));
    let (frames, nodes) = importer.flatten_root(&root_tags, total_frames, FLIPPED_ART, purpose == Purpose::Whole);
    let flipped = has_flip.then(|| {
        let (frames, nodes) = importer.flatten_root(&root_tags, total_frames, "theChar", false);
        Box::new(FlippedArt { frames, nodes })
    });

    // Exported symbol classes (facial parts and other library items).
    let mut exports = Vec::new();
    let mut seen_exports: BTreeMap<String, u16> = BTreeMap::new();
    for tag in &root_tags {
        if let Tag::SymbolClass(links) = tag {
            for link in links {
                let class_name = link.class_name.to_string_lossy(encoding);
                if class_name.is_empty()
                    || link.id == 0
                    || seen_exports.contains_key(&class_name)
                    || !importer.is_sprite(link.id)
                    || rig
                    // Pieces of other drawings, never used on their own.
                    || (purpose == Purpose::Part && class_name.contains("_fla."))
                {
                    continue;
                }
                seen_exports.insert(class_name.clone(), link.id);
                let nf = if purpose == Purpose::Part {
                    importer.cycle(link.id)
                } else {
                    importer.sprite_frames(link.id).unwrap_or(1)
                };
                let nf = nf.clamp(1, 512);
                let pair = ["eye", "glasses"].iter().any(|p| class_name.starts_with(p));
                let mut sym_frames = Vec::with_capacity(nf as usize);
                let mut sym_nodes = Vec::with_capacity(nf as usize);
                for f in 0..nf {
                    if pair {
                        sym_frames.push(importer.symbol_frame(link.id, f));
                    } else {
                        let ops = importer.sprite_frame(link.id, f);
                        sym_frames.push(ClipFrame { ops: (*ops).clone(), pieces: Vec::new() });
                    }
                    let mut map = BTreeMap::new();
                    importer.collect_nodes(link.id, f, Mat::IDENTITY, 8, &mut map);
                    sym_nodes.push(map);
                }
                let root_xform = run_timeline(&root_tags, 0)
                    .into_iter()
                    .find(|p| p.character_id == link.id)
                    .map(|p| p.matrix);
                exports.push(ClipSymbol {
                    class_name,
                    character_id: link.id,
                    frame_count: nf,
                    frames: sym_frames,
                    nodes: sym_nodes,
                    root_xform,
                });
            }
        }
    }

    Ok(Clip {
        id: id.to_string(),
        frame_rate,
        frame_count: total_frames,
        bounds,
        frames,
        labels,
        nodes,
        exports,
        images,
        stop_frame,
        flipped,
    })
}

/// Symbols that are places for a body part, with the kind of part and the name
/// of the drawing. The file says so through the class each symbol is based on:
/// `body` is based on `anifire.core.GoUpper`.
fn body_slots(tags: &[Tag<'_>]) -> HashMap<u16, (String, String)> {
    use swf::avm2::{read::Reader, types::Multiname};
    let mut based_on: HashMap<String, String> = HashMap::new();
    let mut names = Vec::new();
    for tag in tags {
        let code = match tag {
            Tag::DoAbc(data) => *data,
            Tag::DoAbc2(abc) => abc.data,
            Tag::SymbolClass(links) => {
                let encoding = swf::SwfStr::encoding_for_version(9);
                names.extend(links.iter().map(|l| (l.id, l.class_name.to_string_lossy(encoding))));
                continue;
            }
            _ => continue,
        };
        let Ok(file) = Reader::new(code).read() else {
            continue;
        };
        let pool = &file.constant_pool;
        let name = |index: u32| -> Option<String> {
            let Multiname::QName { name, .. } = pool.multinames.get(index.checked_sub(1)? as usize)?
            else {
                return None;
            };
            let text = pool.strings.get(name.0.checked_sub(1)? as usize)?;
            Some(String::from_utf8_lossy(text).into_owned())
        };
        for class in &file.instances {
            if let (Some(own), Some(base)) = (name(class.name.0), name(class.super_name.0)) {
                based_on.insert(own, base);
            }
        }
    }
    names
        .into_iter()
        .filter_map(|(id, name)| {
            let base = based_on.get(&name).filter(|b| b.starts_with("Go"))?;
            let kind = if base.contains("Hand") { "GoHands" } else { base };
            Some((id, (kind.to_string(), name)))
        })
        .collect()
}

/// Scan the SWF's ActionScript bytecode for an `addFrameScript(..., stop)`
/// that halts the clip on its last frame.
///
/// GoAnimate action clips author this with a string label such as `frame60`
/// plus a `stop` function name. Looping actions instead contain
/// `gotoAndPlay`, so no stop frame is reported.
fn detect_stop_frame(tags: &[Tag<'_>]) -> Option<u32> {
    fn strings_from_abc(data: &[u8], out: &mut Vec<String>) {
        let mut cur = String::new();
        for &b in data {
            if b.is_ascii_graphic() || b == b' ' || b == b'.' {
                cur.push(b as char);
            } else {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    fn scan(tags: &[Tag<'_>], out: &mut Vec<String>) {
        for tag in tags {
            match tag {
                Tag::DoAbc(data) => strings_from_abc(data, out),
                Tag::DoAbc2(abc) => strings_from_abc(abc.data, out),
                Tag::DefineSprite(s) => scan(&s.tags, out),
                _ => {}
            }
        }
    }
    let mut strings = Vec::new();
    scan(tags, &mut strings);
    if strings.iter().any(|s| s.contains("gotoAndPlay")) {
        return None;
    }
    if !strings.iter().any(|s| s == "stop") {
        return None;
    }
    let mut stop = None;
    for s in &strings {
        if let Some(rest) = s.strip_prefix("frame") {
            if let Ok(n) = rest.parse::<u32>() {
                if n > 0 {
                    stop = Some(stop.map_or(n - 1, |m: u32| m.max(n - 1)));
                }
            }
        }
    }
    stop
}

// ---------------------------------------------------------------------------
// Clip cache
// ---------------------------------------------------------------------------

struct CacheEntry {
    clip: Arc<Clip>,
    mtime: std::time::SystemTime,
}

/// Simple LRU-ish cache of imported clips keyed by file path.
#[derive(Default)]
pub struct ClipCache {
    entries: Mutex<HashMap<PathBuf, CacheEntry>>,
    order: Mutex<Vec<PathBuf>>,
    max: usize,
}

impl ClipCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            order: Mutex::new(Vec::new()),
            max: max_entries.max(8),
        }
    }

    pub fn load(&self, path: &Path) -> anyhow::Result<Arc<Clip>> {
        self.load_with(path, import_clip)
    }

    /// Load through [`import_animated_clip`].
    ///
    /// A path must always be loaded the same way, since it is the cache key.
    pub fn load_animated(&self, path: &Path) -> anyhow::Result<Arc<Clip>> {
        self.load_with(path, import_animated_clip)
    }

    /// Load through [`import_part`].
    pub fn load_part(&self, path: &Path) -> anyhow::Result<Arc<Clip>> {
        self.load_with(path, import_part)
    }

    /// Load through [`import_rig`].
    pub fn load_rig(&self, path: &Path) -> anyhow::Result<Arc<Clip>> {
        self.load_with(path, import_rig)
    }

    fn load_with(
        &self,
        path: &Path,
        import: fn(&str, &[u8]) -> anyhow::Result<Clip>,
    ) -> anyhow::Result<Arc<Clip>> {
        let mtime = std::fs::metadata(path)?.modified()?;
        {
            let entries = self.entries.lock().unwrap();
            if let Some(e) = entries.get(path) {
                if e.mtime == mtime {
                    return Ok(e.clip.clone());
                }
            }
        }
        let data = std::fs::read(path)?;
        let clip = import(
            &path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            &data,
        )?;
        let clip = Arc::new(clip);
        {
            let mut entries = self.entries.lock().unwrap();
            entries.insert(
                path.to_path_buf(),
                CacheEntry {
                    clip: clip.clone(),
                    mtime,
                },
            );
        }
        {
            let mut order = self.order.lock().unwrap();
            order.push(path.to_path_buf());
            while order.len() > self.max {
                let victim = order.remove(0);
                self.entries.lock().unwrap().remove(&victim);
            }
        }
        Ok(clip)
    }

    pub fn len(&self) -> usize {
        self.entries.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.lock().unwrap().is_empty()
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
        self.order.lock().unwrap().clear();
    }
}

/// Resolve and import a cc_store component clip.
pub fn load_component_clip(
    store: &crate::store::AssetStore,
    cache: &ClipCache,
    cc_theme: &str,
    category: &str,
    component_id: &str,
    state_file: &str,
    nested: bool,
) -> anyhow::Result<Arc<Clip>> {
    let path = store.resolve_cc_component(cc_theme, category, component_id, state_file, nested);
    cache.load(&path)
}

/// Quick statistics about an SWF; used by the asset indexer and CLI.
pub fn probe_clip(path: &Path) -> anyhow::Result<(u32, u32)> {
    let data = std::fs::read(path)?;
    let bytes = decrypt_asset_owned(&data)?;
    let buf = swf::decompress_swf(&bytes[..])?;
    let parsed = swf::parse_swf(&buf)?;
    Ok((
        parsed.header.num_frames() as u32,
        (parsed.header.stage_size().x_max.to_pixels()
            - parsed.header.stage_size().x_min.to_pixels()) as u32,
    ))
}

/// Extract the solid colors referenced by a clip (diagnostics helper).
pub fn clip_colors(clip: &Clip) -> Vec<String> {
    let mut out = Vec::new();
    for f in &clip.frames {
        for op in &f.ops {
            if let Some(Fill::Solid(c)) = &op.fill {
                let hex = zapper_core::color_hex(*c);
                if !out.contains(&hex) {
                    out.push(hex);
                }
            }
        }
    }
    out
}

/// Audio extracted from a legacy sound SWF.
#[derive(Clone, Debug)]
pub struct ExtractedSound {
    /// Container extension for the payload (`mp3`, `wav`).
    pub extension: &'static str,
    pub data: Vec<u8>,
    pub sample_rate: u32,
    pub stereo: bool,
}

/// Extract the first `DefineSound` tag from an (optionally encrypted) SWF.
///
/// Classic Wrapper: Offline sound assets are tiny SWFs wrapping one MP3
/// sample. The MP3 payload is prefixed with Flash's two-byte seek header,
/// which must be dropped before FFmpeg sees it.
pub fn extract_sound(data: &[u8]) -> anyhow::Result<Option<ExtractedSound>> {
    let bytes = decrypt_asset_owned(data)?;
    let buf = swf::decompress_swf(&bytes[..])
        .map_err(|e| anyhow::anyhow!("decompress sound swf: {e}"))?;
    let parsed = swf::parse_swf(&buf).map_err(|e| anyhow::anyhow!("parse sound swf: {e}"))?;
    for tag in parsed.tags {
        if let swf::Tag::DefineSound(sound) = tag {
            match sound.format.compression {
                swf::AudioCompression::Mp3 => {
                    let mut payload = sound.data;
                    if payload.len() > 2 {
                        payload = &payload[2..];
                    }
                    return Ok(Some(ExtractedSound {
                        extension: "mp3",
                        data: payload.to_vec(),
                        sample_rate: sound.format.sample_rate as u32,
                        stereo: sound.format.is_stereo,
                    }));
                }
                swf::AudioCompression::Uncompressed => {
                    let wav = pcm_to_wav(
                        sound.data,
                        sound.format.sample_rate as u32,
                        sound.format.is_stereo,
                        sound.format.is_16_bit,
                    );
                    return Ok(Some(ExtractedSound {
                        extension: "wav",
                        data: wav,
                        sample_rate: sound.format.sample_rate as u32,
                        stereo: sound.format.is_stereo,
                    }));
                }
                _ => {
                    // ADPCM/Nellymoser/AAC are uncommon in the classic store;
                    // report the format instead of emitting corrupt audio.
                    anyhow::bail!(
                        "unsupported SWF sound compression {:?}",
                        sound.format.compression
                    );
                }
            }
        }
    }
    Ok(None)
}

fn pcm_to_wav(data: &[u8], sample_rate: u32, stereo: bool, is_16_bit: bool) -> Vec<u8> {
    let channels = if stereo { 2u16 } else { 1u16 };
    let bits = if is_16_bit { 16u16 } else { 8u16 };
    let block_align = channels * (bits / 8);
    let byte_rate = sample_rate * block_align as u32;
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

#[cfg(test)]
mod bitmap_tests {
    use super::*;
    use std::io::Write;

    /// The file stores the palette size minus one.
    #[test]
    fn palette_images_keep_their_last_colour_and_alignment() {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        // Three colours, then two rows of three pixels padded to four bytes.
        z.write_all(&[255, 0, 0, 0, 255, 0, 0, 0, 255]).unwrap();
        z.write_all(&[0, 1, 2, 0, 2, 1, 0, 0]).unwrap();
        let image = decode_lossless(&swf::DefineBitsLossless {
            version: 1,
            id: 1,
            format: swf::BitmapFormat::ColorMap8 { num_colors: 2 },
            width: 3,
            height: 2,
            data: z.finish().unwrap().into(),
        })
        .unwrap();
        let (r, g, b) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]);
        assert_eq!(image.rgba, [r, g, b, b, g, r].concat());
    }
}
