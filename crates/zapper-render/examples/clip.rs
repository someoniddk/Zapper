//! Render any SWF clip's first frame to a PNG with raw authored colors.
//!
//! Usage: cargo run -p zapper-render --example clip -- <file.swf> [out.png] [scale]

use tiny_skia::{Color, Pixmap};
use zapper_assets::swf_import::{import_clip, Mat};
use zapper_render::draw::{draw_clip, draw_symbol, ops_bounds, Palette};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("swf path");
    let out = args.next().unwrap_or_else(|| "/tmp/opencode/clip.png".into());
    let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let symbol = std::env::var("ZAPPER_SYMBOL").ok();
    let frame: usize = std::env::var("ZAPPER_FRAME")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let data = std::fs::read(&path).expect("read swf");
    let clip = import_clip(&path, &data).expect("import");
    let ops = match symbol.as_deref().and_then(|s| clip.export(s)) {
        Some(sym) => &sym.frames[frame.min(sym.frames.len() - 1)].ops,
        None => &clip.frames[frame.min(clip.frames.len() - 1)].ops,
    };
    let bounds = ops_bounds(ops, Mat::IDENTITY);
    println!(
        "{}: frames={} ops={} exports={:?} bounds={:?}",
        path,
        clip.frame_count,
        ops.len(),
        clip.exports.iter().map(|e| e.class_name.as_str()).collect::<Vec<_>>(),
        bounds
    );
    let (lo, hi) = match bounds {
        Some((x0, y0, x1, y1)) => ((x0.min(0.0), y0.min(0.0)), (x1.max(0.0), y1.max(0.0))),
        None => ((0.0, 0.0), (550.0, 360.0)),
    };
    let pad = 10.0;
    let w = ((hi.0 - lo.0) * scale + pad * 2.0).ceil().max(32.0) as u32;
    let h = ((hi.1 - lo.1) * scale + pad * 2.0).ceil().max(32.0) as u32;
    let mut pixmap = Pixmap::new(w, h).expect("pixmap");
    pixmap.fill(Color::from_rgba8(255, 0, 255, 255));
    let m = Mat {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        tx: pad - lo.0 * scale,
        ty: pad - lo.1 * scale,
    };
    let mut palette = Palette::default();
    if let Ok(hex) = std::env::var("ZAPPER_SHADER") {
        if let Some(c) = zapper_core::parse_hex(&hex) {
            palette.roles.insert("shaderObj".into(), c);
        }
    }
    match symbol.as_deref() {
        Some(name) => {
            draw_symbol(&mut pixmap, &clip, name, frame, m, 1.0, &palette);
        }
        None => draw_clip(&mut pixmap, &clip, frame, m, 1.0, &palette),
    }
    pixmap.save_png(&out).expect("save");
    println!("wrote {out} ({w}x{h})");
}
