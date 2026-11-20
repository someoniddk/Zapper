//! Print the transformed bounds of the art in one or more SWFs.
//!
//! Usage: cargo run -p zapper-assets --example bounds -- <file.swf>...
//! The reported rectangle is in the SWF's own stage space.

use zapper_assets::swf_import::{import_clip, PathSeg};

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).expect("read");
        let clip = import_clip(&path, &data).expect("import");
        println!(
            "{}: frames={} bounds={:?} exports={}",
            path,
            clip.frame_count,
            clip.bounds,
            clip.exports.len()
        );
        let mut lo = (f32::INFINITY, f32::INFINITY);
        let mut hi = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut ops = 0;
        for frame in &clip.frames {
            for op in &frame.ops {
                ops += 1;
                let mut pts: Vec<(f32, f32)> = Vec::new();
                let mut cur = (0.0, 0.0);
                for seg in &op.path {
                    match *seg {
                        PathSeg::Move(x, y) | PathSeg::Line(x, y) => {
                            cur = (x, y);
                            pts.push(cur);
                        }
                        PathSeg::Quad(cx, cy, x, y) => {
                            pts.push((cx, cy));
                            cur = (x, y);
                            pts.push(cur);
                        }
                        PathSeg::Close => {}
                    }
                }
                for (x, y) in pts {
                    let (x, y) = op.matrix.apply(x, y);
                    lo.0 = lo.0.min(x);
                    lo.1 = lo.1.min(y);
                    hi.0 = hi.0.max(x);
                    hi.1 = hi.1.max(y);
                }
            }
        }
        println!("  root ops={ops} art_box=({:.1},{:.1})..({:.1},{:.1})", lo.0, lo.1, hi.0, hi.1);
        if let Some(nodes) = clip.nodes.first() {
            for (name, node) in nodes {
                println!(
                    "  node {name}: m=({:.3},{:.3},{:.3},{:.3},{:.1},{:.1})",
                    node.matrix.a, node.matrix.b, node.matrix.c, node.matrix.d,
                    node.matrix.tx, node.matrix.ty
                );
            }
        }
        for export in &clip.exports {
            let mut elo = (f32::INFINITY, f32::INFINITY);
            let mut ehi = (f32::NEG_INFINITY, f32::NEG_INFINITY);
            let mut eops = 0;
            for frame in &export.frames {
                for op in &frame.ops {
                    eops += 1;
                    for seg in &op.path {
                        let pt = match *seg {
                            PathSeg::Move(x, y) | PathSeg::Line(x, y) | PathSeg::Quad(_, _, x, y) => (x, y),
                            PathSeg::Close => continue,
                        };
                        let (x, y) = op.matrix.apply(pt.0, pt.1);
                        elo.0 = elo.0.min(x);
                        elo.1 = elo.1.min(y);
                        ehi.0 = ehi.0.max(x);
                        ehi.1 = ehi.1.max(y);
                    }
                }
            }
            println!(
                "  export {} id={} frames={} ops={} box=({:.1},{:.1})..({:.1},{:.1})",
                export.class_name, export.character_id, export.frame_count, eops,
                elo.0, elo.1, ehi.0, ehi.1
            );
        }
    }
}
