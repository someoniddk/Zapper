//! Enter and exit effects, drawn the way the classic Flash transitions
//! (`fl.transitions`) the original player used looked: something is drawn on
//! a layer of its own, which is then shown in part.

use tiny_skia::Pixmap;
use zapper_core::{Edge, Transition, TransitionKind};

/// Strips of the blinds and squares of the pixel dissolve, as in Flash.
const STRIPS: usize = 10;
const SECTIONS: usize = 10;
/// How blurred something is at the very start of a blur, in points of the
/// video (550 wide).
const BLUR: f32 = 16.0;

/// Show `seen` (0 to 1) of what is drawn on `layer`, where a point of the
/// video is `zoom` pixels.
pub fn apply(layer: &mut Pixmap, transition: &Transition, seen: f32, zoom: f32) {
    let seen = seen.clamp(0.0, 1.0);
    let Some((x0, y0, x1, y1)) = drawn_box(layer) else { return };
    let (w, h) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
    let (cx, cy) = (x0 as f32 + w * 0.5, y0 as f32 + h * 0.5);
    let keep = |x: usize, y: usize| -> bool {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        match transition.kind {
            TransitionKind::Wipe => match transition.from {
                Edge::Left => px - x0 as f32 <= seen * w,
                Edge::Right => (x1 + 1) as f32 - px <= seen * w,
                Edge::Top => py - y0 as f32 <= seen * h,
                Edge::Bottom => (y1 + 1) as f32 - py <= seen * h,
            },
            TransitionKind::Iris => {
                let half = seen * w.max(h) * 0.5;
                (px - cx).abs() <= half && (py - cy).abs() <= half
            }
            TransitionKind::IrisCircle => (px - cx).hypot(py - cy) <= seen * w.hypot(h) * 0.5,
            TransitionKind::Blinds => {
                let strip = h / STRIPS as f32;
                (py - y0 as f32).rem_euclid(strip) <= seen * strip
            }
            TransitionKind::PixelDissolve => {
                let col = (((px - x0 as f32) / w * SECTIONS as f32) as usize).min(SECTIONS - 1);
                let row = (((py - y0 as f32) / h * SECTIONS as f32) as usize).min(SECTIONS - 1);
                (dissolve_rank(row * SECTIONS + col) as f32) < seen * (SECTIONS * SECTIONS) as f32
            }
            _ => true,
        }
    };
    let width = layer.width() as usize;
    let masks = !matches!(transition.kind, TransitionKind::Fade | TransitionKind::Blur | TransitionKind::Photo);
    if masks {
        let data = layer.data_mut();
        for y in y0..=y1 {
            for x in x0..=x1 {
                if !keep(x, y) {
                    let i = (y * width + x) * 4;
                    data[i..i + 4].fill(0);
                }
            }
        }
        return;
    }
    match transition.kind {
        TransitionKind::Fade => scale_all(layer, seen),
        TransitionKind::Blur => {
            blur(layer, (x0, y0, x1, y1), ((1.0 - seen) * BLUR * zoom).round() as usize);
            scale_all(layer, seen);
        }
        TransitionKind::Photo => {
            // Overexposed at first, settling to the real colours; it comes
            // in quickly, as a flash does.
            let white = 1.0 - seen;
            let alpha = (seen * 3.0).min(1.0);
            for px in layer.data_mut().chunks_exact_mut(4) {
                let a = px[3] as f32;
                for c in &mut px[..3] {
                    *c = (*c as f32 + (a - *c as f32) * white).round() as u8;
                }
            }
            scale_all(layer, alpha);
        }
        _ => {}
    }
}

/// The order the squares of a pixel dissolve show in: every square once.
fn dissolve_rank(i: usize) -> usize {
    let n = SECTIONS * SECTIONS;
    // 37 has no factor in common with 100, so this is a shuffle of 0..100.
    (i * 37 + 11) % n
}

/// The smallest box around everything drawn.
fn drawn_box(layer: &Pixmap) -> Option<(usize, usize, usize, usize)> {
    let width = layer.width() as usize;
    let mut found: Option<(usize, usize, usize, usize)> = None;
    for (i, px) in layer.pixels().iter().enumerate() {
        if px.alpha() == 0 {
            continue;
        }
        let (x, y) = (i % width, i / width);
        found = Some(match found {
            None => (x, y, x, y),
            Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x), d.max(y)),
        });
    }
    found
}

fn scale_all(layer: &mut Pixmap, by: f32) {
    if by >= 1.0 {
        return;
    }
    for c in layer.data_mut() {
        *c = (*c as f32 * by).round() as u8;
    }
}

/// A box blur, across then down, over the drawn box and as far around it as
/// it spreads.
fn blur(layer: &mut Pixmap, (x0, y0, x1, y1): (usize, usize, usize, usize), radius: usize) {
    if radius == 0 {
        return;
    }
    let (width, height) = (layer.width() as usize, layer.height() as usize);
    let (x0, y0) = (x0.saturating_sub(radius), y0.saturating_sub(radius));
    let (x1, y1) = ((x1 + radius).min(width - 1), (y1 + radius).min(height - 1));
    let data = layer.data_mut();
    let span = 2 * radius + 1;
    let mut line = Vec::new();
    for pass in 0..2 {
        let (outer, inner) = if pass == 0 { ((y0, y1), (x0, x1)) } else { ((x0, x1), (y0, y1)) };
        for o in outer.0..=outer.1 {
            let at = |k: usize| if pass == 0 { (o * width + k) * 4 } else { (k * width + o) * 4 };
            line.clear();
            line.extend((inner.0..=inner.1).map(|k| {
                let i = at(k);
                [data[i] as u32, data[i + 1] as u32, data[i + 2] as u32, data[i + 3] as u32]
            }));
            let n = line.len();
            for (j, k) in (inner.0..=inner.1).enumerate() {
                let (from, to) = (j.saturating_sub(radius), (j + radius).min(n - 1));
                let mut sum = [0u32; 4];
                for px in &line[from..=to] {
                    for c in 0..4 {
                        sum[c] += px[c];
                    }
                }
                let i = at(k);
                for c in 0..4 {
                    data[i + c] = (sum[c] / span as u32) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_square_of_a_dissolve_shows_once() {
        let mut ranks: Vec<usize> = (0..SECTIONS * SECTIONS).map(dissolve_rank).collect();
        ranks.sort();
        assert_eq!(ranks, (0..SECTIONS * SECTIONS).collect::<Vec<_>>());
    }
}
