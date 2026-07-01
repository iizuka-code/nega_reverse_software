use criterion::{criterion_group, criterion_main, Criterion};
use silverturn_core::{detect_dust, DustDetectionConfig, ImageBuffer};

fn synthetic_positive_with_dust(width: u32, height: u32) -> ImageBuffer {
    let mut image = ImageBuffer::new(width, height);

    for y in 0..height {
        for x in 0..width {
            let base = 0.25 + 0.5 * (x as f32 / (width - 1) as f32);
            let pixel = image.pixel_mut(x, y);
            pixel[0] = base;
            pixel[1] = base;
            pixel[2] = base;
        }
    }

    for &(x0, y0, size, value) in &[
        (120, 80, 4, 0.02),
        (512, 256, 3, 0.98),
        (900, 400, 5, 0.01),
        (1400, 900, 4, 0.97),
    ] {
        for y in y0..(y0 + size) {
            for x in x0..(x0 + size) {
                let pixel = image.pixel_mut(x, y);
                pixel[0] = value;
                pixel[1] = value;
                pixel[2] = value;
            }
        }
    }

    image
}

fn dust_detection_benchmark(c: &mut Criterion) {
    let image = synthetic_positive_with_dust(2048, 1365);
    let config = DustDetectionConfig::default();

    c.bench_function("dust_detection_2048x1365", |b| {
        b.iter(|| detect_dust(&image, &config))
    });
}

criterion_group!(benches, dust_detection_benchmark);
criterion_main!(benches);
