#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::{egui, NativeOptions};
use egui::{Color32, ColorImage, RichText, Sense, TextureHandle, TextureOptions, Vec2};
use kl_complementary::{
    complement, evaluate_mask, image_dimensions, image_to_grid, mask_from_image, masked_view,
    mode_label, truth_view, ComplementMode, Evaluation, ImageGrid, MaskGrid, VERSION,
};
use serde_json::{json, Value};
#[cfg(target_os = "windows")]
use std::sync::Arc;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const WINDOW_TITLE: &str = "KLComplementary 2.0";
const LOG_FILE_NAME: &str = "kl_complementary_results.json";
const PREVIEW_MAX_SIDE: usize = 1400;

fn main() -> eframe::Result<()> {
    let viewport = egui::ViewportBuilder::default()
        .with_title(WINDOW_TITLE)
        .with_inner_size([1280.0, 780.0])
        .with_min_inner_size([1080.0, 660.0]);
    let options = NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(|cc| {
            install_japanese_font(&cc.egui_ctx);
            Ok(Box::new(KlComplementaryApp::default()))
        }),
    )
}

#[derive(Default)]
struct KlComplementaryApp {
    source_path: Option<PathBuf>,
    mask_path: Option<PathBuf>,
    source_dimensions: Option<(u32, u32)>,
    mask_source_dimensions: Option<(u32, u32)>,
    original_grid: Option<ImageGrid>,
    mask_grid: Option<MaskGrid>,
    masked_grid: Option<ImageGrid>,
    truth_grid: Option<ImageGrid>,
    result_grid: Option<ImageGrid>,
    display_texture: Option<TextureHandle>,
    answer_texture: Option<TextureHandle>,
    last_mode: Option<ComplementMode>,
    evaluation: Option<Evaluation>,
    mode_dialog_open: bool,
    status: String,
    last_log_path: Option<PathBuf>,
}

impl eframe::App for KlComplementaryApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("元画像を読み込む").clicked() {
                    self.open_source_image(ctx);
                }

                if ui.button("マスク画像を読み込む").clicked() {
                    self.open_mask_image(ctx);
                }

                let can_complement = self
                    .mask_grid
                    .as_ref()
                    .is_some_and(|mask| mask.target_count() > 0)
                    && self.original_grid.is_some();
                if ui
                    .add_enabled(can_complement, egui::Button::new("補完開始"))
                    .clicked()
                {
                    self.mode_dialog_open = true;
                }

                if ui
                    .add_enabled(
                        self.result_grid.is_some(),
                        egui::Button::new("結果を白紙に戻す"),
                    )
                    .clicked()
                {
                    self.result_grid = None;
                    self.evaluation = None;
                    self.last_mode = None;
                    if let Some(masked) = &self.masked_grid {
                        self.display_texture =
                            Some(upload_grid_texture(ctx, "masked-preview", masked));
                    }
                    self.status = "マスク白領域を白抜き表示に戻しました。".to_owned();
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(10.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    draw_texture_panel(
                        ui,
                        "元画像 / 補完結果",
                        self.display_texture.as_ref(),
                        self.display_size(),
                    );
                    ui.add_space(8.0);
                    self.draw_source_info(ui);
                });

                ui.add_space(24.0);
                ui.separator();
                ui.add_space(24.0);

                ui.vertical(|ui| {
                    draw_texture_panel(
                        ui,
                        "マスク白領域の模範解答",
                        self.answer_texture.as_ref(),
                        self.display_size(),
                    );
                    ui.add_space(14.0);
                    self.draw_evaluation(ui);
                });
            });
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(if self.status.is_empty() {
                    "元画像と、黒地で白が補正対象のマスク画像を読み込んでください。処理は元画像サイズのまま行います。"
                } else {
                    &self.status
                });
                if let Some(path) = &self.last_log_path {
                    ui.separator();
                    ui.label(format!("保存先: {}", path.display()));
                }
            });
        });

        if self.mode_dialog_open {
            let mut open = self.mode_dialog_open;
            egui::Window::new("補完モードを選択")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.set_min_width(320.0);
                    if ui.button("線形補完").clicked() {
                        self.run_complement(ctx, ComplementMode::Linear);
                        self.mode_dialog_open = false;
                    }
                    ui.add_space(8.0);
                    if ui.button("KL補完").clicked() {
                        self.run_complement(ctx, ComplementMode::Kl);
                        self.mode_dialog_open = false;
                    }
                });
            self.mode_dialog_open = open && self.mode_dialog_open;
        }
    }
}

impl KlComplementaryApp {
    fn open_source_image(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "bmp", "gif", "webp"])
            .pick_file()
        else {
            return;
        };

        match image::open(&path) {
            Ok(img) => {
                let dimensions = image_dimensions(&img);
                let grid = image_to_grid(&img);
                self.source_path = Some(path.clone());
                self.source_dimensions = Some(dimensions);
                self.original_grid = Some(grid);
                self.mask_grid = None;
                self.masked_grid = None;
                self.truth_grid = None;
                self.result_grid = None;
                self.last_mode = None;
                self.evaluation = None;
                self.answer_texture = None;

                if self.mask_path.is_some() {
                    match self.rebuild_masked_views(ctx) {
                        Ok(()) => {}
                        Err(err) => self.status = err,
                    }
                } else if let Some(original) = &self.original_grid {
                    self.display_texture =
                        Some(upload_grid_texture(ctx, "source-preview", original));
                    self.status = format!(
                        "{} を元解像度 {}x{} で読み込みました。次にマスク画像を読み込んでください。",
                        path.display(),
                        dimensions.0,
                        dimensions.1
                    );
                }
            }
            Err(err) => {
                self.status = format!("元画像の読み込みに失敗しました: {err}");
            }
        }
    }

    fn open_mask_image(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "bmp", "gif", "webp"])
            .pick_file()
        else {
            return;
        };

        match image::open(&path) {
            Ok(img) => {
                self.mask_source_dimensions = Some(image_dimensions(&img));
                self.mask_path = Some(path.clone());
                self.result_grid = None;
                self.last_mode = None;
                self.evaluation = None;

                if self.original_grid.is_some() {
                    match self.rebuild_masked_views(ctx) {
                        Ok(()) => {}
                        Err(err) => self.status = err,
                    }
                } else {
                    self.status = format!(
                        "{} をマスク画像として読み込みました。次に元画像を読み込んでください。",
                        path.display()
                    );
                }
            }
            Err(err) => {
                self.status = format!("マスク画像の読み込みに失敗しました: {err}");
            }
        }
    }

    fn rebuild_masked_views(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let mask_path = self
            .mask_path
            .as_ref()
            .ok_or_else(|| "先にマスク画像を読み込んでください。".to_owned())?
            .clone();
        let mask_img = image::open(&mask_path)
            .map_err(|err| format!("マスク画像の読み込みに失敗しました: {err}"))?;
        let mask_dimensions = image_dimensions(&mask_img);
        self.mask_source_dimensions = Some(mask_dimensions);

        let (mask, masked, truth, target_count, source_size, resized_mask) = {
            let original = self
                .original_grid
                .as_ref()
                .ok_or_else(|| "先に元画像を読み込んでください。".to_owned())?;
            let mask = mask_from_image(&mask_img, original.width(), original.height());
            let target_count = mask.target_count();
            let masked = masked_view(original, &mask)?;
            let truth = truth_view(original, &mask)?;
            let resized_mask = mask_dimensions.0 as usize != original.width()
                || mask_dimensions.1 as usize != original.height();
            (
                mask,
                masked,
                truth,
                target_count,
                (original.width(), original.height()),
                resized_mask,
            )
        };

        self.display_texture = Some(upload_grid_texture(ctx, "masked-preview", &masked));
        self.answer_texture = Some(upload_grid_texture(ctx, "answer-preview", &truth));
        self.mask_grid = Some(mask);
        self.masked_grid = Some(masked);
        self.truth_grid = Some(truth);
        self.result_grid = None;
        self.last_mode = None;
        self.evaluation = None;

        let resize_note = if resized_mask {
            format!(
                " マスクは {}x{} から元画像サイズへ最近傍で合わせました。",
                mask_dimensions.0, mask_dimensions.1
            )
        } else {
            String::new()
        };
        self.status = format!(
            "マスクを適用しました。元画像 {}x{} / 補正対象 {} pixel。{}",
            source_size.0, source_size.1, target_count, resize_note
        );
        Ok(())
    }

    fn run_complement(&mut self, ctx: &egui::Context, mode: ComplementMode) {
        let result = {
            let (Some(original), Some(mask)) = (&self.original_grid, &self.mask_grid) else {
                self.status = "先に元画像とマスク画像を読み込んでください。".to_owned();
                return;
            };
            match complement(original, mask, mode) {
                Ok(result) => result,
                Err(err) => {
                    self.status = err;
                    return;
                }
            }
        };

        let evaluation = {
            let (Some(original), Some(mask)) = (&self.original_grid, &self.mask_grid) else {
                self.status = "先に元画像とマスク画像を読み込んでください。".to_owned();
                return;
            };
            match evaluate_mask(&result, original, mask) {
                Ok(evaluation) => evaluation,
                Err(err) => {
                    self.status = err;
                    return;
                }
            }
        };

        self.display_texture = Some(upload_grid_texture(ctx, "result-preview", &result));
        self.result_grid = Some(result);
        self.last_mode = Some(mode);
        self.evaluation = Some(evaluation);

        match self.write_log(mode, evaluation) {
            Ok(path) => {
                self.last_log_path = Some(path);
                self.status = format!(
                    "{} が完了しました。正答率 {:.2}% / KLdivergence {:.6}",
                    mode_label(mode),
                    evaluation.similarity_percent,
                    evaluation.kl_divergence
                );
            }
            Err(err) => {
                self.status = format!(
                    "{} は完了しましたが、JSON 保存に失敗しました: {err}",
                    mode_label(mode)
                );
            }
        }
    }

    fn write_log(&self, mode: ComplementMode, evaluation: Evaluation) -> Result<PathBuf, String> {
        let path = log_path();
        let source = self
            .source_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "(未選択)".to_owned());
        let mask = self
            .mask_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "(未選択)".to_owned());
        let source_size = self
            .source_dimensions
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or_else(|| "(未選択)".to_owned());
        let entry = json!({
            "実行日": execution_timestamp(),
            "version": VERSION,
            "対象写真": source,
            "マスク画像": mask,
            "元画像サイズ": source_size,
            "補正方法": mode_label(mode),
            "補正対象pixel数": evaluation.target_pixels,
            "正答率": round2(evaluation.similarity_percent),
            "KLdivergence": round6(evaluation.kl_divergence),
        });
        append_json_log(&path, entry)?;
        Ok(path)
    }

    fn draw_source_info(&self, ui: &mut egui::Ui) {
        if let Some(path) = &self.source_path {
            ui.label(format!("対象写真: {}", path.display()));
        } else {
            ui.label("対象写真: 未選択");
        }

        if let Some(path) = &self.mask_path {
            ui.label(format!("マスク画像: {}", path.display()));
        } else {
            ui.label("マスク画像: 未選択");
        }

        if let Some((width, height)) = self.source_dimensions {
            ui.label(format!("元画像サイズ: {width} x {height}"));
        }
        if let Some((width, height)) = self.mask_source_dimensions {
            ui.label(format!("マスク元サイズ: {width} x {height}"));
        }
        if let Some(mask) = &self.mask_grid {
            ui.label(format!("補正対象: {} pixel", mask.target_count()));
        }
        if let Some(mode) = self.last_mode {
            ui.label(format!("補正方法: {}", mode_label(mode)));
        }
    }

    fn draw_evaluation(&self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.heading("評価");
            ui.add_space(6.0);
            if let Some(evaluation) = self.evaluation {
                ui.label(
                    RichText::new(format!("正答率: {:.2}%", evaluation.similarity_percent))
                        .size(24.0)
                        .strong(),
                );
                ui.label(format!("KLdivergence: {:.6}", evaluation.kl_divergence));
                ui.label(format!(
                    "平均絶対誤差: {:.2} / 255",
                    evaluation.mean_absolute_error
                ));
                ui.label(format!("評価対象: {} pixel", evaluation.target_pixels));
            } else {
                ui.label("補完後に、マスク白領域だけで正答率と KLdivergence を表示します。");
            }
        });
    }

    fn display_size(&self) -> Option<(usize, usize)> {
        self.original_grid
            .as_ref()
            .map(|grid| (grid.width(), grid.height()))
    }
}

fn draw_texture_panel(
    ui: &mut egui::Ui,
    title: &str,
    texture: Option<&TextureHandle>,
    original_size: Option<(usize, usize)>,
) {
    ui.heading(title);
    ui.add_space(6.0);

    let available = ui.available_size_before_wrap();
    let max_size = Vec2::new(available.x.clamp(320.0, 560.0), 520.0);
    let display_size = original_size
        .map(|(width, height)| fit_size(width as f32, height as f32, max_size))
        .unwrap_or(Vec2::new(420.0, 320.0));
    let (rect, _response) = ui.allocate_exact_size(display_size, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 4.0, Color32::from_rgb(24, 24, 24));
    if let Some(texture) = texture {
        painter.image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "未読み込み",
            egui::FontId::proportional(18.0),
            Color32::from_gray(180),
        );
    }
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, Color32::from_gray(70)),
        egui::StrokeKind::Inside,
    );
}

fn fit_size(width: f32, height: f32, max_size: Vec2) -> Vec2 {
    if width <= 0.0 || height <= 0.0 {
        return Vec2::new(1.0, 1.0);
    }
    let scale = (max_size.x / width).min(max_size.y / height).min(1.0);
    Vec2::new(width * scale, height * scale)
}

fn upload_grid_texture(ctx: &egui::Context, name: &str, grid: &ImageGrid) -> TextureHandle {
    ctx.load_texture(
        name,
        preview_color_image(grid, PREVIEW_MAX_SIDE),
        TextureOptions::LINEAR,
    )
}

fn preview_color_image(grid: &ImageGrid, max_side: usize) -> ColorImage {
    let longest = grid.width().max(grid.height()).max(1);
    let scale = (max_side as f64 / longest as f64).min(1.0);
    let width = ((grid.width() as f64 * scale).round() as usize).max(1);
    let height = ((grid.height() as f64 * scale).round() as usize).max(1);
    let mut bytes = Vec::with_capacity(width * height * 3);

    for y in 0..height {
        let source_y = (y * grid.height() / height).min(grid.height() - 1);
        for x in 0..width {
            let source_x = (x * grid.width() / width).min(grid.width() - 1);
            let pixel = grid.get(source_x, source_y);
            bytes.extend_from_slice(&[pixel.r, pixel.g, pixel.b]);
        }
    }

    ColorImage::from_rgb([width, height], &bytes)
}

fn append_json_log(path: &Path, entry: Value) -> Result<(), String> {
    let mut entries = if path.exists() {
        let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
        serde_json::from_str::<Vec<Value>>(&text).unwrap_or_default()
    } else {
        Vec::new()
    };
    entries.push(entry);
    let text = serde_json::to_string_pretty(&entries).map_err(|err| err.to_string())?;
    fs::write(path, text).map_err(|err| err.to_string())
}

fn log_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join(LOG_FILE_NAME)
}

fn execution_timestamp() -> String {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => format!("unix_seconds:{}", duration.as_secs()),
        Err(_) => "unix_seconds:0".to_owned(),
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn round6(value: f64) -> f64 {
    (value * 1_000_000.0).round() / 1_000_000.0
}

#[cfg(target_os = "windows")]
fn install_japanese_font(ctx: &egui::Context) {
    let Some((key, bytes)) = load_windows_japanese_font() else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));

    if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        list.insert(0, key.clone());
    }
    if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        list.push(key);
    }

    ctx.set_fonts(fonts);
}

#[cfg(not(target_os = "windows"))]
fn install_japanese_font(_ctx: &egui::Context) {}

#[cfg(target_os = "windows")]
fn load_windows_japanese_font() -> Option<(String, Vec<u8>)> {
    let font_dir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    let candidates = [
        "YuGothM.ttc",
        "YuGothR.ttc",
        "meiryo.ttc",
        "msgothic.ttc",
        "BIZ-UDGothicR.ttc",
    ];

    for file_name in candidates {
        let path = font_dir.join(file_name);
        if let Ok(bytes) = fs::read(&path) {
            return Some((format!("windows-japanese-{file_name}"), bytes));
        }
    }
    None
}
