//! Print the states of one catalog component.
//!
//! cargo run -p zapper-assets --example component -- <theme> <category> <id>

use zapper_assets::catalog::load_catalog;
use zapper_assets::store::AssetStore;

fn main() {
    let store = AssetStore::require_default().expect("asset store");
    let theme = std::env::args().nth(1).expect("theme");
    let cat = std::env::args().nth(2).expect("category");
    let id = std::env::args().nth(3).expect("component id");
    let catalog = load_catalog(&store, &theme).expect("catalog");
    match catalog.component(&cat, &id) {
        Some(c) => {
            println!("{} {} states={}", c.category, c.id, c.states.len());
            for s in &c.states {
                println!("  {} -> {}", s.id, s.file);
            }
        }
        None => println!("component {cat}/{id} not found"),
    }
}
