//! Minimal RAW decode PoC — read a camera RAW file, print stats, write 16-bit TIFF.
//!
//! Usage:
//!   cargo run -p silverturn-core --example raw_poc -- /path/to/file.rw2

use std::path::Path;

#[cfg(feature = "raw")]
use silverturn_io::raw::read_raw_to_linear_rgb;
#[cfg(feature = "raw")]
use silverturn_io::write_tiff_16bit;

#[cfg(feature = "raw")]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: raw_poc <RAW_FILE_PATH>");
        std::process::exit(1);
    }
    let raw_path = Path::new(&args[1]);
    println!("=== SilverTurn RAW PoC ===");
    println!("Input: {}", raw_path.display());

    // Decode
    let buf = match read_raw_to_linear_rgb(raw_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("ERROR: {}", e);
            std::process::exit(1);
        }
    };

    let w = buf.width();
    let h = buf.height();
    let data = buf.data();
    let pixel_count = (w * h) as usize;

    println!("Dimensions: {}x{}", w, h);
    println!(
        "Total samples: {} ({} pixels x 3 channels)",
        data.len(),
        pixel_count
    );

    // Per-channel stats
    for (ch, name) in ["R", "G", "B"].iter().enumerate() {
        let mut min = f32::MAX;
        let mut max = f32::MIN;
        let mut sum: f64 = 0.0;
        let mut below_zero = 0usize;
        let mut above_one = 0usize;

        for i in 0..pixel_count {
            let v = data[i * 3 + ch];
            if v < min {
                min = v;
            }
            if v > max {
                max = v;
            }
            sum += v as f64;
            if v < 0.0 {
                below_zero += 1;
            }
            if v > 1.0 {
                above_one += 1;
            }
        }

        let mean = sum / pixel_count as f64;
        let clip_below = below_zero as f64 / pixel_count as f64 * 100.0;
        let clip_above = above_one as f64 / pixel_count as f64 * 100.0;

        println!(
            "  {}: min={:.6}, max={:.6}, mean={:.6}, clip(<0)={:.3}%, clip(>1)={:.3}%",
            name, min, max, mean, clip_below, clip_above
        );
    }

    // (1) Linear output — debug/reference
    let linear_path = Path::new("/tmp/silverturn_raw_poc.tiff");
    match write_tiff_16bit(&buf, linear_path) {
        Ok(()) => println!("[linear]  {}", linear_path.display()),
        Err(e) => {
            eprintln!("ERROR writing linear TIFF: {}", e);
            std::process::exit(1);
        }
    }

    // (2) Display output — white-point normalized + sRGB gamma
    let display_buf = make_display_image(&buf);
    let display_path = Path::new("/tmp/silverturn_raw_poc_display.tiff");
    match write_tiff_16bit(&display_buf, display_path) {
        Ok(()) => println!("[display] {}", display_path.display()),
        Err(e) => {
            eprintln!("ERROR writing display TIFF: {}", e);
            std::process::exit(1);
        }
    }

    println!("=== Done ===");
    println!("Open both:  open /tmp/silverturn_raw_poc.tiff /tmp/silverturn_raw_poc_display.tiff");
}

#[cfg(not(feature = "raw"))]
fn main() {
    eprintln!("raw_poc requires: --features raw --features silverturn-io/raw");
    std::process::exit(1);
}

/// 99.5-percentile per channel for the given linear data.
#[cfg(feature = "raw")]
fn percentile_per_channel(data: &[f32], pixel_count: usize) -> [f32; 3] {
    let mut channels: [Vec<f32>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for ch in 0..3 {
        channels[ch].reserve(pixel_count);
        for i in 0..pixel_count {
            channels[ch].push(data[i * 3 + ch]);
        }
        channels[ch].sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    }
    let idx = ((pixel_count as f64) * 0.995) as usize;
    let idx = idx.min(pixel_count.saturating_sub(1));
    [channels[0][idx], channels[1][idx], channels[2][idx]]
}

/// sRGB transfer function (linear -> gamma-encoded).
#[cfg(feature = "raw")]
fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Create a display-ready ImageBuffer: white-point normalize + sRGB gamma.
#[cfg(feature = "raw")]
fn make_display_image(src: &silverturn_core::ImageBuffer) -> silverturn_core::ImageBuffer {
    let w = src.width();
    let h = src.height();
    let data = src.data();
    let pixel_count = (w * h) as usize;

    let wp = percentile_per_channel(data, pixel_count);
    println!(
        "Display WP (99.5%ile): R={:.6}, G={:.6}, B={:.6}",
        wp[0], wp[1], wp[2]
    );

    let mut out = silverturn_core::ImageBuffer::new(w, h);
    let out_data = out.data_mut();

    for i in 0..pixel_count {
        for ch in 0..3 {
            let v = data[i * 3 + ch];
            // Normalize by per-channel white point
            let scale = if wp[ch] > 1e-6 { wp[ch] } else { 1.0 };
            let normalized = (v / scale).clamp(0.0, 1.0);
            // Apply sRGB gamma
            out_data[i * 3 + ch] = linear_to_srgb(normalized);
        }
    }

    out
}
