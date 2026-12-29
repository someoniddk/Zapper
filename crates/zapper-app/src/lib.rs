//! Zapper's desktop editor: Legacy Video Maker and Character Creator.
//!
//! The UI is egui; the stage image is rendered by `zapper-render` and uploaded
//! as a texture each frame. The app never plays Flash content — project
//! previews and exports share the same compositor.

mod app;
mod browser;
mod creator;
mod creator_panels;
mod creator_stage;
mod dialogs;
mod edit;
mod fonts;
mod history;
mod icons;
mod layers;
mod library;
mod mic;
mod movie_import;
mod panel;
mod playback;
mod prefs;
mod snap;
mod stage_ui;
mod theme;
mod thumbs;
mod timeline;
mod tray;
mod voice;
mod waves;

pub use app::ZapperApp;

use eframe::egui;

/// Launch the desktop app. Blocks until the window closes.
pub fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Zapper — Legacy Video Maker")
            .with_app_id("zapper")
            .with_icon(theme::window_icon())
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Zapper",
        options,
        Box::new(|cc| Ok(Box::new(ZapperApp::new(cc)))),
    )
}
