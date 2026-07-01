use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::str::FromStr;

/// SilverTurn film negative to positive converter.
#[derive(Parser, Debug)]
#[command(name = "silverturn", version, about)]
pub struct Args {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Input directory or single image file (TIFF/RAW).
    #[arg(short, long)]
    pub input: Option<PathBuf>,

    /// Parent output directory. A per-run subdirectory like `run-001` is
    /// created inside it automatically.
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Number of parallel jobs. 0 = auto (num_cpus / 2).
    #[arg(short, long, default_value_t = 0)]
    pub jobs: usize,

    /// Verbose logging.
    #[arg(short, long)]
    pub verbose: bool,

    /// Apply sRGB gamma curve to the output for display viewing.
    /// Without this flag, output is linear light (default).
    #[arg(long)]
    pub display_gamma: bool,

    /// Export resolution: low, medium, high, or original.
    #[arg(long, default_value = "original")]
    pub export_resolution: String,

    /// Optional dataset sidecar root directory. When provided, session-start
    /// events are appended to `<dataset_root>/<session_id>/events.jsonl`.
    #[arg(long)]
    pub dataset_root: Option<PathBuf>,

    /// Detect dust and write mask TIFF, XMP, and JSON sidecar files for each image.
    #[arg(long)]
    pub dust_mask: bool,

    /// List available processing devices and exit.
    #[arg(long)]
    pub list_gpus: bool,

    /// Run a small D3D12 compute self-test against the CPU reference path and exit.
    #[arg(long)]
    pub gpu_self_test: bool,

    /// Run a GPU RGBA32Float identity roundtrip test and exit.
    #[arg(long)]
    pub gpu_identity_self_test: bool,

    /// Run a small CUDA Driver API compute self-test against the CPU reference path and exit.
    #[arg(long)]
    pub cuda_self_test: bool,

    /// Run a CUDA event/memory/identity pipeline self-test and exit.
    #[arg(long)]
    pub cuda_pipeline_self_test: bool,

    /// Run the cached CUDA full-density device-resident pipeline self-test and exit.
    #[arg(long)]
    pub cuda_full_density_pipeline_test: bool,

    /// Alias for --cuda-full-density-pipeline-test.
    #[arg(long)]
    pub cuda_production_self_test: bool,

    /// Run a CUDA compute/VRAM stress test and exit.
    #[arg(long)]
    pub cuda_stress_test: bool,

    /// Verify selected and actual D3D12 adapter identity, timestamps, and VRAM accounting.
    #[arg(long)]
    pub gpu_adapter_self_test: bool,

    /// Run a D3D12 compute/VRAM stress test and exit.
    #[arg(long)]
    pub gpu_stress_test: bool,

    /// GPU stress backend. D3D12 is used for --gpu-stress-test; CUDA is used for --cuda-stress-test.
    #[arg(long, default_value = "d3d12")]
    pub backend: String,

    /// GPU stress adapter name substring, for example NVIDIA.
    #[arg(long)]
    pub adapter_name: Option<String>,

    /// GPU stress adapter LUID as HIGH:LOW hexadecimal or decimal pair.
    #[arg(long, value_parser = parse_luid)]
    pub adapter_luid: Option<(i32, u32)>,

    /// GPU stress duration in seconds.
    #[arg(long, default_value_t = 15)]
    pub seconds: u64,

    /// GPU stress logical width.
    #[arg(long, default_value_t = 8192)]
    pub width: u32,

    /// GPU stress logical height.
    #[arg(long, default_value_t = 8192)]
    pub height: u32,

    /// GPU stress dispatch repeat count.
    #[arg(long, default_value_t = 1000)]
    pub repeat: u32,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Export diagnostic images and machine-readable logs for film inversion failures.
    #[command(
        after_long_help = "Example:\n  silverturn diagnose-inversion --input input.tif --output diagnostics/case01 --base-area 120,220,400,120 --image-area 300,400,2400,1500 --input-mode rgb-linear --black-level auto --white-level auto --noise-preset chroma_light --save-float-arrays --zip\n\nThe diagnostic density path writes S, T, D, Y, P, noise-reduction, render, clip-warning, ROI-overlay images plus diagnostics.json, settings.json, and report.md. It does not apply a final max-minus reinversion after D = -log10(T)."
    )]
    DiagnoseInversion(DiagnoseInversionArgs),
}

#[derive(Parser, Debug, Clone, Serialize, Deserialize)]
pub struct DiagnoseInversionArgs {
    /// Input image file. Uses the existing SilverTurn loader.
    #[arg(long)]
    pub input: Option<PathBuf>,

    /// Output diagnostics folder. Fails if it exists unless --overwrite is set.
    #[arg(long)]
    pub output: Option<PathBuf>,

    /// Unexposed film-base region as x,y,w,h in input-image coordinates.
    #[arg(long, value_parser = parse_rect)]
    pub base_area: Option<RectArg>,

    /// Photo image region as x,y,w,h in input-image coordinates.
    #[arg(long, value_parser = parse_rect)]
    pub image_area: Option<RectArg>,

    /// Optional single-frame crop as x,y,w,h in input-image coordinates.
    #[arg(long, value_parser = parse_rect)]
    pub crop: Option<RectArg>,

    /// Interpretation requested for the input data.
    #[arg(long, value_enum)]
    pub input_mode: Option<InputModeArg>,

    /// Requested CFA pattern when input-mode=bayer.
    #[arg(long, value_enum)]
    pub cfa_pattern: Option<CfaPatternArg>,

    /// Channel order for input-mode=pack4, for example R,G1,G2,B.
    #[arg(long, default_value = "R,G1,G2,B")]
    pub channel_order: ChannelOrderArg,

    /// Try all 24 pack4 channel orders and write comparison logs.
    #[arg(long)]
    pub try_all_channel_orders: bool,

    /// Black level: auto, scalar, R,G,B, or R,G1,G2,B.
    #[arg(long, default_value = "auto")]
    pub black_level: LevelArg,

    /// White level: auto, scalar, R,G,B, or R,G1,G2,B.
    #[arg(long, default_value = "auto")]
    pub white_level: LevelArg,

    /// Input bit depth: auto, 8, 10, 12, 14, or 16.
    #[arg(long, default_value = "auto")]
    pub bit_depth: BitDepthArg,

    /// Epsilon used before log10.
    #[arg(long, default_value_t = 1.0e-6)]
    pub epsilon: f32,

    /// D-luma black percentile measured only inside image-area.
    #[arg(long, default_value_t = 0.5)]
    pub black_percentile: f32,

    /// D-luma white percentile measured only inside image-area.
    #[arg(long, default_value_t = 99.5)]
    pub white_percentile: f32,

    /// Positive render preset applied after per-channel density mapping.
    #[arg(
        long,
        value_parser = [
            "neutral",
            "linear_flat",
            "linear_deep",
            "lab_soft",
            "standard",
            "lab_hard",
            "cinematic_flat",
            "cinematic_rich",
            "punchy"
        ],
        default_value = "standard"
    )]
    pub render_preset: String,

    /// Luminance-preserving render contrast.
    #[arg(long)]
    pub render_contrast: Option<f32>,

    /// Luminance-preserving render saturation.
    #[arg(long)]
    pub render_saturation: Option<f32>,

    /// Tone curve applied to luminance after density mapping.
    #[arg(long, value_parser = ["none", "linear_contrast", "logit_s_curve"], default_value = "logit_s_curve")]
    pub tone_curve: String,

    /// Gamut mapping mode after render saturation.
    #[arg(long, value_parser = ["clip", "desaturate_to_fit"], default_value = "desaturate_to_fit")]
    pub gamut_mode: String,

    /// WB density behavior after per-channel density mapping.
    #[arg(long, value_parser = ["neutral_density", "add_density", "subtract_density"], default_value = "neutral_density")]
    pub wb_density_policy: String,

    /// Lightweight noise reduction preset before final render.
    #[arg(long, value_parser = ["off", "chroma_light", "standard", "strong"], default_value = "chroma_light")]
    pub noise_preset: String,

    /// Luminance denoise blend strength.
    #[arg(long)]
    pub luma_denoise_strength: Option<f32>,

    /// Chroma denoise blend strength.
    #[arg(long)]
    pub chroma_denoise_strength: Option<f32>,

    /// Joint-bilateral denoise radius.
    #[arg(long)]
    pub denoise_radius: Option<u32>,

    /// Spatial sigma for denoise.
    #[arg(long)]
    pub denoise_spatial_sigma: Option<f32>,

    /// Range sigma for luma-guided denoise.
    #[arg(long)]
    pub denoise_range_sigma: Option<f32>,

    /// Flat-area preference for denoise. Higher values protect edges more.
    #[arg(long)]
    pub edge_protection: Option<f32>,

    /// GPU mode for diagnostics: auto, off, or custom.
    #[arg(long, value_parser = ["auto", "off", "custom"], default_value = "auto")]
    pub gpu_mode: String,

    /// Enable GPU-backed display stages when available.
    #[arg(long)]
    pub use_gpu_display: Option<bool>,

    /// Enable GPU-backed processing stages when available.
    #[arg(long)]
    pub use_gpu_processing: Option<bool>,

    /// Enable GPU-backed export stages when available.
    #[arg(long)]
    pub use_gpu_export: Option<bool>,

    /// Processing backend: auto, cpu, d3d12, cuda, or metal.
    #[arg(long, value_parser = ["auto", "cpu", "d3d12", "cuda", "metal"], default_value = "auto")]
    pub processing_backend: String,

    /// Export backend: auto, cpu, d3d12, cuda, or metal.
    #[arg(long, value_parser = ["auto", "cpu", "d3d12", "cuda", "metal"], default_value = "auto")]
    pub export_backend: String,

    /// Display backend: auto, cpu, d3d12, cuda, or metal.
    #[arg(long, value_parser = ["auto", "cpu", "d3d12", "cuda", "metal"], default_value = "auto")]
    pub display_backend: String,

    /// Requested GPU index. Phase 1 records this setting but uses CPU fallback.
    #[arg(long)]
    pub gpu_index: Option<usize>,

    /// Prefer a discrete/high-performance GPU when native GPU backends are available.
    #[arg(long)]
    pub prefer_high_performance_gpu: Option<bool>,

    /// Requested GPU name substring. Phase 1 records this setting but uses CPU fallback.
    #[arg(long)]
    pub force_gpu_name: Option<String>,

    /// Compare CPU and GPU output. Phase 1 records a skipped comparison when GPU fallback is active.
    #[arg(long)]
    pub compare_cpu_gpu: bool,

    /// Dump GPU intermediates. Phase 1 records the request and writes CPU intermediates.
    #[arg(long)]
    pub gpu_dump_intermediates: bool,

    /// Include GPU benchmark fields in diagnostics.
    #[arg(long)]
    pub gpu_benchmark: bool,

    /// Tile size for future GPU processing: auto or integer pixels.
    #[arg(long, default_value = "auto")]
    pub tile_size: String,

    /// Tile halo for future GPU processing: auto or integer pixels.
    #[arg(long, default_value = "auto")]
    pub tile_halo: String,

    /// Excluded rectangle x,y,w,h. Can be repeated.
    #[arg(long = "exclude-area", value_parser = parse_rect)]
    pub exclude_areas: Vec<RectArg>,

    /// Optional mask image. Luma > 0.5 is excluded.
    #[arg(long)]
    pub exclude_mask: Option<PathBuf>,

    /// Write S/T/D/Y/P as raw f32 binary arrays plus metadata.
    #[arg(long)]
    pub save_float_arrays: bool,

    /// Zip the diagnostics folder after writing it.
    #[arg(long)]
    pub zip: bool,

    /// Allow deleting and recreating an existing output folder.
    #[arg(long)]
    pub overwrite: bool,

    /// Write legacy comparison output. This is never part of the main diagnostic density path.
    #[arg(long)]
    pub legacy_compare: bool,

    /// Legacy K value used only with --legacy-compare.
    #[arg(long, default_value_t = 1.0)]
    pub legacy_k: f32,

    /// Optional JSON config. CLI flags override values present in the config.
    #[arg(long)]
    pub config: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectArg {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InputModeArg {
    Bayer,
    Pack4,
    RgbLinear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
pub enum CfaPatternArg {
    RGGB,
    BGGR,
    GRBG,
    GBRG,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelOrderArg(pub [Pack4Channel; 4]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pack4Channel {
    R,
    G1,
    G2,
    B,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LevelArg {
    Auto,
    Values(Vec<f32>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BitDepthArg {
    Auto,
    Bits(u16),
}

fn parse_rect(value: &str) -> Result<RectArg, String> {
    RectArg::from_str(value)
}

fn parse_luid(value: &str) -> Result<(i32, u32), String> {
    let Some((high, low)) = value.split_once(':') else {
        return Err("expected adapter LUID as high:low".to_string());
    };
    let parse_u32 = |part: &str| {
        let part = part.trim();
        if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
            u32::from_str_radix(hex, 16).map_err(|_| format!("invalid LUID value: {part}"))
        } else {
            u32::from_str_radix(part, 16)
                .or_else(|_| part.parse::<u32>())
                .map_err(|_| format!("invalid LUID value: {part}"))
        }
    };
    Ok((parse_u32(high)? as i32, parse_u32(low)?))
}

impl FromStr for RectArg {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = value.split(',').collect();
        if parts.len() != 4 {
            return Err("expected x,y,w,h".to_string());
        }
        let parse = |idx: usize| {
            parts[idx]
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("invalid rectangle value: {}", parts[idx]))
        };
        let rect = RectArg {
            x: parse(0)?,
            y: parse(1)?,
            width: parse(2)?,
            height: parse(3)?,
        };
        if rect.width == 0 || rect.height == 0 {
            return Err("rectangle width and height must be greater than zero".to_string());
        }
        Ok(rect)
    }
}

impl FromStr for ChannelOrderArg {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = value.split(',').collect();
        if parts.len() != 4 {
            return Err("expected four channels such as R,G1,G2,B".to_string());
        }
        let mut out = [Pack4Channel::R; 4];
        for (idx, part) in parts.iter().enumerate() {
            out[idx] = match part.trim().to_ascii_uppercase().as_str() {
                "R" => Pack4Channel::R,
                "G1" => Pack4Channel::G1,
                "G2" => Pack4Channel::G2,
                "B" => Pack4Channel::B,
                other => return Err(format!("invalid pack4 channel: {other}")),
            };
        }
        let mut seen = out;
        seen.sort_by_key(|channel| match channel {
            Pack4Channel::R => 0,
            Pack4Channel::G1 => 1,
            Pack4Channel::G2 => 2,
            Pack4Channel::B => 3,
        });
        if seen
            != [
                Pack4Channel::R,
                Pack4Channel::G1,
                Pack4Channel::G2,
                Pack4Channel::B,
            ]
        {
            return Err("channel-order must contain R,G1,G2,B exactly once".to_string());
        }
        Ok(ChannelOrderArg(out))
    }
}

impl FromStr for LevelArg {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.eq_ignore_ascii_case("auto") {
            return Ok(LevelArg::Auto);
        }
        let mut values = Vec::new();
        for part in value.split(',') {
            values.push(
                part.trim()
                    .parse::<f32>()
                    .map_err(|_| format!("invalid level value: {part}"))?,
            );
        }
        if !matches!(values.len(), 1 | 3 | 4) {
            return Err("level must be auto, scalar, R,G,B, or R,G1,G2,B".to_string());
        }
        Ok(LevelArg::Values(values))
    }
}

impl FromStr for BitDepthArg {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.eq_ignore_ascii_case("auto") {
            return Ok(BitDepthArg::Auto);
        }
        let bits = value
            .parse::<u16>()
            .map_err(|_| format!("invalid bit depth: {value}"))?;
        if !matches!(bits, 8 | 10 | 12 | 14 | 16) {
            return Err("bit depth must be auto, 8, 10, 12, 14, or 16".to_string());
        }
        Ok(BitDepthArg::Bits(bits))
    }
}
