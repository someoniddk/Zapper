//! Print facial expression definitions for a theme.
//!
//! Usage: cargo run -p zapper-assets --example facials -- [theme-id] [facial-id]

use zapper_assets::catalog::load_catalog;
use zapper_assets::store::AssetStore;

fn main() {
    let store = AssetStore::require_default().expect("asset store");
    let theme = std::env::args().nth(1).unwrap_or_else(|| "custom".into());
    let want = std::env::args().nth(2);
    let cat = load_catalog(&store, &theme).expect("catalog");
    for f in &cat.facials {
        if let Some(w) = &want {
            if &f.id != w {
                continue;
            }
        }
        println!("{} {:?}", f.id, f.selections);
    }
}
