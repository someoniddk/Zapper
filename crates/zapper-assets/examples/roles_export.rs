//! Print semantic-role fill counts for every exported symbol frame 0.
//!
//! Usage: cargo run -p zapper-assets --example roles_export -- <file.swf>

use std::collections::BTreeMap;
use zapper_assets::swf_import::{import_clip, Fill};

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let data = std::fs::read(&path).unwrap();
    let clip = import_clip(&path, &data).unwrap();
    for sym in &clip.exports {
        let mut counts: BTreeMap<(Option<String>, String), usize> = BTreeMap::new();
        for frame in sym.frames.iter().take(1) {
            for op in &frame.ops {
                let fill = match &op.fill {
                    Some(Fill::Solid(c)) => format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
                    Some(Fill::Gradient(g)) => format!("grad[{}]", g.stops.len()),
                    Some(Fill::Bitmap { .. }) => "bitmap".into(),
                    None => "<none>".into(),
                };
                let stroke = match &op.stroke {
                    Some(s) => format!("stroke#{:02x}{:02x}{:02x}", s.color[0], s.color[1], s.color[2]),
                    None => String::new(),
                };
                *counts.entry((op.role.clone(), format!("{fill}{stroke}"))).or_default() += 1;
            }
        }
        println!("== {} frames={} ops={}", sym.class_name, sym.frame_count, sym.frames[0].ops.len());
        for ((role, fill), n) in &counts {
            println!("  {:?} {} x{}", role, fill, n);
        }
    }
}
