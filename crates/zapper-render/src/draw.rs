//! Low-level vector drawing for Zapper's own display list.
//!
//! Consumes the flattened [`DrawOp`] representation produced by the SWF
//! importer. Nothing here knows about Flash: paths, fills, strokes and
//! transforms are plain geometry.
//!
//! Gradient / bitmap coordinate contract (matches Ruffle's `swf_to_gl_matrix`):
//! * The SWF gradient matrix maps *gradient space* to shape-local pixels.
//! * Flash's gradient space spans `±16384` units along each axis; with the
//!   importer's twips→pixel conversion that is `±819.2` shape-local pixels.
//! * Therefore a linear gradient's 0/1 stops sit at
//!   `origin ∓ 819.2 * (a, b)`.
//! * A radial gradient's unit circle maps through
//!   `translate(origin) · scale(819.2) · linear(matrix)`.

use std::collections::BTreeMap;

use anyhow::Result;
use tiny_skia::{
    Color as SkColor, FillRule, FilterQuality, LineCap, LineJoin, LinearGradient, Paint, Path,
    PathBuilder, Pattern, Pixmap, Point, RadialGradient, SpreadMode, Stroke as SkStroke,
    Transform,
};
use zapper_assets::swf_import::{
    BitmapImage, Clip, DrawOp, Fill, GradientFill, Mat, PathSeg, Stroke,
};

/// Half the extent of Flash gradient space, in shape-local pixels.
pub const GRADIENT_HALF_EXTENT: f32 = 819.2;

/// Resolved semantic colors for one character.
#[derive(Clone, Debug, Default)]
pub struct Palette {
    /// Role name → final RGBA.
    pub roles: BTreeMap<String, [u8; 4]>,
    /// Authored placeholder RGB (packed `0xRRGGBB`) → final RGBA.
    pub placeholders: BTreeMap<u32, [u8; 4]>,
}

impl Palette {
    pub fn set_role(&mut self, role: impl Into<String>, color: [u8; 4]) {
        self.roles.insert(role.into(), color);
    }

    pub fn set_placeholder(&mut self, rgb: [u8; 3], color: [u8; 4]) {
        self.placeholders.insert(pack(rgb), color);
    }

    /// Build the palette for a theme character from the catalog's color slots.
    pub fn for_character(catalog: &zapper_core::ThemeCatalog, character: &zapper_core::Character) -> Self {
        let mut palette = Palette::default();
        for slot in &catalog.colors {
            let color = character.color(&slot.role);
            palette.roles.insert(slot.role.clone(), color);
            if let Some(ph) = slot.placeholder.as_deref().and_then(zapper_core::parse_hex) {
                palette.placeholders.insert(pack([ph[0], ph[1], ph[2]]), color);
            }
        }
        // Roles without a catalog slot still fall back to the classic defaults.
        for (role, _, hex) in zapper_core::COLOR_ROLES {
            if !palette.roles.contains_key(*role) {
                if let Some(c) = zapper_core::parse_hex(hex) {
                    palette.roles.insert((*role).to_string(), c);
                }
            }
        }
        palette
    }

    /// Resolve one authored color to its final color.
    pub fn resolve(&self, src: [u8; 4], role: Option<&str>) -> [u8; 4] {
        if let Some(role) = role {
            if let Some(dst) = self.roles.get(role) {
                return [dst[0], dst[1], dst[2], scale_alpha(src[3], dst[3])];
            }
        }
        if let Some(dst) = self.placeholders.get(&pack([src[0], src[1], src[2]])) {
            return [dst[0], dst[1], dst[2], scale_alpha(src[3], dst[3])];
        }
        src
    }
}

fn pack(rgb: [u8; 3]) -> u32 {
    ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32
}

fn scale_alpha(src: u8, dst_alpha: u8) -> u8 {
    ((src as u32 * dst_alpha as u32 + 127) / 255) as u8
}

/// Convert an importer matrix into a tiny-skia transform.
pub fn to_transform(m: Mat) -> Transform {
    Transform::from_row(m.a, m.b, m.c, m.d, m.tx, m.ty)
}

fn mat_from(x: Transform) -> Mat {
    Mat {
        a: x.sx,
        b: x.ky,
        c: x.kx,
        d: x.sy,
        tx: x.tx,
        ty: x.ty,
    }
}

pub fn compose(parent: Mat, child: Mat) -> Mat {
    parent * child
}

fn sk_color(c: [u8; 4], extra_alpha: f32) -> Option<SkColor> {
    let a = (c[3] as f32 / 255.0) * extra_alpha.clamp(0.0, 1.0);
    SkColor::from_rgba(
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        a,
    )
}

/// Build a tiny-skia path from one importer contour.
pub fn build_path(segs: &[PathSeg]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for seg in segs {
        match *seg {
            PathSeg::Move(x, y) => pb.move_to(x, y),
            PathSeg::Line(x, y) => pb.line_to(x, y),
            PathSeg::Quad(cx, cy, x, y) => pb.quad_to(cx, cy, x, y),
            PathSeg::Close => pb.close(),
        }
    }
    pb.finish()
}

/// Draw one clip frame with an external character/stage transform.
pub fn draw_clip(
    canvas: &mut Pixmap,
    clip: &Clip,
    frame: usize,
    xform: Mat,
    alpha: f32,
    palette: &Palette,
) {
    draw_clip_inner(canvas, clip, frame, xform, Mat::IDENTITY, alpha, palette);
}

/// Like [`draw_clip`], with a transform applied between each op's placement
/// and its geometry.
pub fn draw_clip_inner(
    canvas: &mut Pixmap,
    clip: &Clip,
    frame: usize,
    xform: Mat,
    inner: Mat,
    alpha: f32,
    palette: &Palette,
) {
    if clip.frames.is_empty() {
        return;
    }
    let frame = frame.min(clip.frames.len() - 1);
    draw_ops_inner(
        canvas,
        &clip.frames[frame].ops,
        &clip.images,
        xform,
        inner,
        alpha,
        palette,
    );
}

/// Draw one exported symbol frame (eyes, eyebrows, hair, ...).
pub fn draw_symbol(
    canvas: &mut Pixmap,
    clip: &Clip,
    class_name: &str,
    frame: usize,
    xform: Mat,
    alpha: f32,
    palette: &Palette,
) -> bool {
    draw_symbol_inner(
        canvas,
        clip,
        class_name,
        frame,
        xform,
        Mat::IDENTITY,
        alpha,
        palette,
    )
}

/// Like [`draw_symbol`], with a transform applied between each op's placement
/// and its geometry.
#[allow(clippy::too_many_arguments)]
pub fn draw_symbol_inner(
    canvas: &mut Pixmap,
    clip: &Clip,
    class_name: &str,
    frame: usize,
    xform: Mat,
    inner: Mat,
    alpha: f32,
    palette: &Palette,
) -> bool {
    let Some(symbol) = clip.export(class_name) else {
        return false;
    };
    if symbol.frames.is_empty() {
        return false;
    }
    let frame = if symbol.frames.len() > 1 {
        frame % symbol.frames.len()
    } else {
        0
    };
    draw_ops_inner(
        canvas,
        &symbol.frames[frame].ops,
        &clip.images,
        xform,
        inner,
        alpha,
        palette,
    );
    true
}

/// Draw a list of ops in shape-local space.
pub fn draw_ops(
    canvas: &mut Pixmap,
    ops: &[DrawOp],
    images: &BTreeMap<u16, BitmapImage>,
    xform: Mat,
    alpha: f32,
    palette: &Palette,
) {
    draw_ops_inner(
        canvas,
        ops,
        images,
        xform,
        Mat::IDENTITY,
        alpha,
        palette,
    );
}

/// Like [`draw_ops`], with an extra transform applied to each op after its
/// own placement matrix. Pair components (eyes, eyebrows) scale their two
/// halves around each child's origin, which this reproduces.
#[allow(clippy::too_many_arguments)]
pub fn draw_ops_inner(
    canvas: &mut Pixmap,
    ops: &[DrawOp],
    images: &BTreeMap<u16, BitmapImage>,
    xform: Mat,
    inner: Mat,
    alpha: f32,
    palette: &Palette,
) {
    for op in ops {
        let effective = xform * op.matrix * inner;
        let Some(path) = build_path(&op.path) else {
            continue;
        };
        let Some(path) = path.transform(to_transform(effective)) else {
            continue;
        };
        let op_alpha = alpha * op.alpha;
        if let Some(fill) = &op.fill {
            match fill {
                Fill::Bitmap { image_id, matrix } => {
                    draw_bitmap_fill(
                        canvas,
                        &path,
                        *image_id,
                        *matrix,
                        images,
                        effective,
                        op_alpha,
                    );
                }
                _ => {
                    if let Some(paint) =
                        paint_for_fill(fill, op.role.as_deref(), op_alpha, palette, effective)
                    {
                        canvas.fill_path(
                            &path,
                            &paint,
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
        }
        if let Some(stroke) = &op.stroke {
            draw_stroke(canvas, &path, stroke, effective, op_alpha, op.role.as_deref(), palette);
        }
    }
}

fn draw_stroke(
    canvas: &mut Pixmap,
    path: &Path,
    stroke: &Stroke,
    effective: Mat,
    alpha: f32,
    role: Option<&str>,
    palette: &Palette,
) {
    let color = palette.resolve(stroke.color, role);
    let Some(color) = sk_color(color, alpha) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let width = (stroke.width * effective.scale_factor()).max(0.35);
    let sk = SkStroke {
        width,
        miter_limit: 4.0,
        line_cap: if stroke.cap_round {
            LineCap::Round
        } else {
            LineCap::Butt
        },
        line_join: if stroke.join_round {
            LineJoin::Round
        } else {
            LineJoin::Miter
        },
        ..Default::default()
    };
    canvas.stroke_path(path, &paint, &sk, Transform::identity(), None);
}

fn paint_for_fill(
    fill: &Fill,
    role: Option<&str>,
    alpha: f32,
    palette: &Palette,
    effective: Mat,
) -> Option<Paint<'static>> {
    match fill {
        Fill::Solid(c) => {
            let mut paint = Paint::default();
            paint.set_color(sk_color(palette.resolve(*c, role), alpha)?);
            paint.anti_alias = true;
            Some(paint)
        }
        Fill::Gradient(g) => gradient_paint(g, role, alpha, palette, effective),
        Fill::Bitmap { .. } => None,
    }
}

fn gradient_paint(
    g: &GradientFill,
    role: Option<&str>,
    alpha: f32,
    palette: &Palette,
    effective: Mat,
) -> Option<Paint<'static>> {
    if g.stops.len() < 2 {
        return None;
    }
    let stops: Vec<_> = g
        .stops
        .iter()
        .filter_map(|(ratio, c)| {
            let c = palette.resolve(*c, role);
            sk_color(c, alpha).map(|c| tiny_skia::GradientStop::new(*ratio, c))
        })
        .collect();
    if stops.len() < 2 {
        return None;
    }
    let spread = SpreadMode::Pad;
    let origin = Mat {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: g.matrix.tx,
        ty: g.matrix.ty,
    };
    let shader = if g.radial {
        // Unit circle → shape-local ellipse, then out to canvas space.
        let ellipse = origin
            * Mat {
                a: g.matrix.a * GRADIENT_HALF_EXTENT,
                b: g.matrix.b * GRADIENT_HALF_EXTENT,
                c: g.matrix.c * GRADIENT_HALF_EXTENT,
                d: g.matrix.d * GRADIENT_HALF_EXTENT,
                tx: 0.0,
                ty: 0.0,
            };
        let to_canvas = to_transform(effective * ellipse);
        if g.focal.abs() > 0.0001 {
            RadialGradient::new(
                Point::from_xy(g.focal, 0.0),
                Point::from_xy(0.0, 0.0),
                1.0,
                stops,
                spread,
                to_canvas,
            )
        } else {
            RadialGradient::new(
                Point::from_xy(0.0, 0.0),
                Point::from_xy(0.0, 0.0),
                1.0,
                stops,
                spread,
                to_canvas,
            )
        }
    } else {
        let start = Mat {
            tx: g.matrix.tx - g.matrix.a * GRADIENT_HALF_EXTENT,
            ty: g.matrix.ty - g.matrix.b * GRADIENT_HALF_EXTENT,
            ..Mat::IDENTITY
        };
        let end = Mat {
            tx: g.matrix.tx + g.matrix.a * GRADIENT_HALF_EXTENT,
            ty: g.matrix.ty + g.matrix.b * GRADIENT_HALF_EXTENT,
            ..Mat::IDENTITY
        };
        let start = effective.apply(start.tx, start.ty);
        let end = effective.apply(end.tx, end.ty);
        LinearGradient::new(
            Point::from_xy(start.0, start.1),
            Point::from_xy(end.0, end.1),
            stops,
            spread,
            Transform::identity(),
        )
    };
    let mut paint = Paint::default();
    paint.shader = shader?;
    paint.anti_alias = true;
    Some(paint)
}

fn draw_bitmap_fill(
    canvas: &mut Pixmap,
    path: &Path,
    image_id: u16,
    matrix: Mat,
    images: &BTreeMap<u16, BitmapImage>,
    effective: Mat,
    alpha: f32,
) {
    let Some(image) = images.get(&image_id) else {
        return;
    };
    let Some(pixmap) = pixmap_from_rgba(image.width, image.height, &image.rgba) else {
        return;
    };
    // Bitmap pixel coordinates → shape-local pixels, then to canvas.
    let bitmap_space = Mat {
        a: matrix.a / 20.0,
        b: matrix.b / 20.0,
        c: matrix.c / 20.0,
        d: matrix.d / 20.0,
        tx: matrix.tx,
        ty: matrix.ty,
    };
    let to_canvas = to_transform(effective * bitmap_space);
    let shader = Pattern::new(
        pixmap.as_ref(),
        SpreadMode::Pad,
        FilterQuality::Bilinear,
        alpha.clamp(0.0, 1.0),
        to_canvas,
    );
    let mut paint = Paint::default();
    paint.shader = shader;
    paint.anti_alias = true;
    canvas.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
}

/// Bounds of a list of ops after applying `xform` (canvas space).
pub fn ops_bounds(ops: &[DrawOp], xform: Mat) -> Option<(f32, f32, f32, f32)> {
    ops_bounds_inner(ops, xform, Mat::IDENTITY)
}

/// Bounds of a list of ops after applying `xform` and a per-op `inner`.
pub fn ops_bounds_inner(
    ops: &[DrawOp],
    xform: Mat,
    inner: Mat,
) -> Option<(f32, f32, f32, f32)> {
    let mut lo = (f32::INFINITY, f32::INFINITY);
    let mut hi = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut any = false;
    for op in ops {
        let m = xform * op.matrix * inner;
        for seg in &op.path {
            let pts: &[(f32, f32)] = match seg {
                PathSeg::Move(x, y) | PathSeg::Line(x, y) => &[(*x, *y)],
                PathSeg::Quad(cx, cy, x, y) => &[(*cx, *cy), (*x, *y)],
                PathSeg::Close => &[],
            };
            for &(x, y) in pts {
                let (x, y) = m.apply(x, y);
                lo.0 = lo.0.min(x);
                lo.1 = lo.1.min(y);
                hi.0 = hi.0.max(x);
                hi.1 = hi.1.max(y);
                any = true;
            }
        }
    }
    any.then_some((lo.0, lo.1, hi.0, hi.1))
}

/// Decode a JPEG/PNG into a premultiplied pixmap.
pub fn load_image(path: &std::path::Path) -> Result<Pixmap> {
    let img = image::open(path)
        .map_err(|e| anyhow::anyhow!("decode {}: {e}", path.display()))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let size = tiny_skia::IntSize::from_wh(w, h)
        .ok_or_else(|| anyhow::anyhow!("invalid image size {w}x{h}"))?;
    let mut data = img.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
        px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
    }
    Pixmap::from_vec(data, size).ok_or_else(|| anyhow::anyhow!("pixmap allocation failed"))
}

/// Premultiplied pixmap from straight RGBA bytes.
pub fn pixmap_from_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Pixmap> {
    let size = tiny_skia::IntSize::from_wh(width, height)?;
    if rgba.len() != (width * height * 4) as usize {
        return None;
    }
    let mut data = rgba.to_vec();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
        px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
    }
    Pixmap::from_vec(data, size)
}

#[allow(dead_code)]
fn _unused(x: Transform) -> Mat {
    mat_from(x)
}
