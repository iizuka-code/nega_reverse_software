//! Toast notifications.
//!
//! Bottom-left anchored, non-interactive. Used for: status changes that the
//! user should notice, and "live" cards that track backend workers while
//! they run.

use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText};

use super::theme::{UiLanguage, UiPalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastMessage {
    pub text: String,
    pub tone: ToastTone,
    pub created_at: Instant,
}

pub struct LiveCard<'a> {
    pub tone: ToastTone,
    pub title: &'a str,
    pub body: &'a str,
    pub show_spinner: bool,
}

pub fn draw_toasts(
    ctx: &egui::Context,
    palette: UiPalette,
    ui_language: UiLanguage,
    toasts: &[ToastMessage],
    live_cards: &[LiveCard<'_>],
) {
    if toasts.is_empty() && live_cards.is_empty() {
        return;
    }

    ctx.request_repaint_after(Duration::from_millis(60));

    egui::Area::new(egui::Id::new("status_toasts"))
        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(22.0, -48.0))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_width(340.0);
            ui.vertical(|ui| {
                for (index, toast) in toasts.iter().rev().take(3).enumerate() {
                    ui.push_id(
                        (
                            "toast",
                            index,
                            toast.created_at.elapsed().as_millis() as u64,
                        ),
                        |ui| {
                            draw_card(
                                ui,
                                palette,
                                ui_language,
                                toast.tone,
                                None,
                                &toast.text,
                                false,
                            );
                        },
                    );
                    ui.add_space(6.0);
                }
                for (index, live) in live_cards.iter().take(3).enumerate() {
                    ui.push_id(("live", index), |ui| {
                        draw_card(
                            ui,
                            palette,
                            ui_language,
                            live.tone,
                            Some(live.title),
                            live.body,
                            live.show_spinner,
                        );
                    });
                    ui.add_space(6.0);
                }
            });
        });
}

fn tone_color(palette: UiPalette, tone: ToastTone) -> Color32 {
    match tone {
        ToastTone::Info => palette.accent,
        ToastTone::Success => palette.success,
        ToastTone::Warning => palette.warning,
        ToastTone::Error => palette.danger,
    }
}

fn default_title(language: UiLanguage, tone: ToastTone) -> &'static str {
    match (language, tone) {
        (UiLanguage::English, ToastTone::Info) => "Status",
        (UiLanguage::Japanese, ToastTone::Info) => "通知",
        (UiLanguage::English, ToastTone::Success) => "Done",
        (UiLanguage::Japanese, ToastTone::Success) => "完了",
        (UiLanguage::English, ToastTone::Warning) => "Working",
        (UiLanguage::Japanese, ToastTone::Warning) => "処理中",
        (UiLanguage::English, ToastTone::Error) => "Issue",
        (UiLanguage::Japanese, ToastTone::Error) => "注意",
    }
}

fn draw_card(
    ui: &mut egui::Ui,
    palette: UiPalette,
    ui_language: UiLanguage,
    tone: ToastTone,
    title: Option<&str>,
    body: &str,
    show_spinner: bool,
) {
    let accent = tone_color(palette, tone);
    let frame = egui::Frame {
        fill: Color32::from_rgba_premultiplied(
            palette.panel.r(),
            palette.panel.g(),
            palette.panel.b(),
            244,
        ),
        stroke: egui::Stroke::new(1.0, palette.border),
        corner_radius: egui::CornerRadius::same(10),
        inner_margin: egui::Margin::symmetric(12, 10),
        shadow: egui::epaint::Shadow {
            offset: [0, 8],
            blur: 22,
            spread: 0,
            color: palette.shadow,
        },
        ..Default::default()
    };
    frame.show(ui, |ui| {
        ui.set_width(320.0);
        ui.horizontal_top(|ui| {
            let strip_rect =
                egui::Rect::from_min_size(ui.next_widget_position(), egui::vec2(3.0, 46.0));
            ui.painter().rect_filled(strip_rect, 2.0, accent);
            ui.add_space(10.0);
            if show_spinner {
                ui.spinner();
                ui.add_space(4.0);
            }
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(title.unwrap_or(default_title(ui_language, tone)))
                        .strong()
                        .color(palette.text)
                        .size(12.5),
                );
                ui.label(RichText::new(body).color(palette.text_muted).size(12.0));
            });
        });
    });
}
