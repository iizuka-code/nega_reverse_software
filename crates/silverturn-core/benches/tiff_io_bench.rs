use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use silverturn_core::image::buffer::ImageBuffer;
use silverturn_io::{read_tiff_16bit, write_tiff_16bit};
use std::fs;

fn bench_tiff_write(c: &mut Criterion) {
    let dir = std::env::temp_dir().join("silverturn_bench_tiff");
    let _ = fs::create_dir_all(&dir);

    let sizes = [(500, 375), (2000, 1500)];

    let mut group = c.benchmark_group("tiff_write");
    for (w, h) in &sizes {
        let buf = ImageBuffer::synthetic_negative(*w, *h);
        let path = dir.join(format!("bench_{}x{}.tiff", w, h));
        group.bench_with_input(
            BenchmarkId::new("write_16bit", format!("{}x{}", w, h)),
            &buf,
            |b, buf| {
                b.iter(|| write_tiff_16bit(buf, &path).unwrap());
            },
        );
    }
    group.finish();
}

fn bench_tiff_read(c: &mut Criterion) {
    let dir = std::env::temp_dir().join("silverturn_bench_tiff");
    let _ = fs::create_dir_all(&dir);

    let sizes = [(500, 375), (2000, 1500)];

    // Write test files first
    for (w, h) in &sizes {
        let buf = ImageBuffer::synthetic_negative(*w, *h);
        let path = dir.join(format!("bench_{}x{}.tiff", w, h));
        write_tiff_16bit(&buf, &path).unwrap();
    }

    let mut group = c.benchmark_group("tiff_read");
    for (w, h) in &sizes {
        let path = dir.join(format!("bench_{}x{}.tiff", w, h));
        group.bench_with_input(
            BenchmarkId::new("read_16bit", format!("{}x{}", w, h)),
            &path,
            |b, path| {
                b.iter(|| read_tiff_16bit(path).unwrap());
            },
        );
    }
    group.finish();
}

criterion_group!(benches, bench_tiff_write, bench_tiff_read);
criterion_main!(benches);
