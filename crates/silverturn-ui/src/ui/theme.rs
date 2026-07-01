//! Visual theme: palette, fonts, egui style.
//!
//! The palette avoids pure black and pure white: dark mode is a graded set of
//! cool-neutral surfaces over a near-black canvas so photographs read with
//! correct contrast, and light mode is a warm paper set. Depth comes from the
//! elevation ladder in [`super::tokens`], not from heavy borders.
//!
//! Fonts are config-driven (see [`FontConfig`]) so the typeface can be swapped
//! later from Preferences or by editing the saved UI-state file.

use eframe::egui::{self, Color32};
use std::path::PathBuf;
#[cfg(target_os = "windows")]
use std::sync::Arc;

use super::tokens;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiLanguage {
    #[default]
    English,
    Japanese,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiTheme {
    #[default]
    Dark,
    Light,
}

/// The full colour palette used throughout the UI.
#[derive(Debug, Clone, Copy)]
pub struct UiPalette {
    pub background: Color32,
    pub chrome: Color32,
    pub panel: Color32,
    pub panel_alt: Color32,
    pub panel_hover: Color32,
    pub workspace: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_subtle: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub glass_highlight: Color32,
    pub warning: Color32,
    pub success: Color32,
    pub danger: Color32,
    pub shadow: Color32,
}

/// Swappable font configuration. Stored in the UI-state file and applied at
/// startup; can also be edited live from Preferences → Appearance.
#[derive(Debug, Clone, PartialEq)]
pub struct FontConfig {
    /// Latin / numeric families, in preference order.
    pub latin_families: Vec<String>,
    /// Japanese families, in preference order (fallback coverage).
    pub jp_families: Vec<String>,
    /// Optional explicit font file to load first (absolute path).
    pub custom_font_path: Option<PathBuf>,
    /// Whole-UI zoom factor (applied via egui zoom factor).
    pub ui_scale: f32,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            latin_families: vec!["Segoe UI Variable".to_string(), "Segoe UI".to_string()],
            jp_families: vec![
                "Yu Gothic".to_string(),
                "Meiryo".to_string(),
                "BIZ UDGothic".to_string(),
                "Noto Sans JP".to_string(),
            ],
            custom_font_path: None,
            ui_scale: 1.0,
        }
    }
}

impl FontConfig {
    pub const MIN_SCALE: f32 = 0.8;
    pub const MAX_SCALE: f32 = 1.5;

    pub fn clamped_scale(&self) -> f32 {
        self.ui_scale.clamp(Self::MIN_SCALE, Self::MAX_SCALE)
    }
}

impl UiLanguage {
    pub fn as_config_value(self) -> &'static str {
        match self {
            UiLanguage::English => "en",
            UiLanguage::Japanese => "ja",
        }
    }

    pub fn from_config_value(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "en" | "english" => Some(UiLanguage::English),
            "ja" | "jp" | "japanese" => Some(UiLanguage::Japanese),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UiLanguage::English => "English",
            UiLanguage::Japanese => "日本語",
        }
    }
}

impl UiTheme {
    pub fn as_config_value(self) -> &'static str {
        match self {
            UiTheme::Dark => "dark",
            UiTheme::Light => "light",
        }
    }

    pub fn from_config_value(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(UiTheme::Dark),
            "light" => Some(UiTheme::Light),
            _ => None,
        }
    }

    pub fn label(self, ui_language: UiLanguage) -> &'static str {
        match (self, ui_language) {
            (UiTheme::Dark, UiLanguage::English) => "Dark",
            (UiTheme::Dark, UiLanguage::Japanese) => "ダーク",
            (UiTheme::Light, UiLanguage::English) => "Light",
            (UiTheme::Light, UiLanguage::Japanese) => "ライト",
        }
    }

    pub fn palette(self) -> UiPalette {
        match self {
            UiTheme::Dark => UiPalette {
                background: Color32::from_rgb(22, 23, 26),
                chrome: Color32::from_rgb(28, 29, 33),
                panel: Color32::from_rgb(33, 35, 41),
                panel_alt: Color32::from_rgb(42, 44, 51),
                panel_hover: Color32::from_rgb(51, 54, 62),
                workspace: Color32::from_rgb(18, 19, 22),
                border: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                border_strong: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                text: Color32::from_rgb(236, 237, 239),
                text_muted: Color32::from_rgb(164, 167, 174),
                text_subtle: Color32::from_rgb(110, 113, 120),
                accent: Color32::from_rgb(91, 157, 239),
                accent_soft: Color32::from_rgba_unmultiplied(91, 157, 239, 40),
                glass_highlight: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                warning: Color32::from_rgb(224, 168, 90),
                success: Color32::from_rgb(111, 191, 139),
                danger: Color32::from_rgb(224, 105, 122),
                shadow: Color32::from_black_alpha(120),
            },
            UiTheme::Light => UiPalette {
                background: Color32::from_rgb(236, 235, 231),
                chrome: Color32::from_rgb(245, 244, 241),
                panel: Color32::from_rgb(251, 250, 247),
                panel_alt: Color32::from_rgb(236, 234, 229),
                panel_hover: Color32::from_rgb(225, 223, 217),
                workspace: Color32::from_rgb(196, 195, 191),
                border: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
                border_strong: Color32::from_rgba_unmultiplied(0, 0, 0, 50),
                text: Color32::from_rgb(32, 33, 31),
                text_muted: Color32::from_rgb(90, 91, 87),
                text_subtle: Color32::from_rgb(138, 139, 133),
                accent: Color32::from_rgb(47, 119, 214),
                accent_soft: Color32::from_rgba_unmultiplied(47, 119, 214, 34),
                glass_highlight: Color32::from_rgba_unmultiplied(255, 255, 255, 200),
                warning: Color32::from_rgb(180, 117, 31),
                success: Color32::from_rgb(30, 138, 83),
                danger: Color32::from_rgb(194, 59, 94),
                shadow: Color32::from_black_alpha(38),
            },
        }
    }
}

/// Install fonts from a [`FontConfig`]. Call on startup and again whenever the
/// font configuration changes.
pub fn configure_fonts(ctx: &egui::Context, font_config: &FontConfig) {
    #[cfg(target_os = "windows")]
    {
        let mut fonts = egui::FontDefinitions::default();
        let mut latin_keys: Vec<String> = Vec::new();
        let mut jp_keys: Vec<String> = Vec::new();

        // 1. Optional explicit custom font file (highest Latin priority).
        if let Some(path) = &font_config.custom_font_path {
            if let Ok(bytes) = std::fs::read(path) {
                let key = "user-custom-font".to_string();
                fonts
                    .font_data
                    .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
                latin_keys.push(key);
            }
        }

        // 2. Latin families, then 3. Japanese families.
        for family in &font_config.latin_families {
            if let Some((key, bytes)) = load_family_font(family) {
                fonts
                    .font_data
                    .entry(key.clone())
                    .or_insert_with(|| Arc::new(egui::FontData::from_owned(bytes)));
                latin_keys.push(key);
            }
        }
        for family in &font_config.jp_families {
            if let Some((key, bytes)) = load_family_font(family) {
                fonts
                    .font_data
                    .entry(key.clone())
                    .or_insert_with(|| Arc::new(egui::FontData::from_owned(bytes)));
                jp_keys.push(key);
            }
        }

        // Proportional: [custom, latin…, jp…, <egui defaults>].
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            let mut at = 0usize;
            for key in latin_keys.iter().chain(jp_keys.iter()) {
                if !list.contains(key) {
                    list.insert(at, key.clone());
                    at += 1;
                }
            }
        }
        // Monospace: keep egui's Hack at the front for tabular digits, append
        // JP + latin afterwards for glyph coverage in mono contexts (paths).
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            for key in jp_keys.iter().chain(latin_keys.iter()) {
                if !list.contains(key) {
                    list.push(key.clone());
                }
            }
        }

        if !fonts.font_data.is_empty() {
            ctx.set_fonts(fonts);
        }
    }

    #[cfg(not(target_os = "windows"))]
    let _ = (ctx, font_config);
}

#[cfg(target_os = "windows")]
fn load_family_font(family: &str) -> Option<(String, Vec<u8>)> {
    let font_dir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");

    for file in font_file_candidates(family) {
        let path = font_dir.join(&file);
        if let Ok(bytes) = std::fs::read(&path) {
            return Some((format!("win-{file}"), bytes));
        }
    }
    None
}

/// Map a font family display name to candidate Windows font file names.
#[cfg(target_os = "windows")]
fn font_file_candidates(family: &str) -> Vec<String> {
    let normalized = family.trim().to_ascii_lowercase();
    let mapped: &[&str] = match normalized.as_str() {
        "segoe ui variable" | "segoe ui var" => &["SegUIVar.ttf"],
        "segoe ui" => &["segoeui.ttf"],
        "aptos" => &["Aptos.ttf"],
        "yu gothic" | "游ゴシック" => &["YuGothR.ttc", "YuGothM.ttc"],
        "yu gothic ui" => &["YuGothR.ttc"],
        "meiryo" | "メイリオ" => &["meiryo.ttc"],
        "biz udgothic" | "biz ud gothic" => &["BIZ-UDGothicR.ttc"],
        "noto sans jp" => &["NotoSansJP-VF.ttf", "NotoSansCJKjp-Regular.otf"],
        "ms gothic" => &["msgothic.ttc"],
        "yu mincho" => &["yumin.ttf"],
        _ => &[],
    };
    let mut out: Vec<String> = mapped.iter().map(|s| s.to_string()).collect();
    let lower = family.to_ascii_lowercase();
    if lower.ends_with(".ttf") || lower.ends_with(".ttc") || lower.ends_with(".otf") {
        out.push(family.to_string());
    } else if out.is_empty() {
        let compact: String = family.chars().filter(|c| !c.is_whitespace()).collect();
        out.push(format!("{compact}.ttf"));
        out.push(format!("{compact}.ttc"));
        out.push(format!("{compact}.otf"));
    }
    out
}

/// Apply the whole-UI zoom factor (used for UI scale). Cheap; safe to call
/// every time scale changes.
pub fn apply_ui_scale(ctx: &egui::Context, scale: f32) {
    ctx.set_zoom_factor(scale.clamp(FontConfig::MIN_SCALE, FontConfig::MAX_SCALE));
}

/// Apply the egui style for a given theme. Call once on startup and again
/// whenever the theme toggles.
pub fn configure_visuals(ctx: &egui::Context, ui_theme: UiTheme) {
    let palette = ui_theme.palette();
    let mut style = (*ctx.style()).clone();

    style.animation_time = tokens::MOTION_FAST;
    style.spacing.item_spacing = egui::vec2(tokens::SPACE_SM, tokens::SPACE_SM);
    style.spacing.button_padding = egui::vec2(tokens::SPACE_MD, tokens::SPACE_XS + 2.0);
    style.spacing.menu_margin = egui::Margin::same(tokens::SPACE_SM as i8);
    style.spacing.slider_width = 200.0;
    style.spacing.indent = tokens::SPACE_MD;
    style.spacing.window_margin = egui::Margin::same(tokens::SPACE_LG as i8);
    style.spacing.interact_size.y = 26.0;

    style.visuals = match ui_theme {
        UiTheme::Dark => egui::Visuals::dark(),
        UiTheme::Light => egui::Visuals::light(),
    };

    let window_corner = tokens::radius(tokens::RADIUS_LG);
    let widget_corner = tokens::radius(tokens::RADIUS_SM);
    style.visuals.window_corner_radius = window_corner;
    style.visuals.menu_corner_radius = tokens::radius(tokens::RADIUS_MD);
    style.visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 14],
        blur: 40,
        spread: 0,
        color: palette.shadow,
    };
    style.visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: palette.shadow,
    };
    style.visuals.window_fill = palette.panel;
    style.visuals.panel_fill = palette.background;
    style.visuals.extreme_bg_color = palette.workspace;
    style.visuals.faint_bg_color = palette.panel_alt;
    style.visuals.code_bg_color = palette.panel_alt;
    style.visuals.selection.bg_fill = palette.accent_soft;
    style.visuals.selection.stroke = egui::Stroke::new(1.0, palette.accent);
    style.visuals.hyperlink_color = palette.accent;
    style.visuals.warn_fg_color = palette.warning;
    style.visuals.error_fg_color = palette.danger;
    style.visuals.window_stroke = egui::Stroke::new(1.0, palette.border);

    style.visuals.widgets.noninteractive.bg_fill = palette.panel;
    style.visuals.widgets.noninteractive.weak_bg_fill = palette.panel;
    style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, palette.border);
    style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, palette.text_muted);
    style.visuals.widgets.noninteractive.corner_radius = widget_corner;

    style.visuals.widgets.inactive.bg_fill = palette.panel_alt;
    style.visuals.widgets.inactive.weak_bg_fill = palette.panel_alt;
    style.visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, palette.text);
    style.visuals.widgets.inactive.corner_radius = widget_corner;

    style.visuals.widgets.hovered.bg_fill = palette.panel_hover;
    style.visuals.widgets.hovered.weak_bg_fill = palette.panel_hover;
    style.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, palette.border_strong);
    style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, palette.text);
    style.visuals.widgets.hovered.corner_radius = widget_corner;

    style.visuals.widgets.active.bg_fill = palette.accent_soft;
    style.visuals.widgets.active.weak_bg_fill = palette.accent_soft;
    style.visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, palette.accent);
    style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, palette.text);
    style.visuals.widgets.active.corner_radius = widget_corner;

    style.visuals.widgets.open.bg_fill = palette.panel_hover;
    style.visuals.widgets.open.weak_bg_fill = palette.panel_hover;
    style.visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, palette.border_strong);
    style.visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, palette.text);
    style.visuals.widgets.open.corner_radius = widget_corner;

    style.visuals.override_text_color = Some(palette.text);
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(tokens::TEXT_TITLE),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(tokens::TEXT_BODY),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(tokens::TEXT_LABEL),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional(tokens::TEXT_CAPTION),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::monospace(tokens::TEXT_NUMBER),
    );
    ctx.set_style(style);
}
