use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use silverturn_core::image::buffer::ImageBuffer;
use silverturn_core::pipeline::{convert, ConversionConfig};

fn bench_full_pipeline(c: &mut Criterion) {
    let config = ConversionConfig::default();
    let sizes = [(200, 150), (2000, 1500), (4000, 3000)];

    let mut group = c.benchmark_group("full_pipeline");
    for (w, h) in &sizes {
        let input = ImageBuffer::synthetic_negative(*w, *h);
        group.bench_with_input(
            BenchmarkId::new("convert", format!("{}x{}", w, h)),
            &input,
            |b, input| {
                b.iter(|| convert(input, &config).unwrap());
            },
        );
    }
    group.finish();
}

criterion_group!(benches, bench_full_pipeline);
criterion_main!(benches);
