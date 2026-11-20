//! Print per-frame op/node counts for one exported symbol.
//!
//! cargo run -p zapper-assets --example dump_frames -- <file.swf> <symbol>

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let sym = std::env::args().nth(2).unwrap();
    let data = std::fs::read(&path).unwrap();
    let clip = zapper_assets::swf_import::import_clip(&path, &data).unwrap();
    let e = clip.export(&sym).unwrap();
    println!("{} frames={} stop={:?}", sym, e.frame_count, clip.stop_frame);
    for (i, f) in e.frames.iter().enumerate() {
        let nodes = e.nodes.get(i).map(|n| n.len()).unwrap_or(0);
        if i < 12 || i == 20 || i == 40 || i == 60 || f.ops.is_empty() || nodes > 0 {
            println!("frame {i}: ops={} nodes={nodes}", f.ops.len());
        }
    }
}
