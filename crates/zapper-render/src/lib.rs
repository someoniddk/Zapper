//! Zapper's renderer: display-list rasterisation, character assembly, and
//! stage composition.
//!
//! The renderer never executes Flash content. It consumes [`zapper_assets::Clip`]
//! display lists produced by the importer and draws them with tiny-skia.

pub mod character;
pub mod draw;
pub mod library;
pub mod stage;

pub use draw::{draw_clip, draw_ops, draw_symbol, ops_bounds, Palette};
pub use character::{
    actor_transform, character_bounds, character_ground, render_character, CharacterAssets,
};
pub use library::load_character_assets;
pub use stage::{draw_background, StageRenderer};
