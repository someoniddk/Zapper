//! Grouped art: masks, and layers with filters or blending.
//!
//! The importer describes groups with [`Mark`] entries in the draw list. This
//! module walks such a list and draws it; single paths are drawn by
//! [`crate::draw`].

use std::collections::BTreeMap;

use rayon::prelude::*;
use tiny_skia::{BlendMode, FillRule, Mask, Pixmap, PixmapPaint, Transform};
use zapper_assets::swf_import::{
    group_end, BitmapImage, DrawOp, LayerBlend, LayerFilter, LayerStyle, Mark, Mat,
};

use crate::draw::{build_path, draw_op, ops_bounds, to_transform, Palette};

/// Part of a drawing: art from one clip, and where it goes.
#[derive(Clone, Copy)]
pub struct Section<'a> {
    pub ops: &'a [DrawOp],
    pub images: &'a BTreeMap<u16, BitmapImage>,
    pub xform: Mat,
    pub alpha: f32,
    /// Colours for this art alone, instead of those of the whole drawing.
    pub palette: Option<&'a Palette>,
}

impl<'a> Section<'a> {
    pub fn new(ops: &'a [DrawOp], images: &'a BTreeMap<u16, BitmapImage>, xform: Mat) -> Self {
        Self {
            ops,
            images,
            xform,
            alpha: 1.0,
            palette: None,
        }
    }
}

struct Item<'a> {
    op: &'a DrawOp,
    section: usize,
}

struct Painter<'a> {
    sections: &'a [Section<'a>],
    alpha: f32,
    palette: &'a Palette,
}

/// Draw sections as one picture. A group opened in one section may close in a
/// later one, so a character's outline goes around its body and head together.
pub fn draw_sections(canvas: &mut Pixmap, sections: &[Section], alpha: f32, palette: &Palette) {
    let painter = Painter {
        sections,
        alpha,
        palette,
    };
    let items: Vec<Item> = sections
        .iter()
        .enumerate()
        .flat_map(|(section, s)| s.ops.iter().map(move |op| Item { op, section }))
        .collect();
    let strips = rayon::current_num_threads().min(canvas.height() as usize / 64);
    if items.len() < 16 || canvas.width() < 400 || strips < 2 {
        painter.draw(canvas, (0, 0), &items, None);
        return;
    }
    // Large pictures are drawn in strips, all at the same time.
    let width = canvas.width();
    let rows = canvas.height().div_ceil(strips as u32);
    let row_bytes = width as usize * 4;
    let strips = canvas.data_mut().par_chunks_mut(rows as usize * row_bytes);
    strips.enumerate().for_each(|(i, data)| {
        let height = (data.len() / row_bytes) as u32;
        let mut strip = Pixmap::new(width, height).expect("not empty");
        strip.data_mut().copy_from_slice(data);
        painter.draw(&mut strip, (0, i as i32 * rows as i32), &items, None);
        data.copy_from_slice(strip.data());
    });
}

/// Like [`group_end`], for a list spread over sections.
fn end_of(items: &[Item], start: usize) -> (usize, usize) {
    let mut depth = 0;
    let mut apply = start;
    for (i, item) in items.iter().enumerate().skip(start) {
        match item.op.mark {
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
    (apply, items.len())
}

impl Painter<'_> {
    /// Draw `items` on a canvas whose corner is at `origin`.
    fn draw(&self, canvas: &mut Pixmap, origin: (i32, i32), items: &[Item], mask: Option<&Mask>) {
        let mut i = 0;
        while i < items.len() {
            let item = &items[i];
            match &item.op.mark {
                Mark::Draw => {
                    let s = &self.sections[item.section];
                    let m = shifted(origin, s.xform * item.op.matrix);
                    self.one(canvas, item, m, mask, BlendMode::SourceOver);
                }
                Mark::MaskBegin => {
                    let (apply, end) = end_of(items, i);
                    if let Some(shape) = self.mask(canvas, origin, &items[i + 1..apply], mask) {
                        self.draw(canvas, origin, &items[apply + 1..end], Some(&shape));
                    }
                    i = end;
                }
                Mark::LayerBegin(style) => {
                    let (_, end) = end_of(items, i);
                    self.layer(canvas, origin, style, &items[i + 1..end], mask);
                    i = end;
                }
                Mark::FillsBegin => {
                    let (_, end) = end_of(items, i);
                    self.fills(canvas, origin, &items[i + 1..end], mask);
                    i = end;
                }
                // Slots are filled before drawing; an empty one shows nothing.
                Mark::Slot(_) => {}
                Mark::MaskApply | Mark::MaskEnd | Mark::LayerEnd | Mark::FillsEnd => {}
            }
            i += 1;
        }
    }

    /// Draw a single path.
    fn one(&self, canvas: &mut Pixmap, item: &Item, m: Mat, mask: Option<&Mask>, blend: BlendMode) {
        let s = &self.sections[item.section];
        let palette = s.palette.unwrap_or(self.palette);
        draw_op(canvas, item.op, s.images, m, self.alpha * s.alpha, palette, mask, blend);
    }

    fn mask(
        &self,
        canvas: &Pixmap,
        origin: (i32, i32),
        shapes: &[Item],
        outer: Option<&Mask>,
    ) -> Option<Mask> {
        let mut mask = Mask::new(canvas.width(), canvas.height())?;
        let mut any = false;
        for item in shapes {
            if item.op.mark != Mark::Draw || item.op.fill.is_none() {
                continue;
            }
            let s = &self.sections[item.section];
            let m = shifted(origin, s.xform * item.op.matrix);
            if let Some(path) = build_path(&item.op.path) {
                mask.fill_path(&path, FillRule::Winding, true, to_transform(m));
                any = true;
            }
        }
        if let (true, Some(outer)) = (any, outer) {
            for (a, b) in mask.data_mut().iter_mut().zip(outer.data()) {
                *a = (*a as u32 * *b as u32 / 255) as u8;
            }
        }
        any.then_some(mask)
    }

    fn layer(
        &self,
        canvas: &mut Pixmap,
        origin: (i32, i32),
        style: &LayerStyle,
        items: &[Item],
        mask: Option<&Mask>,
    ) {
        let Some(first) = items.first() else {
            return;
        };
        // Filters grow and shrink with the picture.
        let size = self.sections[first.section].xform.scale_factor();
        // Art outside the canvas can still glow into it.
        let reach = style.filters.iter().map(|f| reach(f, size)).sum::<f32>() + 4.0;
        let Some((mut art, (left, top))) = self.sheet(canvas, origin, items, reach) else {
            return;
        };
        self.draw(&mut art, (left, top), items, None);
        for filter in &style.filters {
            apply_filter(&mut art, filter, size);
        }
        let paint = PixmapPaint {
            blend_mode: blend_mode(style.blend),
            ..Default::default()
        };
        let (x, y) = (left - origin.0, top - origin.1);
        canvas.draw_pixmap(x, y, art.as_ref(), &paint, Transform::identity(), mask);
    }
}

impl Painter<'_> {
    /// Draw areas that share edges. Smoothing each edge on its own would let
    /// what is behind shine through along every seam, so measure how much of
    /// each pixel the areas cover together and fill the rest up.
    fn fills(&self, canvas: &mut Pixmap, origin: (i32, i32), items: &[Item], mask: Option<&Mask>) {
        let Some((mut art, corner)) = self.sheet(canvas, origin, items, 1.0) else {
            return;
        };
        let mut cover = art.clone();
        for item in items {
            let s = &self.sections[item.section];
            let m = shifted(corner, s.xform * item.op.matrix);
            self.one(&mut art, item, m, None, BlendMode::SourceOver);
            self.one(&mut cover, item, m, None, BlendMode::Plus);
        }
        for (px, cover) in art.data_mut().chunks_exact_mut(4).zip(cover.data().chunks_exact(4)) {
            let (have, want) = (px[3] as u32, cover[3] as u32);
            if have > 0 && want > have {
                for c in &mut px[..3] {
                    *c = (*c as u32 * want / have).min(want) as u8;
                }
                px[3] = want as u8;
            }
        }
        let (x, y) = (corner.0 - origin.0, corner.1 - origin.1);
        let paint = PixmapPaint::default();
        canvas.draw_pixmap(x, y, art.as_ref(), &paint, Transform::identity(), mask);
    }

    /// An empty picture just large enough for the part of `items` that shows,
    /// and where its corner is.
    fn sheet(
        &self,
        canvas: &Pixmap,
        origin: (i32, i32),
        items: &[Item],
        reach: f32,
    ) -> Option<(Pixmap, (i32, i32))> {
        let (x0, y0, x1, y1) = items
            .iter()
            .filter_map(|item| {
                let s = &self.sections[item.section];
                ops_bounds(std::slice::from_ref(item.op), s.xform)
            })
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))?;
        let (ox, oy) = (origin.0 as f32, origin.1 as f32);
        let left = (x0.max(ox) - reach).floor() as i32;
        let top = (y0.max(oy) - reach).floor() as i32;
        let right = (x1.min(ox + canvas.width() as f32) + reach).ceil() as i32;
        let bottom = (y1.min(oy + canvas.height() as f32) + reach).ceil() as i32;
        if x1 + reach < ox || y1 + reach < oy || right <= left || bottom <= top {
            return None;
        }
        let sheet = Pixmap::new((right - left) as u32, (bottom - top) as u32)?;
        Some((sheet, (left, top)))
    }
}

fn shifted(origin: (i32, i32), m: Mat) -> Mat {
    Mat {
        tx: m.tx - origin.0 as f32,
        ty: m.ty - origin.1 as f32,
        ..m
    }
}

fn blend_mode(blend: LayerBlend) -> BlendMode {
    match blend {
        LayerBlend::Normal => BlendMode::SourceOver,
        LayerBlend::Multiply => BlendMode::Multiply,
        LayerBlend::Screen => BlendMode::Screen,
        LayerBlend::Lighten => BlendMode::Lighten,
        LayerBlend::Darken => BlendMode::Darken,
        LayerBlend::Difference => BlendMode::Difference,
        LayerBlend::Add => BlendMode::Plus,
        LayerBlend::Overlay => BlendMode::Overlay,
        LayerBlend::HardLight => BlendMode::HardLight,
    }
}

/// How far a filter can spread the art, in canvas pixels.
fn reach(filter: &LayerFilter, size: f32) -> f32 {
    let (x, y, passes, offset) = match filter {
        LayerFilter::Blur { x, y, passes } => (x, y, passes, (0.0f32, 0.0f32)),
        LayerFilter::Glow {
            x,
            y,
            passes,
            offset,
            ..
        } => (x, y, passes, *offset),
        LayerFilter::Colors(_) => return 0.0,
    };
    let blur = x.max(*y) * *passes as f32 * 0.5;
    ((blur + offset.0.abs().max(offset.1.abs())) * size).min(400.0)
}

fn apply_filter(art: &mut Pixmap, filter: &LayerFilter, size: f32) {
    let (w, h) = (art.width() as usize, art.height() as usize);
    match filter {
        LayerFilter::Blur { x, y, passes } => {
            let mut planes = split(art);
            for plane in &mut planes {
                blur(plane, w, h, x * size, y * size, *passes);
            }
            for (i, px) in art.data_mut().chunks_exact_mut(4).enumerate() {
                let a = planes[3][i].round().clamp(0.0, 255.0);
                for c in 0..3 {
                    px[c] = planes[c][i].round().clamp(0.0, a) as u8;
                }
                px[3] = a as u8;
            }
        }
        LayerFilter::Glow {
            color,
            x,
            y,
            passes,
            strength,
            offset,
            inner,
            knockout,
            hide_art,
        } => {
            let data = art.data();
            let (dx, dy) = (
                (offset.0 * size).round() as isize,
                (offset.1 * size).round() as isize,
            );
            let mut glow = vec![0.0f32; w * h];
            for row in 0..h as isize {
                for col in 0..w as isize {
                    let (sx, sy) = (col - dx, row - dy);
                    let inside = sx >= 0 && sy >= 0 && sx < w as isize && sy < h as isize;
                    let a = if inside {
                        data[(sy as usize * w + sx as usize) * 4 + 3] as f32 / 255.0
                    } else {
                        0.0
                    };
                    let at = row as usize * w + col as usize;
                    glow[at] = if *inner { 1.0 - a } else { a };
                }
            }
            blur(&mut glow, w, h, x * size, y * size, *passes);
            let opacity = color[3] as f32 / 255.0;
            for (px, g) in art.data_mut().chunks_exact_mut(4).zip(glow) {
                let art_a = px[3] as f32 / 255.0;
                let mut g = (g * strength).min(1.0) * opacity;
                // Share of the glow and of the art that shows here.
                let mut keep = if *hide_art || *knockout { 0.0 } else { 1.0 };
                if *inner {
                    g *= art_a;
                    keep *= 1.0 - g / art_a.max(0.001);
                } else if *knockout || !*hide_art {
                    g *= 1.0 - art_a;
                }
                for c in 0..3 {
                    let v = px[c] as f32 * keep + color[c] as f32 * g;
                    px[c] = v.round().clamp(0.0, 255.0) as u8;
                }
                let a = (px[3] as f32 * keep + 255.0 * g).round().clamp(0.0, 255.0) as u8;
                px[3] = a;
                for c in 0..3 {
                    px[c] = px[c].min(a);
                }
            }
        }
        LayerFilter::Colors(m) if m.len() == 20 => {
            for px in art.data_mut().chunks_exact_mut(4) {
                let a = px[3] as f32;
                if a == 0.0 {
                    continue;
                }
                let v = [
                    px[0] as f32 * 255.0 / a,
                    px[1] as f32 * 255.0 / a,
                    px[2] as f32 * 255.0 / a,
                    a,
                ];
                let out: [f32; 4] = std::array::from_fn(|r| {
                    let row = &m[r * 5..r * 5 + 5];
                    let sum = (0..4).map(|c| row[c] * v[c]).sum::<f32>() + row[4];
                    sum.clamp(0.0, 255.0)
                });
                for c in 0..3 {
                    px[c] = (out[c] * out[3] / 255.0).floor() as u8;
                }
                px[3] = out[3].round() as u8;
                for c in 0..3 {
                    px[c] = px[c].min(px[3]);
                }
            }
        }
        LayerFilter::Colors(_) => {}
    }
}

fn split(art: &Pixmap) -> [Vec<f32>; 4] {
    std::array::from_fn(|c| art.data().iter().skip(c).step_by(4).map(|v| *v as f32).collect())
}

/// Flash's box blur: `bx` by `by` pixels, `passes` times.
fn blur(plane: &mut [f32], w: usize, h: usize, bx: f32, by: f32, passes: u8) {
    let mut line = Vec::new();
    for _ in 0..passes.clamp(1, 15) {
        if bx > 1.0 {
            for row in 0..h {
                box_line(plane, row * w, 1, w, bx, &mut line);
            }
        }
        if by > 1.0 {
            for col in 0..w {
                box_line(plane, col, w, h, by, &mut line);
            }
        }
    }
}

/// Average each of `n` values with its neighbours, `size` values wide in all.
fn box_line(plane: &mut [f32], start: usize, step: usize, n: usize, size: f32, line: &mut Vec<f32>) {
    line.clear();
    line.extend((0..n).map(|i| plane[start + i * step]));
    // A fractional size gives the outermost neighbours a smaller share.
    let half = (size - 1.0) * 0.5;
    let whole = half.floor() as isize;
    let edge = half - whole as f32;
    let at = |i: isize| if i >= 0 && (i as usize) < n { line[i as usize] } else { 0.0 };
    let mut sum: f32 = (-whole..=whole).map(at).sum();
    for i in 0..n as isize {
        let total = sum + (at(i - whole - 1) + at(i + whole + 1)) * edge;
        plane[start + i as usize * step] = total / size;
        sum += at(i + whole + 1) - at(i - whole);
    }
}

/// The entries that are drawn, leaving out masks.
pub fn visible_ops(ops: &[DrawOp]) -> Vec<&DrawOp> {
    let mut out = Vec::with_capacity(ops.len());
    let mut i = 0;
    while i < ops.len() {
        match ops[i].mark {
            Mark::Draw => out.push(&ops[i]),
            // Continue with the masked art.
            Mark::MaskBegin => i = group_end(ops, i).0,
            _ => {}
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_the_total_and_spreads_evenly() {
        let mut plane = vec![0.0; 9];
        plane[4] = 8.0;
        blur(&mut plane, 9, 1, 4.0, 1.0, 1);
        assert!((plane.iter().sum::<f32>() - 8.0).abs() < 1e-4);
        assert!((plane[3] - 2.0).abs() < 1e-4 && (plane[4] - 2.0).abs() < 1e-4);
        assert!((plane[2] - 1.0).abs() < 1e-4 && plane[1].abs() < 1e-4);
    }

    #[test]
    fn a_strong_glow_outlines_the_art() {
        let mut art = Pixmap::new(20, 20).unwrap();
        for y in 8..12 {
            for x in 8..12 {
                let at = (y * 20 + x) * 4;
                art.data_mut()[at..at + 4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        let glow = LayerFilter::Glow {
            color: [0, 0, 0, 255],
            x: 3.0,
            y: 3.0,
            passes: 1,
            strength: 4.0,
            offset: (0.0, 0.0),
            inner: false,
            knockout: false,
            hide_art: false,
        };
        apply_filter(&mut art, &glow, 1.0);
        let px = |x: usize, y: usize| &art.data()[(y * 20 + x) * 4..][..4];
        assert_eq!(px(9, 9), [255, 0, 0, 255], "the art itself keeps its colour");
        assert_eq!(px(7, 9), [0, 0, 0, 255], "a solid outline right beside it");
        assert_eq!(px(5, 9)[3], 0, "and nothing further away");
    }
}
