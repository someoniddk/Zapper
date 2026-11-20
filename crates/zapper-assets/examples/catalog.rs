//! Print a compact summary of a parsed theme catalog.
//!
//! Usage: cargo run -p zapper-assets --example catalog -- [theme-id]

use zapper_assets::catalog::load_catalog;
use zapper_assets::store::AssetStore;

fn main() {
    let store = AssetStore::require_default().expect("asset store");
    let theme = std::env::args().nth(1).unwrap_or_else(|| "custom".into());
    let cat = load_catalog(&store, &theme).expect("catalog");
    println!(
        "{} ({}) cc_theme={:?}\n  backgrounds={} composites={} props={} sounds={} bubbles={} effects={} bodyshapes={} prebuilt={} actions={} facials={} components={}",
        cat.name,
        cat.id,
        cat.cc_theme,
        cat.backgrounds.len(),
        cat.composites.len(),
        cat.props.len(),
        cat.sounds.len(),
        cat.bubbles.len(),
        cat.effects.len(),
        cat.bodyshapes.len(),
        cat.prebuilt.len(),
        cat.actions.len(),
        cat.facials.len(),
        cat.components.len(),
    );
    println!(
        "  default background: {:?}",
        cat.backgrounds
            .iter()
            .chain(cat.composites.iter())
            .find(|b| b.is_default)
            .or_else(|| cat.backgrounds.first())
            .map(|b| (&b.id, &b.name))
    );
    for p in cat.prebuilt.iter().take(3) {
        println!(
            "  char {} actions={} facials={} sample={:?}",
            p.name,
            p.actions.len(),
            p.facials.len(),
            p.actions.first().map(|a| (&a.id, &a.category, a.total_frames))
        );
    }
    for b in cat.bodyshapes.iter().take(3) {
        println!(
            "  bodyshape {} parts={} actions={} colors={}",
            b.name,
            b.parts.len(),
            b.actions.len(),
            b.colors.len()
        );
    }
}
