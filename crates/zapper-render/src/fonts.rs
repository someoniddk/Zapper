//! Fonts ready for drawing. Shared by all renderers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ab_glyph::{point, Font, FontArc, ScaleFont};
use anyhow::{Context, Result};
use zapper_assets::fonts;
use zapper_assets::store::AssetStore;

/// What bubbles are written in unless they say otherwise. Built in, so exported
/// projects never depend on the fonts of a computer.
pub const PLAIN_NAME: &str = "Droid Sans";
const PLAIN: &[u8] = include_bytes!("../../../assets/fonts/DroidSans.ttf");
const PLAIN_BOLD: &[u8] = include_bytes!("../../../assets/fonts/DroidSans-Bold.ttf");

type Key = (PathBuf, String, bool);
static READY: Mutex<Option<HashMap<Key, Option<FontArc>>>> = Mutex::new(None);

fn plain(bold: bool) -> FontArc {
    static FONTS: OnceLock<[FontArc; 2]> = OnceLock::new();
    let load = |data| FontArc::try_from_slice(data).expect("the built-in font is valid");
    FONTS.get_or_init(|| [load(PLAIN), load(PLAIN_BOLD)])[bold as usize].clone()
}

/// The font a bubble asks for, or `None` if this computer does not have it.
pub fn find(store: &AssetStore, id: &str, bold: bool) -> Option<FontArc> {
    if id.is_empty() {
        return Some(plain(bold));
    }
    let key = (store.root().to_path_buf(), id.to_string(), bold);
    let ready = || READY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(font) = ready().as_ref().and_then(|r| r.get(&key)) {
        return font.clone();
    }
    // Not while holding the lock, since others may want fonts that are ready.
    let data = fonts::find(store, id).and_then(|family| family.load(bold).ok());
    let font = data.and_then(|data| FontArc::try_from_vec(data).ok());
    ready().get_or_insert_with(HashMap::new).insert(key, font.clone());
    font
}

/// Like [`find`], with the built-in font in place of a missing one.
pub fn find_or_plain(store: &AssetStore, id: &str, bold: bool) -> FontArc {
    find(store, id, bold).unwrap_or_else(|| plain(true))
}

/// Whether a font has both a regular and a bold style.
pub fn has_bold(store: &AssetStore, id: &str) -> bool {
    id.is_empty() || fonts::find(store, id).is_some_and(|f| f.has_bold())
}

/// Add a font file to the user's own fonts. Returns what bubbles call it.
pub fn add_file(path: &Path) -> Result<String> {
    let data = fonts::read_file(path)?;
    FontArc::try_from_vec(data.clone()).ok().context("the font is damaged")?;
    let id = fonts::keep(path, &data)?;
    // Its family may just have got the style that was missing.
    if let Some(ready) = READY.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        ready.retain(|key, _| key.1 != id);
    }
    Ok(id)
}

/// Letters are as large as the built-in font's at this text size, whatever
/// room above and below its letters a font asks for.
pub fn fitted(font: &FontArc, size: f32) -> f32 {
    let tall = |f: &FontArc| f.height_unscaled() / f.units_per_em().unwrap_or(1000.0);
    let size = size * (tall(font) / tall(&plain(true)));
    if size.is_finite() && size > 0.0 { size } else { 1.0 }
}

/// A few words in a font: how dark each pixel is, row by row.
pub struct Sample {
    pub width: usize,
    pub height: usize,
    pub ink: Vec<u8>,
}

/// Write a font's name in the font itself. `None` if it does not have the
/// letters for that, like a font with only symbols.
pub fn sample(font: &FontArc, text: &str, height: usize, most_width: usize) -> Option<Sample> {
    if text.chars().any(|c| !c.is_whitespace() && font.glyph_id(c).0 == 0) {
        return None;
    }
    let scaled = font.as_scaled(fitted(font, height as f32 * 0.78));
    let mut glyphs = Vec::new();
    let (mut pen, mut last) = (0.0, None);
    for c in text.chars() {
        let id = font.glyph_id(c);
        pen += last.map_or(0.0, |l| scaled.kern(l, id));
        glyphs.push(id.with_scale_and_position(scaled.scale(), point(pen, 0.0)));
        pen += scaled.h_advance(id);
        last = Some(id);
    }
    let shapes: Vec<_> = glyphs.into_iter().filter_map(|g| font.outline_glyph(g)).collect();
    let bounds = shapes.iter().map(|s| s.px_bounds()).reduce(|mut a, b| {
        (a.min.x, a.min.y) = (a.min.x.min(b.min.x), a.min.y.min(b.min.y));
        (a.max.x, a.max.y) = (a.max.x.max(b.max.x), a.max.y.max(b.max.y));
        a
    })?;
    let width = ((bounds.max.x - bounds.min.x).ceil() as usize).clamp(1, most_width.max(1));
    let left = bounds.min.x.floor();
    // Centred by what is seen: some fonts sit very high or low in their line.
    let top = ((bounds.min.y + bounds.max.y - height as f32) * 0.5).round();
    let mut ink = vec![0u8; width * height];
    for shape in &shapes {
        let at = shape.px_bounds().min;
        let (x, y) = ((at.x - left) as i32, (at.y - top) as i32);
        shape.draw(|gx, gy, dark| {
            let (x, y) = (x + gx as i32, y + gy as i32);
            if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                let spot = &mut ink[y as usize * width + x as usize];
                *spot = spot.saturating_add((dark.clamp(0.0, 1.0) * 255.0) as u8);
            }
        });
    }
    Some(Sample { width, height, ink })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plain_font_keeps_its_size() {
        assert_eq!(fitted(&plain(true), 18.0), 18.0);
        let s = sample(&plain(false), PLAIN_NAME, 44, 400).unwrap();
        assert!(s.width > 100 && s.width < 400, "{}", s.width);
        assert!(s.ink.iter().any(|&i| i > 200));
        assert_eq!(sample(&plain(false), PLAIN_NAME, 44, 50).unwrap().width, 50);
        assert!(sample(&plain(false), "\u{E000}", 44, 400).is_none());
    }

    /// Needs the classic assets, and does nothing without them.
    #[test]
    fn classic_fonts_can_be_drawn() {
        let Ok(store) = AssetStore::require_default() else { return };
        for family in fonts::families(&store, fonts::Home::Classic).iter() {
            let id = fonts::Home::Classic.id(&family.name);
            assert_eq!(has_bold(&store, &id), family.has_bold());
            for bold in [false, true] {
                let font = find(&store, &id, bold).unwrap_or_else(|| panic!("{id}"));
                assert!(sample(&font, &family.name, 44, 2000).is_some(), "{id}");
            }
        }
        assert!(find(&store, "classic:No such font", false).is_none());
    }
}
