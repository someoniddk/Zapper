//! Print raw DefineShape records with style changes and contour point counts.
//!
//! Usage: cargo run -p zapper-assets --example shape_records -- <file.swf>

use swf::{ShapeRecord, Tag};

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let data = std::fs::read(&path).unwrap();
    let bytes = zapper_assets::decrypt::decrypt_asset_owned(&data).unwrap();
    let buf = swf::decompress_swf(&bytes[..]).unwrap();
    let parsed = swf::parse_swf(&buf).unwrap();
    for tag in &parsed.tags {
        if let Tag::DefineShape(shape) = tag {
            println!(
                "Shape {}: fills={:?} lines={:?}",
                shape.id,
                shape.styles.fill_styles.len(),
                shape.styles.line_styles.len()
            );
            let mut fill0 = 0u32;
            let mut fill1 = 0u32;
            let mut line = 0u32;
            let (mut x, mut y) = (0i32, 0i32);
            type C = (u32, u32, u32, (i32, i32), usize, (i32, i32), (i32, i32));
            let mut contour: Option<C> = None;
            fn flush(c: Option<C>) {
                if let Some((f0, f1, l, start, n, lo, hi)) = c {
                    if n > 0 {
                        println!(
                            "  contour fill0={f0} fill1={f1} line={l} start={start:?} pts={n} box=({},{})..({},{})",
                            lo.0, lo.1, hi.0, hi.1
                        );
                    }
                }
            }
            for rec in &shape.shape {
                match rec {
                    ShapeRecord::StyleChange(sc) => {
                        if sc.move_to.is_some() || sc.fill_style_0.is_some() || sc.fill_style_1.is_some() {
                            flush(contour.take());
                        }
                        if let Some(n) = sc.fill_style_0 {
                            fill0 = n;
                        }
                        if let Some(n) = sc.fill_style_1 {
                            fill1 = n;
                        }
                        if let Some(n) = sc.line_style {
                            line = n;
                        }
                        if let Some(p) = sc.move_to {
                            x = p.x.get();
                            y = p.y.get();
                            contour = Some((fill0, fill1, line, (x, y), 0, (x, y), (x, y)));
                        }
                    }
                    ShapeRecord::StraightEdge { delta } => {
                        x += delta.dx.get();
                        y += delta.dy.get();
                        if let Some(c) = contour.as_mut() {
                            c.4 += 1;
                            c.5 = (c.5 .0.min(x), c.5 .1.min(y));
                            c.6 = (c.6 .0.max(x), c.6 .1.max(y));
                        }
                    }
                    ShapeRecord::CurvedEdge {
                        control_delta,
                        anchor_delta,
                    } => {
                        x += control_delta.dx.get();
                        y += control_delta.dy.get();
                        x += anchor_delta.dx.get();
                        y += anchor_delta.dy.get();
                        if let Some(c) = contour.as_mut() {
                            c.4 += 1;
                            c.5 = (c.5 .0.min(x), c.5 .1.min(y));
                            c.6 = (c.6 .0.max(x), c.6 .1.max(y));
                        }
                    }
                }
            }
            flush(contour.take());
        }
    }
}
