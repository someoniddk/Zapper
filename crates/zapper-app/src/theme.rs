//! Shared visual language for Zapper's dark editor.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, Frame, Margin, Stroke};

pub const BG: Color32 = Color32::from_rgb(16, 19, 26);
pub const PANEL: Color32 = Color32::from_rgb(24, 28, 38);
pub const PANEL_ALT: Color32 = Color32::from_rgb(31, 36, 48);
pub const CARD: Color32 = Color32::from_rgb(37, 43, 58);
/// Behind cut-out art: easy on the eyes, but light enough for dark outlines.
pub const BACKDROP: Color32 = Color32::from_rgb(0x4A, 0x53, 0x68);
/// [`BACKDROP`] as a scene colour.
pub const BACKDROP_HEX: &str = "#4A5368";
/// The red of the Zapper logo.
pub const ACCENT: Color32 = Color32::from_rgb(255, 74, 79);
/// The classic editor's navy bar and blue tray, darkened.
pub const NAVY: Color32 = Color32::from_rgb(19, 26, 48);
pub const TRAY: Color32 = Color32::from_rgb(29, 44, 80);
pub const TRAY_ON: Color32 = Color32::from_rgb(47, 74, 132);
/// Its green-blue for everything that adds or confirms.
pub const TEAL: Color32 = Color32::from_rgb(31, 145, 128);
pub const TEAL_LIGHT: Color32 = Color32::from_rgb(64, 196, 174);
/// Its green selection box.
pub const SELECT: Color32 = Color32::from_rgb(158, 205, 56);
pub const CYAN: Color32 = Color32::from_rgb(84, 205, 214);
pub const TEXT: Color32 = Color32::from_rgb(233, 236, 244);
pub const MUTED: Color32 = Color32::from_rgb(142, 151, 171);
pub const DANGER: Color32 = Color32::from_rgb(235, 96, 96);

pub fn configure(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "droid_sans".into(),
        std::sync::Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/DroidSans.ttf"
        ))),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "droid_sans".into());
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(55, 63, 82));
    v.extreme_bg_color = Color32::from_rgb(13, 16, 22);
    v.faint_bg_color = PANEL_ALT;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = TRAY_ON;
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.hyperlink_color = CYAN;
    v.warn_fg_color = ACCENT;
    v.error_fg_color = DANGER;
    v.window_corner_radius = egui::CornerRadius::same(10);
    v.menu_corner_radius = egui::CornerRadius::same(8);

    let radius = egui::CornerRadius::same(6);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = radius;
    }
    v.widgets.noninteractive.bg_fill = PANEL_ALT;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(47, 54, 70));
    v.widgets.inactive.bg_fill = CARD;
    v.widgets.inactive.weak_bg_fill = CARD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(52, 60, 78));
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.bg_fill = Color32::from_rgb(49, 57, 75);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(49, 57, 75);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, TEAL);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.bg_fill = TEAL;
    v.widgets.active.weak_bg_fill = TEAL;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, TEAL_LIGHT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.open.bg_fill = CARD;

    style.visuals = v;
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 26.0;
    // Zapper is always dark. By default egui follows the desktop, so on a light
    // desktop it would switch to bright white panels. Pin the theme, and style
    // the light slot too so there is no bright palette left to fall back to.
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_theme(egui::ThemePreference::Dark);
}

const LOGO: &[u8] = include_bytes!("../../../assets/brand/zapper-logo.png");

fn logo_pixels() -> image::RgbaImage {
    image::load_from_memory(LOGO)
        .expect("the logo is part of the program")
        .into_rgba8()
}

/// The Zapper logo, for the top bar and the about section.
pub fn logo(ctx: &egui::Context) -> egui::TextureHandle {
    let pixels = logo_pixels();
    let size = [pixels.width() as usize, pixels.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, pixels.as_raw());
    // Shown much smaller than it is, so it needs mipmaps to look smooth.
    let options = egui::TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..egui::TextureOptions::LINEAR
    };
    ctx.load_texture("zapper_logo", image, options)
}

/// The logo on a square, for the window and the task bar.
pub fn window_icon() -> egui::IconData {
    const SIDE: u32 = 256;
    let logo = image::imageops::thumbnail(&logo_pixels(), SIDE, SIDE * 319 / 687);
    let mut icon = image::RgbaImage::new(SIDE, SIDE);
    let top = i64::from((SIDE - logo.height()) / 2);
    image::imageops::overlay(&mut icon, &logo, 0, top);
    egui::IconData {
        rgba: icon.into_raw(),
        width: SIDE,
        height: SIDE,
    }
}

pub fn panel_frame() -> Frame {
    Frame::default().fill(PANEL).inner_margin(Margin::same(10))
}

pub fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .size(11.0)
            .color(MUTED)
            .strong(),
    );
}

pub fn muted(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(egui::RichText::new(text).color(MUTED).size(12.0));
}

fn solid_button(text: &str, fill: Color32) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text.to_string())
            .color(Color32::WHITE)
            .size(13.0)
            .strong(),
    )
    .fill(fill)
    .stroke(Stroke::NONE)
    .corner_radius(3)
    .min_size(egui::vec2(0.0, 28.0))
}

/// The one action a window is for.
pub fn accent_button(text: &str) -> egui::Button<'static> {
    // A little darker than the logo, so white text stays readable on it.
    solid_button(text, Color32::from_rgb(222, 49, 56))
}

pub fn teal_button(text: &str) -> egui::Button<'static> {
    solid_button(text, TEAL)
}

/// A slider that limits what the user can pick but never alters a value just by
/// showing it. Imported movies use scales and lengths outside our ranges.
pub fn slider<N: egui::emath::Numeric>(
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
) -> egui::Slider<'_> {
    egui::Slider::new(value, range).clamping(egui::SliderClamping::Edits)
}

pub fn color32(hex: &str, fallback: Color32) -> Color32 {
    zapper_core::parse_hex(hex)
        .map(|c| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
        .unwrap_or(fallback)
}

pub fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The editor must stay dark whatever the desktop asks for.
    #[test]
    fn stays_dark_on_a_light_desktop() {
        let ctx = egui::Context::default();
        configure(&ctx);
        let input = egui::RawInput {
            system_theme: Some(egui::Theme::Light),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            assert_eq!(ctx.theme(), egui::Theme::Dark);
            assert_eq!(ctx.style().visuals.panel_fill, PANEL);
        });
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let v = ctx.style_of(theme).visuals.clone();
            for fill in [v.panel_fill, v.window_fill, v.extreme_bg_color, v.faint_bg_color] {
                assert!(fill.r().max(fill.g()).max(fill.b()) < 80, "{fill:?} is bright");
            }
        }
    }
}
