//! Print gradient fills with their path bounds to calibrate gradient spaces.
//!
//! Usage: cargo run -p zapper-assets --example gradients -- <file.swf> [...]

use zapper_assets::swf_import::{import_clip, Fill, Mat, PathSeg};

fn point_bounds(path: &[PathSeg], m: Mat) -> Option<(f32, f32, f32, f32)> {
    let mut lo = (f32::INFINITY, f32::INFINITY);
    let mut hi = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut any = false;
    for seg in path {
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
    any.then_some((lo.0, lo.1, hi.0, hi.1))
}

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).expect("read");
        let clip = import_clip(&path, &data).expect("import");
        let mut seen = 0;
        for frame in &clip.frames {
            for op in &frame.ops {
                let Some(Fill::Gradient(g)) = &op.fill else { continue };
                seen += 1;
                if seen > 40 {
                    break;
                }
                let b = point_bounds(&op.path, op.matrix)
                    .map(|(a, b, c, d)| format!("({a:.1},{b:.1})..({c:.1},{d:.1})"))
                    .unwrap_or_else(|| "-".into());
                let local = point_bounds(&op.path, Mat::IDENTITY)
                    .map(|(a, b, c, d)| format!("({a:.1},{b:.1})..({c:.1},{d:.1})"))
                    .unwrap_or_else(|| "-".into());
                let m = g.matrix;
                let det = (m.a * m.d - m.b * m.c).abs().sqrt();
                println!(
                    "{} {} local={} path={} segs={} radial={} stops={} m=({:.6},{:.6},{:.6},{:.6},{:.2},{:.2}) det_scale={:.6} 16384u={:.2} 32768u={:.2} 65536u={:.2}",
                    path.rsplit('/').next().unwrap_or(&path),
                    if g.radial { "radial" } else { "linear" },
                    b,
                    local,
                    op.path.len(),
                    g.radial,
                    g.stops.len(),
                    m.a,
                    m.b,
                    m.c,
                    m.d,
                    m.tx,
                    m.ty,
                    det,
                    16384.0 * det / 20.0,
                    32768.0 * det / 20.0,
                    65536.0 * det / 20.0,
                );
            }
        }
    }
}
