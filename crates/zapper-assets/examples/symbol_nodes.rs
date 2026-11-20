//! Print per-frame node transforms for a clip and its exported symbols.

use zapper_assets::swf_import::import_clip;

fn main() {
    let path = std::env::args().nth(1).expect("swf");
    let data = std::fs::read(&path).expect("read");
    let clip = import_clip(&path, &data).expect("import");
    println!("main frames={} nodes={}", clip.frames.len(), clip.nodes.len());
    for (i, n) in clip.nodes.iter().enumerate() {
        println!("  main[{i}] {:?}", n.iter().map(|(k, v)| (k.as_str(), v.matrix)).collect::<Vec<_>>());
    }
    for sym in &clip.exports {
        println!(
            "symbol {} frames={} nodes={}",
            sym.class_name,
            sym.frames.len(),
            sym.nodes.len()
        );
        for (i, n) in sym.nodes.iter().enumerate() {
            println!("  sym[{i}] {:?}", n.iter().map(|(k, v)| (k.as_str(), v.matrix)).collect::<Vec<_>>());
        }
    }
}
