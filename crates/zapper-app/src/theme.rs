//! Shared visual language for Zapper's dark editor.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, Frame, Margin, Stroke};

pub const BG: Color32 = Color32::from_rgb(16, 19, 26);
pub const PANEL: Color32 = Color32::from_rgb(24, 28, 38);
pub const PANEL_ALT: Color32 = Color32::from_rgb(31, 36, 48);
pub const CARD: Color32 = Color32::from_rgb(37, 43, 58);
pub const ACCENT: Color32 = Color32::from_rgb(244, 162, 54);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(150, 99, 36);
pub const CYAN: Color32 = Color32::from_rgb(84, 205, 214);
pub const TEXT: Color32 = Color32::from_rgb(233, 236, 244);
pub const MUTED: Color32 = Color32::from_rgb(142, 151, 171);
pub const DANGER: Color32 = Color32::from_rgb(235, 96, 96);
pub const BUBBLE: Color32 = Color32::from_rgb(255, 255, 255);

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

    let mut style = (*ctx.style()).clone();
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(55, 63, 82));
    v.extreme_bg_color = Color32::from_rgb(13, 16, 22);
    v.faint_bg_color = PANEL_ALT;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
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
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(47, 54, 70));
    v.widgets.inactive.bg_fill = CARD;
    v.widgets.inactive.weak_bg_fill = CARD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(52, 60, 78));
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.bg_fill = Color32::from_rgb(49, 57, 75);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(49, 57, 75);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_DIM);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.bg_fill = ACCENT_DIM;
    v.widgets.active.weak_bg_fill = ACCENT_DIM;
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.open.bg_fill = CARD;

    style.visuals = v;
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 26.0;
    ctx.set_style(style);
}

pub fn panel_frame() -> Frame {
    Frame::default().fill(PANEL).inner_margin(Margin::same(10))
}

pub fn card_frame() -> Frame {
    Frame::default()
        .fill(PANEL_ALT)
        .stroke(Stroke::new(1.0, Color32::from_rgb(48, 55, 71)))
        .corner_radius(8)
        .inner_margin(Margin::same(10))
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

pub fn accent_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text.to_string())
            .color(Color32::from_rgb(24, 20, 12))
            .strong(),
    )
    .fill(ACCENT)
    .stroke(Stroke::new(0.0, Color32::TRANSPARENT))
    .corner_radius(6)
}

pub fn ghost_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).color(TEXT)).fill(PANEL_ALT)
}

pub fn color32(hex: &str, fallback: Color32) -> Color32 {
    zapper_core::parse_hex(hex)
        .map(|c| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
        .unwrap_or(fallback)
}

pub fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}
