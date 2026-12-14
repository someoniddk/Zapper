//! Dump every op of a clip's first frame with fill, alpha and bounds.
//!
//! Usage: cargo run -p zapper-assets --example dump_ops -- <file.swf>

use zapper_assets::swf_import::{import_clip, Fill, PathSeg};

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let data = std::fs::read(&path).unwrap();
    let clip = import_clip(&path, &data).unwrap();
    println!("{} frames={} ops={}", path, clip.frame_count, clip.frames[0].ops.len());
    for (i, op) in clip.frames[0].ops.iter().enumerate() {
        let mut lo = (f32::INFINITY, f32::INFINITY);
        let mut hi = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut n = 0;
        for s in op.path.iter() {
            if let PathSeg::Move(x, y) | PathSeg::Line(x, y) | PathSeg::Quad(_, _, x, y) = s {
                lo.0 = lo.0.min(*x);
                lo.1 = lo.1.min(*y);
                hi.0 = hi.0.max(*x);
                hi.1 = hi.1.max(*y);
                n += 1;
            }
        }
        let fill = match &op.fill {
            Some(Fill::Solid(c)) => format!("#{:02x}{:02x}{:02x} a={}", c[0], c[1], c[2], c[3]),
            Some(Fill::Gradient(g)) => format!(
                "grad[{}] {}",
                g.radial,
                g.stops.iter().map(|s| format!("#{:02x}{:02x}{:02x}", s.1[0], s.1[1], s.1[2])).collect::<Vec<_>>().join(",")
            ),
            Some(Fill::Bitmap { image_id, .. }) => format!("bitmap {image_id}"),
            None => "<none>".into(),
        };
        let stroke = match &op.stroke {
            Some(s) => format!("#{:02x}{:02x}{:02x} w={}", s.color[0], s.color[1], s.color[2], s.width),
            None => "-".into(),
        };
        println!(
            "{i:3} role={:?} alpha={:.3} fill={fill} stroke={stroke} pts={n} m=({:.3},{:.3},{:.3},{:.3},{:.1},{:.1}) box=({:.1},{:.1})..({:.1},{:.1})",
            op.role, op.alpha, op.matrix.a, op.matrix.b, op.matrix.c, op.matrix.d, op.matrix.tx, op.matrix.ty,
            lo.0, lo.1, hi.0, hi.1
        );
    }
}
