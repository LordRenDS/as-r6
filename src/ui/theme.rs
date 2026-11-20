//! Minimalist dark theme palette, Windows Cyrillic font fallback, and shared UI primitives.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self,
    epaint::text::{FontInsert, FontPriority, FontTweak, InsertFontFamily},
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
/// Charging indicator bolt highlight gold (`#FACC15`).
pub const CHARGING_BOLT_GOLD: Color32 = Color32::from_rgb(0xFA, 0xCC, 0x15);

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
            FontId::new(13.0, FontFamily::Monospace),
        );
    });
}

pub(crate) fn font_y_offset_factor(filename: &str) -> f32 {
    match filename {
        "segoeui.ttf" => -0.064,
        "arial.ttf" => 0.028,
        "consola.ttf" => 0.162,
        "lucon.ttf" => 0.061,
        _ => 0.0,
    }
}

fn windows_fonts_dir() -> PathBuf {
    match std::env::var_os("WINDIR").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("Fonts"),
        None => PathBuf::from(r"C:\Windows\Fonts"),
    }
}

fn read_first_existing_font(candidates: &[&'static str]) -> Option<(&'static str, Vec<u8>)> {
    let dir = windows_fonts_dir();
    for &name in candidates {
        let path: PathBuf = dir.join(name);
        if Path::new(&path).is_file() {
            if let Ok(bytes) = std::fs::read(&path) {
                return Some((name, bytes));
            }
        }
    }
    None
}

/// Installs native Windows fonts (`segoeui.ttf` / `arial.ttf` and `consola.ttf`) with
/// highest priority when present, keeping egui's built-in Cyrillic-capable `Ubuntu-Light`,
/// `Hack-Regular`, and `egui-icons` intact as fallbacks.
fn install_cyrillic_system_fonts(ctx: &egui::Context) {
    if let Some((name, ui_bytes)) = read_first_existing_font(&["segoeui.ttf", "arial.ttf"]) {
        ctx.add_font(FontInsert::new(
            "windows_ui",
            FontData::from_owned(ui_bytes).tweak(FontTweak {
                y_offset_factor: font_y_offset_factor(name),
                ..Default::default()
            }),
            vec![InsertFontFamily {
                family: FontFamily::Proportional,
                priority: FontPriority::Highest,
            }],
        ));
    }

    if let Some((name, mono_bytes)) = read_first_existing_font(&["consola.ttf", "lucon.ttf"]) {
        ctx.add_font(FontInsert::new(
            "windows_mono",
            FontData::from_owned(mono_bytes).tweak(FontTweak {
                y_offset_factor: font_y_offset_factor(name),
                ..Default::default()
            }),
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

fn badge_frame(fg: Color32, bg: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, fg.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 3))
}

/// Renders a compact rounded status badge pill.
pub fn badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    badge_frame(fg, bg).show(ui, |ui| {
        ui.label(egui::RichText::new(text).size(11.5).strong().color(fg));
    });
}

/// Paints a crisp vector charging lightning bolt icon of logical `height` in `color`.
pub fn draw_charging_bolt(ui: &mut egui::Ui, height: f32, color: Color32) {
    let desired_size = Vec2::new((height * 0.65).round().max(6.0), height);
    let (rect, _) = ui.allocate_exact_size(desired_size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let pt = |nx: f32, ny: f32| rect.min + Vec2::new(nx * rect.width(), ny * rect.height());
        let painter = ui.painter();
        painter.add(egui::Shape::convex_polygon(
            vec![pt(0.62, 0.04), pt(0.06, 0.56), pt(0.56, 0.56)],
            color,
            Stroke::NONE,
        ));
        painter.add(egui::Shape::convex_polygon(
            vec![pt(0.94, 0.44), pt(0.38, 0.96), pt(0.44, 0.44)],
            color,
            Stroke::NONE,
        ));
    }
}

/// Renders a compact battery percentage badge with a vector charging bolt when `is_charging`.
pub fn battery_badge(ui: &mut egui::Ui, percent: u8, is_charging: bool) {
    let percent = percent.min(100);
    let fg = battery_color(percent);
    badge_frame(fg, BG_SURFACE_ELEVATED).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                egui::RichText::new(format!("{percent}%"))
                    .size(11.5)
                    .strong()
                    .color(fg),
            );
            if is_charging {
                draw_charging_bolt(ui, 12.0, CHARGING_BOLT_GOLD);
            }
        });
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
        Some(pct) => format!("{pct}%"),
        None => "--%".to_owned(),
    };
    ui.label(egui::RichText::new(label).strong().color(fill_color));
    if clamped.is_some() && is_charging {
        draw_charging_bolt(ui, 13.5, CHARGING_BOLT_GOLD);
    }
}

/// Unsigned integer field type supported by [`numeric_input`].
pub trait NumericField: Copy + PartialEq {
    /// Converts the field value into a `u64` for uniform parsing, stepping, and clamping.
    fn to_u64(self) -> u64;
    /// Converts a clamped `u64` back into the concrete field type (saturating at `MAX`).
    fn from_u64(val: u64) -> Self;
}

macro_rules! impl_numeric_field_widening {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl NumericField for $ty {
                fn to_u64(self) -> u64 {
                    u64::from(self)
                }

                fn from_u64(val: u64) -> Self {
                    Self::try_from(val).unwrap_or(Self::MAX)
                }
            }
        )+
    };
}

impl_numeric_field_widening!(u8, u16, u32);

impl NumericField for u64 {
    fn to_u64(self) -> u64 {
        self
    }

    fn from_u64(val: u64) -> Self {
        val
    }
}

/// Outcome returned by [`numeric_input`] for the current UI frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NumericInputResponse {
    /// Whether the bound numeric value changed during this frame.
    pub changed: bool,
    /// Whether the edit was committed via Enter, focus loss, or stepper arrow keys.
    pub committed: bool,
}

#[derive(Clone, Default)]
struct NumericEditBuffer {
    text: String,
    last_external: u64,
    last_pass: u64,
    modified: bool,
}

struct NumericBounds {
    lo: u64,
    hi: u64,
    step: u64,
}

impl NumericBounds {
    fn new(min: u64, max: u64, step: u64) -> Self {
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        Self { lo, hi, step }
    }

    fn parse_and_clamp(&self, raw: &str) -> Option<u64> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let parsed: u64 = trimmed.parse().ok()?;
        let snapped = if self.step > 1 {
            (parsed.saturating_add(self.step / 2) / self.step).saturating_mul(self.step)
        } else {
            parsed
        };
        Some(snapped.clamp(self.lo, self.hi))
    }

    fn is_exact_step(&self, val: u64) -> bool {
        (self.lo..=self.hi).contains(&val) && (self.step <= 1 || val.is_multiple_of(self.step))
    }

    fn step_value(&self, base: u64, up: usize, down: usize) -> u64 {
        let stepped = if up > down {
            let delta = ((up - down) as u64).saturating_mul(self.step);
            base.saturating_add(delta)
        } else {
            let delta = ((down - up) as u64).saturating_mul(self.step);
            base.saturating_sub(delta)
        };
        stepped.clamp(self.lo, self.hi)
    }

    fn apply<N: NumericField>(
        &self,
        raw: &str,
        modified: bool,
        value: &mut N,
        current: &mut u64,
        out: &mut NumericInputResponse,
    ) {
        if let Some(v) = self.parse_and_clamp(raw) {
            if v != *current {
                *value = N::from_u64(v);
                *current = v;
                out.changed = true;
                out.committed = true;
            } else if modified {
                out.committed = true;
            }
        }
    }
}

/// Parses an unsigned integer string, snaps to `step` when `step > 1`, and clamps to `min..=max`.
#[must_use]
pub fn parse_and_clamp_u64(raw: &str, min: u64, max: u64, step: u64) -> Option<u64> {
    NumericBounds::new(min, max, step).parse_and_clamp(raw)
}

/// Renders a clean, centered numeric text input with ASCII-digit filtering, arrow-key
/// stepping, Enter/blur commit, Escape revert, and optional trailing unit suffix.
#[allow(clippy::too_many_arguments)]
pub fn numeric_input<N: NumericField>(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    step: N,
    desired_width: f32,
    suffix: Option<&str>,
) -> NumericInputResponse {
    let id = ui.make_persistent_id(id_salt);
    let pass_nr = ui.ctx().cumulative_pass_nr();
    let bounds = NumericBounds::new(
        (*range.start()).to_u64(),
        (*range.end()).to_u64(),
        step.to_u64().max(1),
    );
    let mut current = (*value).to_u64();
    let mut out = NumericInputResponse::default();

    let pressed_escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let had_focus_before = ui.memory(|m| m.has_focus(id));
    let prior_buffer = ui.data_mut(|d| d.remove_temp::<NumericEditBuffer>(id));

    let (mut text, mut modified) = if had_focus_before {
        match prior_buffer {
            Some(buf) if buf.last_external == current => (buf.text, buf.modified),
            _ => (current.to_string(), false),
        }
    } else {
        // Handle focus lost prior to this widget's pass (e.g., Shift+Tab or clicking elsewhere).
        if !pressed_escape {
            if let Some(buf) = prior_buffer
                .filter(|b| b.last_external == current && pass_nr.saturating_sub(b.last_pass) <= 1)
            {
                bounds.apply(&buf.text, buf.modified, value, &mut current, &mut out);
            }
        }
        (current.to_string(), false)
    };

    if had_focus_before && !pressed_escape {
        let (up, down) = ui.input_mut(|i| {
            (
                i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.count_and_consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
            )
        });
        if up != down {
            let base = bounds
                .parse_and_clamp(&text)
                .unwrap_or(current)
                .clamp(bounds.lo, bounds.hi);
            let next = bounds.step_value(base, up, down);
            if next != current {
                *value = N::from_u64(next);
                current = next;
                out.changed = true;
                out.committed = true;
            }
            text = next.to_string();
            modified = false;
        }
    }

    let text_before_edit = text.clone();
    let resp = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let resp = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id(id)
                    .desired_width(desired_width)
                    .align(egui::Align2::CENTER_CENTER)
                    .margin(Margin::symmetric(6, 4)),
            );
            if let Some(sfx) = suffix {
                ui.label(egui::RichText::new(sfx).size(12.5).color(TEXT_MUTED));
            }
            resp
        })
        .inner;

    text.retain(|c| c.is_ascii_digit());

    if resp.gained_focus() {
        let fresh = current.to_string();
        ui.data_mut(|d| {
            d.insert_temp(
                id,
                NumericEditBuffer {
                    text: fresh,
                    last_external: current,
                    last_pass: pass_nr,
                    modified: false,
                },
            );
        });
        return out;
    }

    if resp.has_focus() && pressed_escape {
        resp.surrender_focus();
        return NumericInputResponse {
            changed: false,
            committed: false,
        };
    }

    let commit_on_enter = resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if commit_on_enter {
        resp.surrender_focus();
    }

    if commit_on_enter || resp.lost_focus() || (had_focus_before && !resp.has_focus()) {
        if commit_on_enter || (had_focus_before && !pressed_escape) {
            bounds.apply(
                &text,
                modified || text != text_before_edit,
                value,
                &mut current,
                &mut out,
            );
            ui.ctx().request_repaint();
        }
        return out;
    }

    if resp.has_focus() {
        if text != text_before_edit {
            modified = true;
            if let Ok(v) = text.parse::<u64>() {
                if bounds.is_exact_step(v) && v != current {
                    *value = N::from_u64(v);
                    current = v;
                    out.changed = true;
                }
            }
        }
        ui.data_mut(|d| {
            d.insert_temp(
                id,
                NumericEditBuffer {
                    text,
                    last_external: current,
                    last_pass: pass_nr,
                    modified,
                },
            );
        });
    }

    out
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

    #[test]
    fn font_y_offset_factors_match_calibrated_windows_metrics() {
        assert!((font_y_offset_factor("segoeui.ttf") - (-0.064)).abs() < f32::EPSILON);
        assert!((font_y_offset_factor("arial.ttf") - 0.028).abs() < f32::EPSILON);
        assert!((font_y_offset_factor("consola.ttf") - 0.162).abs() < f32::EPSILON);
        assert!((font_y_offset_factor("lucon.ttf") - 0.061).abs() < f32::EPSILON);
        assert!(font_y_offset_factor("unknown.ttf").abs() < f32::EPSILON);
    }

    #[test]
    fn parse_and_clamp_u64_handles_ranges_steps_and_invalid_input() {
        // Invalid, empty, negative, or non-integer strings return None.
        assert_eq!(parse_and_clamp_u64("", 50, 42_000, 50), None);
        assert_eq!(parse_and_clamp_u64("   ", 50, 42_000, 50), None);
        assert_eq!(parse_and_clamp_u64("-50", 50, 42_000, 50), None);
        assert_eq!(parse_and_clamp_u64("abc", 50, 42_000, 50), None);
        assert_eq!(parse_and_clamp_u64("1600.5", 50, 42_000, 50), None);
        assert_eq!(
            parse_and_clamp_u64("99999999999999999999999", 50, 42_000, 50),
            None
        );

        // Whitespace trimming and step snapping (step = 50).
        assert_eq!(parse_and_clamp_u64("  1600  ", 50, 42_000, 50), Some(1600));
        assert_eq!(parse_and_clamp_u64("824", 50, 42_000, 50), Some(800));
        assert_eq!(parse_and_clamp_u64("825", 50, 42_000, 50), Some(850));
        assert_eq!(parse_and_clamp_u64("826", 50, 42_000, 50), Some(850));

        // Clamping to bounds (with and without stepping).
        assert_eq!(parse_and_clamp_u64("0", 50, 42_000, 50), Some(50));
        assert_eq!(parse_and_clamp_u64("10", 50, 42_000, 50), Some(50));
        assert_eq!(parse_and_clamp_u64("99999", 50, 42_000, 50), Some(42_000));
        assert_eq!(
            parse_and_clamp_u64(&u64::MAX.to_string(), 50, 42_000, 50),
            Some(42_000)
        );

        assert_eq!(parse_and_clamp_u64("0", 1, 60_000, 1), Some(1));
        assert_eq!(parse_and_clamp_u64("75000", 1, 60_000, 1), Some(60_000));
        assert_eq!(parse_and_clamp_u64("42", 1, 100, 0), Some(42));

        // Inverted min/max bounds still clamp cleanly without panicking.
        assert_eq!(parse_and_clamp_u64("75", 100, 50, 1), Some(75));
        assert_eq!(parse_and_clamp_u64("10", 100, 50, 1), Some(50));
        assert_eq!(parse_and_clamp_u64("200", 100, 50, 1), Some(100));
    }
}
