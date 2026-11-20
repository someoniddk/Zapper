//! Render a single SWF clip (prop/effect) for visual inspection.
//!
//! cargo run -p zapper-render --example propview -- <file.swf> <out.png> [scale] [symbol] [frame]

use tiny_skia::{Color, Pixmap};
use zapper_assets::swf_import::import_clip;
use zapper_render::draw::{draw_clip, draw_symbol, Palette};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("swf");
    let out = args.next().expect("out.png");
    let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let symbol = args.next();
    let frame: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let data = std::fs::read(&path).expect("read");
    let clip = import_clip(&path, &data).expect("import");
    let mut pm = Pixmap::new(800, 600).unwrap();
    pm.fill(Color::from_rgba8(255, 0, 255, 255));
    let xform = zapper_assets::swf_import::Mat {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        tx: 400.0,
        ty: 300.0,
    };
    match symbol {
        Some(sym) => {
            draw_symbol(&mut pm, &clip, &sym, frame, xform, 1.0, &Palette::default());
        }
        None => {
            draw_clip(&mut pm, &clip, frame, xform, 1.0, &Palette::default());
        }
    }
    pm.save_png(&out).expect("save");
    eprintln!("wrote {out}");
}
