//! Bottom status bar.
//!
//! Shows: current status message, file label, activity label with spinner,
//! current zoom level. One row, fixed height.

use eframe::egui::{self, RichText};

use super::components::{chrome_frame, status_dot};
use super::theme::{UiLanguage, UiPalette};
use super::tokens;

pub struct StatusBarContext<'a> {
    pub ui_language: UiLanguage,
    pub status: &'a str,
    pub file_label: &'a str,
    pub activity_label: &'a str,
    pub activity_warning: bool,
    pub busy: bool,
    pub dirty: bool,
    pub zoom_factor: f32,
}

pub fn draw_status_bar(ctx: &egui::Context, palette: UiPalette, sctx: StatusBarContext<'_>) {
    egui::TopBottomPanel::bottom("status_bar")
        .exact_height(tokens::STATUS_BAR_HEIGHT)
        .show(ctx, |ui| {
            chrome_frame(palette).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if sctx.dirty {
                        status_dot(ui, palette.warning);
                        ui.add_space(4.0);
                    } else {
                        status_dot(ui, palette.success);
                        ui.add_space(4.0);
                    }
                    ui.label(
                        RichText::new(sctx.status)
                            .strong()
                            .color(palette.text)
                            .size(12.0),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(sctx.file_label)
                            .color(palette.text_muted)
                            .size(11.5),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} {:.0}%",
                                tr(sctx.ui_language, "Zoom", "ズーム"),
                                sctx.zoom_factor * 100.0
                            ))
                            .monospace()
                            .color(palette.text_muted)
                            .size(11.5),
                        );
                        ui.separator();
                        if sctx.busy {
                            ui.spinner();
                        }
                        ui.label(
                            RichText::new(sctx.activity_label)
                                .color(if sctx.activity_warning {
                                    palette.warning
                                } else {
                                    palette.text_muted
                                })
                                .size(11.5),
                        );
                    });
                });
            });
        });
}

fn tr(language: UiLanguage, en: &'static str, ja: &'static str) -> &'static str {
    match language {
        UiLanguage::English => en,
        UiLanguage::Japanese => ja,
    }
}
