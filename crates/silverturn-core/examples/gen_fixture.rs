//! Generate synthetic negative TIFF fixtures for testing.
//!
//! Usage: cargo run -p silverturn-core --example gen_fixture -- <output_dir>

use silverturn_core::image::buffer::ImageBuffer;
use silverturn_io::write_tiff_16bit;
use std::path::PathBuf;

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("tests/fixtures"));

    std::fs::create_dir_all(&out_dir).expect("create output dir");

    // 200x150 synthetic negative (orange mask + scene content)
    let buf = ImageBuffer::synthetic_negative(200, 150);
    let path = out_dir.join("synthetic_neg_200x150.tiff");
    write_tiff_16bit(&buf, &path).expect("write TIFF");
    println!("wrote {}", path.display());

    // 50x50 small for quick tests
    let buf_small = ImageBuffer::synthetic_negative(50, 50);
    let path_small = out_dir.join("synthetic_neg_50x50.tiff");
    write_tiff_16bit(&buf_small, &path_small).expect("write TIFF");
    println!("wrote {}", path_small.display());
}
