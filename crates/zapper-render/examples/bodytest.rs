//! Render just a lower/upper body component symbol at a frame with a shader color.
//!
//! cargo run -p zapper-render --example bodytest -- <swf> <symbol> <frame> <out.png> [shaderHex] [dy]

use tiny_skia::{Color, Pixmap};
use zapper_assets::swf_import::import_clip;
use zapper_render::draw::{draw_symbol, Palette};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap();
    let sym = args.next().unwrap();
    let frame: usize = args.next().unwrap().parse().unwrap();
    let out = args.next().unwrap();
    let shader = args.next();
    let dy: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(22.0);

    let data = std::fs::read(&path).unwrap();
    let clip = import_clip(&path, &data).unwrap();
    let mut pm = Pixmap::new(550, 360).unwrap();
    pm.fill(if std::env::var("ZAPPER_MAGENTA").is_ok() { Color::from_rgba8(255, 0, 255, 255) } else { Color::from_rgba8(150, 190, 225, 255) });
    let mut palette = Palette::default();
    if let Some(hex) = shader {
        if let Some(c) = zapper_core::parse_hex(&hex) {
            palette.roles.insert("shaderObj".into(), c);
        }
    }
    if std::env::var("ZAPPER_PLACEHOLDER").is_ok() {
        palette.set_placeholder([0xCC, 0xBC, 0x9A], [11, 53, 115, 255]);
        palette.set_placeholder([0xEE, 0xEE, 0xEE], [255, 0, 0, 255]);
        palette.set_placeholder([0xE5, 0xE5, 0xE5], [243, 30, 30, 255]);
        palette.set_placeholder([0x33, 0x66, 0x99], [66, 130, 71, 255]);
        palette.set_placeholder([0xFF, 0xE1, 0xC4], [255, 206, 149, 255]);
    }
    // Same as actor_transform(275, 330, 1, false, 114.5) * translate(3, 22).
    let m = zapper_assets::swf_import::Mat {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 275.0 + 3.0,
        ty: 330.0 - 114.5 + dy,
    };
    draw_symbol(&mut pm, &clip, &sym, frame, m, 1.0, &palette);
    pm.save_png(&out).unwrap();
    eprintln!("wrote {out}");
}
