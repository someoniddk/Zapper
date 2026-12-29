//! Asset loading, legacy SWF conversion, and theme catalogs.
//!
//! SWF files are only read by the importer. The runtime consumes Zapper's own
//! `Clip` display-list format.

pub mod catalog;
pub mod decrypt;
pub mod fonts;
pub mod import;
pub mod store;
pub mod swf_import;
pub mod voices;
pub mod online_voices;
pub mod xml;
pub mod zip;

pub use catalog::{CatalogCache, ThemeSummary};
pub use decrypt::{decrypt_asset, decrypt_with_key, is_encrypted, FAST_RC4_KEY, LEGACY_RC4_KEY};
pub use store::AssetStore;
pub use swf_import::{
    extract_sound, Clip, ClipCache, ClipSymbol, DrawOp, ExtractedSound, Fill, GradientFill,
    PathSeg, Stroke,
};
