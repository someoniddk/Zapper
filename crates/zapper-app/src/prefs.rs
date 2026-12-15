//! Editor settings that persist between sessions.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zapper_assets::store::AssetStore;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Brightness of the stage preview, 0.4 to 1. Never affects exports.
    pub stage_brightness: f32,
    /// Animated backgrounds move while a scene is being edited.
    pub live_backdrops: bool,
    /// Lines may be sent to the websites that speak the original voices.
    pub original_voices: bool,
    /// Objects snap to each other and to the screen while they are dragged.
    pub snap_objects: bool,
    pub snap_camera: bool,
    /// Interface size multiplier.
    pub ui_scale: f32,
    pub muted: bool,
    /// Folder last used to import a movie.
    pub import_dir: Option<PathBuf>,
    /// The Layers window is open.
    pub show_layers: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            stage_brightness: 1.0,
            live_backdrops: true,
            original_voices: true,
            snap_objects: true,
            snap_camera: true,
            ui_scale: 1.0,
            muted: false,
            import_dir: None,
            show_layers: false,
        }
    }
}

fn path() -> PathBuf {
    AssetStore::app_data_dir().join("settings.json")
}

impl Prefs {
    /// Read saved settings; anything missing or unreadable uses the default.
    pub fn load() -> Self {
        std::fs::read(path())
            .ok()
            .and_then(|data| serde_json::from_slice::<Self>(&data).ok())
            .unwrap_or_default()
            .sanitized()
    }

    fn sanitized(mut self) -> Self {
        self.stage_brightness = self.stage_brightness.clamp(0.4, 1.0);
        self.ui_scale = self.ui_scale.clamp(0.8, 1.6);
        self
    }

    pub fn save(&self) -> anyhow::Result<()> {
        write_atomic(&path(), &serde_json::to_vec_pretty(self)?)
    }
}

/// Write through a temporary file so a crash or full disk can never leave a
/// half-written project behind.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
