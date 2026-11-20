//! Print semantic-role fills and their authored colors.
//!
//! Usage: cargo run -p zapper-assets --example roles -- <file.swf> [...]

use std::collections::BTreeMap;
use zapper_assets::swf_import::{import_clip, Fill, PathSeg};

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).expect("read");
        let clip = import_clip(&path, &data).expect("import");
        let mut counts: BTreeMap<(Option<String>, String), usize> = BTreeMap::new();
        for frame in &clip.frames {
            for op in &frame.ops {
                let fill = match &op.fill {
                    Some(Fill::Solid(c)) => format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
                    Some(Fill::Gradient(g)) => format!(
                        "grad[{}]",
                        g.stops.iter().map(|s| format!("#{:02x}{:02x}{:02x}", s.1[0], s.1[1], s.1[2])).collect::<Vec<_>>().join(",")
                    ),
                    Some(Fill::Bitmap { .. }) => "bitmap".into(),
                    None => "<none>".into(),
                };
                *counts.entry((op.role.clone(), fill)).or_default() += 1;
            }
        }
        println!("== {} ({} ops)", path.rsplit('/').next().unwrap_or(&path), counts.values().sum::<usize>());
        for ((role, fill), n) in &counts {
            println!("  {:?} {} x{}", role, fill, n);
        }
        let _ = PathSeg::Close;
    }
}
