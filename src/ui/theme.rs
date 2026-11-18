//! Minimalist dark theme palette, Windows Cyrillic font fallback, and shared UI primitives.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self,
    epaint::text::{FontInsert, FontPriority, InsertFontFamily},
    Color32, CornerRadius, FontData, FontFamily, FontId, Margin, Stroke, TextStyle, Vec2,
};

/// Main window background canvas (`#0F1117`).
pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0F, 0x11, 0x17);
/// Card and navigation sidebar surface (`#171A21`).
pub const BG_SURFACE: Color32 = Color32::from_rgb(0x17, 0x1A, 0x21);
/// Elevated nested card and input surface (`#1E232D`).
pub const BG_SURFACE_ELEVATED: Color32 = Color32::from_rgb(0x1E, 0x23, 0x2D);
/// Subtle 1px card/divider border (`#232834`).
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x23, 0x28, 0x34);

/// AttackShark signature crimson accent (`#E80929`).
pub const ACCENT_CRIMSON: Color32 = Color32::from_rgb(0xE8, 0x09, 0x29);
/// Highlighted hover variant for crimson primary controls (`#FF2442`).
pub const ACCENT_CRIMSON_HOVER: Color32 = Color32::from_rgb(0xFF, 0x24, 0x42);
/// Secondary informational cyan accent (`#00D2FF`).
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x00, 0xD2, 0xFF);

/// Positive / healthy status green (`#22C55E`).
pub const STATUS_GREEN: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
/// Warning / medium battery amber (`#F59E0B`).
pub const STATUS_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
/// Neutral disconnected slate (`#64748B`).
pub const STATUS_SLATE: Color32 = Color32::from_rgb(0x64, 0x74, 0x8B);

/// Primary crisp foreground text (`#F3F4F6`).
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF3, 0xF4, 0xF6);
/// Muted secondary caption text (`#9CA3AF`).
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x9C, 0xA3, 0xAF);

/// Configures the minimalist dark theme, spacing, rounding, and Cyrillic-capable fonts on `ctx`.
pub fn configure_theme(ctx: &egui::Context) {
    install_cyrillic_system_fonts(ctx);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_SURFACE;
    visuals.extreme_bg_color = Color32::from_rgb(0x0B, 0x0D, 0x12);
    visuals.faint_bg_color = BG_SURFACE_ELEVATED;
    visuals.code_bg_color = BG_SURFACE_ELEVATED;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.weak_text_color = Some(TEXT_MUTED);
    visuals.hyperlink_color = ACCENT_CYAN;
    visuals.warn_fg_color = STATUS_AMBER;
    visuals.error_fg_color = ACCENT_CRIMSON;
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.window_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.slider_trailing_fill = true;

    visuals.selection.bg_fill = ACCENT_CRIMSON;
    visuals.selection.stroke = Stroke::new(1.0, TEXT_PRIMARY);

    let round_6 = CornerRadius::same(6);
    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = round_6;

    visuals.widgets.inactive.bg_fill = BG_SURFACE_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_SURFACE_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = round_6;

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x28, 0x2E, 0x3C);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x28, 0x2E, 0x3C);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x3B, 0x43, 0x56));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = round_6;

    visuals.widgets.active.bg_fill = ACCENT_CRIMSON;
    visuals.widgets.active.weak_bg_fill = ACCENT_CRIMSON;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_CRIMSON_HOVER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = round_6;

    visuals.widgets.open.bg_fill = BG_SURFACE_ELEVATED;
    visuals.widgets.open.weak_bg_fill = BG_SURFACE_ELEVATED;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT_CYAN);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.open.corner_radius = round_6;

    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.window_margin = Margin::same(16);
        style.spacing.interact_size = Vec2::new(40.0, 26.0);
        style.spacing.slider_width = 180.0;
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(19.0, FontFamily::Proportional),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(13.5, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        );
    });
}

fn windows_fonts_dir() -> PathBuf {
    match std::env::var_os("WINDIR").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("Fonts"),
        None => PathBuf::from(r"C:\Windows\Fonts"),
    }
}

fn read_first_existing_font(candidates: &[&str]) -> Option<Vec<u8>> {
    let dir = windows_fonts_dir();
    for name in candidates {
        let path: PathBuf = dir.join(name);
        if Path::new(&path).is_file() {
            if let Ok(bytes) = std::fs::read(&path) {
                return Some(bytes);
            }
        }
    }
    None
}

/// Installs native Windows fonts (`segoeui.ttf` / `arial.ttf` and `consola.ttf`) with
/// highest priority when present, keeping egui's built-in Cyrillic-capable `Ubuntu-Light`,
/// `Hack-Regular`, and `egui-icons` intact as fallbacks.
fn install_cyrillic_system_fonts(ctx: &egui::Context) {
    if let Some(ui_bytes) = read_first_existing_font(&["segoeui.ttf", "arial.ttf"]) {
        ctx.add_font(FontInsert::new(
            "windows_ui",
            FontData::from_owned(ui_bytes),
            vec![InsertFontFamily {
                family: FontFamily::Proportional,
                priority: FontPriority::Highest,
            }],
        ));
    }

    if let Some(mono_bytes) = read_first_existing_font(&["consola.ttf", "lucon.ttf"]) {
        ctx.add_font(FontInsert::new(
            "windows_mono",
            FontData::from_owned(mono_bytes),
            vec![InsertFontFamily {
                family: FontFamily::Monospace,
                priority: FontPriority::Highest,
            }],
        ));
    }
}

/// Standard surface card container (`#171A21`, 1px `#232834` border, 8px radius, 16px padding).
pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(16))
}

/// Compact inner sub-card container (`#1E232D`, 1px `#232834` border, 6px radius, 10px padding).
pub fn subcard_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_SURFACE_ELEVATED)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(10))
}

/// Renders a crisp section heading label.
pub fn section_title(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(15.0)
            .strong()
            .color(TEXT_PRIMARY),
    );
}

/// Renders a muted caption / secondary label.
pub fn muted_label(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(12.0).color(TEXT_MUTED));
}

/// Renders a compact rounded status badge pill.
pub fn badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.5).strong().color(fg));
        });
}

/// Renders a selectable pill button highlighted with crimson accent when `selected`.
pub fn pill_button(ui: &mut egui::Ui, selected: bool, text: &str) -> egui::Response {
    let fill = if selected {
        ACCENT_CRIMSON
    } else {
        BG_SURFACE_ELEVATED
    };
    let stroke = if selected {
        Stroke::new(1.0, ACCENT_CRIMSON_HOVER)
    } else {
        Stroke::new(1.0, BORDER_SUBTLE)
    };
    let label_color = if selected {
        Color32::WHITE
    } else {
        TEXT_PRIMARY
    };

    ui.add(
        egui::Button::new(egui::RichText::new(text).size(12.5).color(label_color))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(6)),
    )
}

/// Renders a primary crimson action button.
pub fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .size(13.0)
                .strong()
                .color(Color32::WHITE),
        )
        .fill(ACCENT_CRIMSON)
        .stroke(Stroke::new(1.0, ACCENT_CRIMSON_HOVER))
        .corner_radius(CornerRadius::same(6)),
    )
}

/// Renders a destructive action button with tinted crimson styling.
pub fn danger_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .size(12.5)
                .strong()
                .color(Color32::from_rgb(0xFF, 0x8A, 0x99)),
        )
        .fill(Color32::from_rgb(0x3B, 0x12, 0x19))
        .stroke(Stroke::new(1.0, ACCENT_CRIMSON))
        .corner_radius(CornerRadius::same(6)),
    )
}

/// Returns the semantic status color matching a battery charge percentage.
#[must_use]
pub const fn battery_color(percent: u8) -> Color32 {
    if percent >= 50 {
        STATUS_GREEN
    } else if percent >= 20 {
        STATUS_AMBER
    } else {
        ACCENT_CRIMSON
    }
}

/// Draws a sleek horizontal battery bar with percentage and optional charging bolt.
pub fn battery_bar(ui: &mut egui::Ui, percent: Option<u8>, is_charging: bool, connected: bool) {
    let clamped = if connected {
        percent.map(|p| p.min(100))
    } else {
        None
    };

    let fill_color = match clamped {
        Some(pct) => battery_color(pct),
        None => STATUS_SLATE,
    };

    let desired_size = Vec2::new(160.0, 12.0);
    let (rect, _) = ui.allocate_exact_size(desired_size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(4), BG_CANVAS);
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0, BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );

        if let Some(pct) = clamped {
            let ratio = f32::from(pct) / 100.0;
            if ratio > 0.0 {
                let fill_rect = egui::Rect::from_min_size(
                    rect.min,
                    Vec2::new((rect.width() * ratio).max(4.0), rect.height()),
                );
                painter.rect_filled(fill_rect, CornerRadius::same(4), fill_color);
            }
        }
    }

    let label = match clamped {
        Some(pct) if is_charging => format!("{pct}% ⚡"),
        Some(pct) => format!("{pct}%"),
        None => "--%".to_owned(),
    };
    ui.label(egui::RichText::new(label).strong().color(fill_color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_egui_fonts_contain_cyrillic_glyphs() {
        let mut fonts = egui::epaint::text::Fonts::new(
            egui::epaint::text::TextOptions::default(),
            egui::FontDefinitions::default(),
        );
        let prop = FontId::new(14.0, FontFamily::Proportional);
        let mono = FontId::new(14.0, FontFamily::Monospace);

        assert!(fonts.has_glyphs(&prop, "AttackShark R6 Привет Мышь Заряд Профиль"));
        assert!(fonts.has_glyphs(&mono, "0123456789 АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ"));
    }

    #[test]
    fn battery_color_matches_tray_thresholds() {
        assert_eq!(battery_color(100), STATUS_GREEN);
        assert_eq!(battery_color(50), STATUS_GREEN);
        assert_eq!(battery_color(49), STATUS_AMBER);
        assert_eq!(battery_color(20), STATUS_AMBER);
        assert_eq!(battery_color(19), ACCENT_CRIMSON);
        assert_eq!(battery_color(0), ACCENT_CRIMSON);
    }
}
