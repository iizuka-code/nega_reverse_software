use silverturn_core::editing::{ContrastAdjust, EditingConfig, ExposureAdjust, WhiteBalanceAdjust};
use silverturn_core::pipeline::{convert_with_options, DiagnosticOptions};
use silverturn_core::ConversionConfig;
use silverturn_io::{load_image, write_tiff_16bit};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
struct Variant {
    name: &'static str,
    exposure: Option<ExposureAdjust>,
    white_balance: Option<WhiteBalanceAdjust>,
    contrast: Option<ContrastAdjust>,
}

const VARIANTS: [Variant; 20] = [
    Variant {
        name: "baseline",
        exposure: None,
        white_balance: None,
        contrast: None,
    },
    Variant {
        name: "exp_0",
        exposure: Some(ExposureAdjust { ev: 0.0 }),
        white_balance: None,
        contrast: None,
    },
    Variant {
        name: "exp_p05",
        exposure: Some(ExposureAdjust { ev: 0.5 }),
        white_balance: None,
        contrast: None,
    },
    Variant {
        name: "exp_m05",
        exposure: Some(ExposureAdjust { ev: -0.5 }),
        white_balance: None,
        contrast: None,
    },
    Variant {
        name: "wb_0_0",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: 0.0,
            tint: 0.0,
        }),
        contrast: None,
    },
    Variant {
        name: "wb_temp_p05",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: 0.5,
            tint: 0.0,
        }),
        contrast: None,
    },
    Variant {
        name: "wb_temp_m05",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: -0.5,
            tint: 0.0,
        }),
        contrast: None,
    },
    Variant {
        name: "wb_temp_p10",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: 1.0,
            tint: 0.0,
        }),
        contrast: None,
    },
    Variant {
        name: "wb_temp_m10",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: -1.0,
            tint: 0.0,
        }),
        contrast: None,
    },
    Variant {
        name: "wb_tint_p05",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: 0.0,
            tint: 0.5,
        }),
        contrast: None,
    },
    Variant {
        name: "wb_tint_m05",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: 0.0,
            tint: -0.5,
        }),
        contrast: None,
    },
    Variant {
        name: "wb_tint_p10",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: 0.0,
            tint: 1.0,
        }),
        contrast: None,
    },
    Variant {
        name: "wb_tint_m10",
        exposure: None,
        white_balance: Some(WhiteBalanceAdjust {
            temp: 0.0,
            tint: -1.0,
        }),
        contrast: None,
    },
    Variant {
        name: "contrast_0",
        exposure: None,
        white_balance: None,
        contrast: Some(ContrastAdjust { amount: 0.0 }),
    },
    Variant {
        name: "contrast_p025",
        exposure: None,
        white_balance: None,
        contrast: Some(ContrastAdjust { amount: 0.25 }),
    },
    Variant {
        name: "contrast_m025",
        exposure: None,
        white_balance: None,
        contrast: Some(ContrastAdjust { amount: -0.25 }),
    },
    Variant {
        name: "contrast_p05",
        exposure: None,
        white_balance: None,
        contrast: Some(ContrastAdjust { amount: 0.5 }),
    },
    Variant {
        name: "contrast_m05",
        exposure: None,
        white_balance: None,
        contrast: Some(ContrastAdjust { amount: -0.5 }),
    },
    Variant {
        name: "combo_a",
        exposure: Some(ExposureAdjust { ev: 0.5 }),
        white_balance: Some(WhiteBalanceAdjust {
            temp: 0.5,
            tint: 0.0,
        }),
        contrast: Some(ContrastAdjust { amount: 0.25 }),
    },
    Variant {
        name: "combo_b",
        exposure: Some(ExposureAdjust { ev: -0.5 }),
        white_balance: Some(WhiteBalanceAdjust {
            temp: 0.0,
            tint: -0.5,
        }),
        contrast: Some(ContrastAdjust { amount: -0.25 }),
    },
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os();
    let program = args
        .next()
        .unwrap_or_else(|| "validate_v1_edits".into())
        .to_string_lossy()
        .into_owned();
    let input_dir = match args.next() {
        Some(path) => PathBuf::from(path),
        None => {
            eprintln!("Usage: {program} <input-dir> <output-dir>");
            std::process::exit(2);
        }
    };
    let output_dir = match args.next() {
        Some(path) => PathBuf::from(path),
        None => {
            eprintln!("Usage: {program} <input-dir> <output-dir>");
            std::process::exit(2);
        }
    };

    if args.next().is_some() {
        eprintln!("Usage: {program} <input-dir> <output-dir>");
        std::process::exit(2);
    }

    let inputs = collect_tiff_inputs(&input_dir)?;
    if inputs.is_empty() {
        return Err(format!("no TIFF files found in {}", input_dir.display()).into());
    }

    fs::create_dir_all(&output_dir)?;

    println!(
        "rendering {} TIFF input(s) into {}",
        inputs.len(),
        output_dir.display()
    );

    for input_path in &inputs {
        let stem = input_path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("invalid file stem for {}", input_path.display()))?;
        let image = load_image(input_path)?;
        let image_output_dir = output_dir.join(stem);
        fs::create_dir_all(&image_output_dir)?;

        for variant in VARIANTS {
            let config = ConversionConfig {
                editing: EditingConfig {
                    exposure: variant.exposure,
                    white_balance: variant.white_balance,
                    contrast: variant.contrast,
                    ..EditingConfig::default()
                },
                ..ConversionConfig::default()
            };

            let result = convert_with_options(
                &image,
                &config,
                DiagnosticOptions {
                    enable_diagnostics: false,
                },
            )?;

            let output_path = image_output_dir.join(format!("{stem}_{}.tiff", variant.name));
            write_tiff_16bit(&result.image, &output_path)?;
            println!("{}", output_path.display());
        }
    }

    Ok(())
}

fn collect_tiff_inputs(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut paths = Vec::new();

    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        let ext = ext.to_ascii_lowercase();
        if ext == "tif" || ext == "tiff" {
            paths.push(path);
        }
    }

    paths.sort();
    Ok(paths)
}
