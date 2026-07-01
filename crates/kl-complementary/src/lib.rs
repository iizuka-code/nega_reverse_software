use image::{imageops::FilterType, DynamicImage, GenericImageView};

pub const VERSION: &str = "2.0";

const EPSILON: f64 = 1.0e-9;
const HISTOGRAM_BINS_PER_CHANNEL: usize = 8;
const HISTOGRAM_BIN_COUNT: usize =
    HISTOGRAM_BINS_PER_CHANNEL * HISTOGRAM_BINS_PER_CHANNEL * HISTOGRAM_BINS_PER_CHANNEL;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageGrid {
    width: usize,
    height: usize,
    pixels: Vec<Rgb8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaskGrid {
    width: usize,
    height: usize,
    target: Vec<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComplementMode {
    Linear,
    Kl,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Evaluation {
    pub similarity_percent: f64,
    pub mean_absolute_error: f64,
    pub kl_divergence: f64,
    pub target_pixels: usize,
}

impl Rgb8 {
    pub const WHITE: Self = Self::new(255, 255, 255);
    pub const BLACK: Self = Self::new(0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_f64(r: f64, g: f64, b: f64) -> Self {
        Self {
            r: clamp_channel(r),
            g: clamp_channel(g),
            b: clamp_channel(b),
        }
    }

    pub fn channels(self) -> [f64; 3] {
        [self.r as f64, self.g as f64, self.b as f64]
    }
}

impl ImageGrid {
    pub fn from_pixels(width: usize, height: usize, pixels: Vec<Rgb8>) -> Result<Self, String> {
        let expected = width
            .checked_mul(height)
            .ok_or_else(|| "画像サイズが大きすぎます。".to_owned())?;
        if pixels.len() != expected {
            return Err(format!(
                "pixel数が画像サイズと一致しません: expected {expected}, got {}",
                pixels.len()
            ));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn from_fn(width: usize, height: usize, mut f: impl FnMut(usize, usize) -> Rgb8) -> Self {
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                pixels.push(f(x, y));
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn pixels(&self) -> &[Rgb8] {
        &self.pixels
    }

    pub fn get(&self, x: usize, y: usize) -> Rgb8 {
        self.pixels[self.index(x, y)]
    }

    pub fn set(&mut self, x: usize, y: usize, pixel: Rgb8) {
        let index = self.index(x, y);
        self.pixels[index] = pixel;
    }

    pub fn rgb_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.pixels.len() * 3);
        for pixel in &self.pixels {
            bytes.extend_from_slice(&[pixel.r, pixel.g, pixel.b]);
        }
        bytes
    }

    fn index(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }
}

impl MaskGrid {
    pub fn from_bools(width: usize, height: usize, target: Vec<bool>) -> Result<Self, String> {
        let expected = width
            .checked_mul(height)
            .ok_or_else(|| "マスクサイズが大きすぎます。".to_owned())?;
        if target.len() != expected {
            return Err(format!(
                "マスクpixel数が画像サイズと一致しません: expected {expected}, got {}",
                target.len()
            ));
        }
        Ok(Self {
            width,
            height,
            target,
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn target_count(&self) -> usize {
        self.target.iter().filter(|is_target| **is_target).count()
    }

    pub fn is_target(&self, x: usize, y: usize) -> bool {
        self.target[self.index(x, y)]
    }

    fn index(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }
}

pub fn image_to_grid(img: &DynamicImage) -> ImageGrid {
    let rgb = img.to_rgb8();
    let (width, height) = img.dimensions();
    ImageGrid::from_fn(width as usize, height as usize, |x, y| {
        let pixel = rgb.get_pixel(x as u32, y as u32).0;
        Rgb8::new(pixel[0], pixel[1], pixel[2])
    })
}

pub fn image_dimensions(img: &DynamicImage) -> (u32, u32) {
    img.dimensions()
}

pub fn mask_from_image(mask_img: &DynamicImage, width: usize, height: usize) -> MaskGrid {
    let resized = mask_img.resize_exact(width as u32, height as u32, FilterType::Nearest);
    let luma = resized.to_luma8();
    let mut target = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            target.push(luma.get_pixel(x as u32, y as u32).0[0] >= 128);
        }
    }
    MaskGrid {
        width,
        height,
        target,
    }
}

pub fn masked_view(grid: &ImageGrid, mask: &MaskGrid) -> Result<ImageGrid, String> {
    ensure_same_size(grid, mask)?;
    let mut out = grid.clone();
    for y in 0..grid.height {
        for x in 0..grid.width {
            if mask.is_target(x, y) {
                out.set(x, y, Rgb8::WHITE);
            }
        }
    }
    Ok(out)
}

pub fn truth_view(grid: &ImageGrid, mask: &MaskGrid) -> Result<ImageGrid, String> {
    ensure_same_size(grid, mask)?;
    let mut out = ImageGrid::from_fn(grid.width, grid.height, |_x, _y| Rgb8::BLACK);
    for y in 0..grid.height {
        for x in 0..grid.width {
            if mask.is_target(x, y) {
                out.set(x, y, grid.get(x, y));
            }
        }
    }
    Ok(out)
}

pub fn complement(
    grid: &ImageGrid,
    mask: &MaskGrid,
    mode: ComplementMode,
) -> Result<ImageGrid, String> {
    validate_complement_inputs(grid, mask)?;
    match mode {
        ComplementMode::Linear => linear_complement(grid, mask),
        ComplementMode::Kl => kl_complement(grid, mask),
    }
}

pub fn linear_complement(grid: &ImageGrid, mask: &MaskGrid) -> Result<ImageGrid, String> {
    validate_complement_inputs(grid, mask)?;

    let target_count = mask.target_count();
    let iterations = ((target_count as f64).sqrt().ceil() as usize * 2).clamp(20, 300);
    let mean = known_mean_color(grid, mask).ok_or_else(|| {
        "補正対象外のpixelがありません。白マスクの外側を残してください。".to_owned()
    })?;

    let mut current = grid.pixels.clone();
    let mut next = current.clone();
    for y in 0..grid.height {
        for x in 0..grid.width {
            if mask.is_target(x, y) {
                let index = grid.index(x, y);
                current[index] = mean;
                next[index] = mean;
            }
        }
    }

    for _ in 0..iterations {
        for y in 0..grid.height {
            for x in 0..grid.width {
                if !mask.is_target(x, y) {
                    continue;
                }
                let mut sums = [0.0; 3];
                let mut count = 0.0;
                for (nx, ny) in neighbors4(x, y, grid.width, grid.height) {
                    let pixel = current[grid.index(nx, ny)];
                    sums[0] += pixel.r as f64;
                    sums[1] += pixel.g as f64;
                    sums[2] += pixel.b as f64;
                    count += 1.0;
                }
                next[grid.index(x, y)] =
                    Rgb8::from_f64(sums[0] / count, sums[1] / count, sums[2] / count);
            }
        }
        std::mem::swap(&mut current, &mut next);
    }

    let mut out = grid.clone();
    for y in 0..grid.height {
        for x in 0..grid.width {
            if mask.is_target(x, y) {
                out.set(x, y, current[grid.index(x, y)]);
            }
        }
    }
    Ok(out)
}

pub fn kl_complement(grid: &ImageGrid, mask: &MaskGrid) -> Result<ImageGrid, String> {
    validate_complement_inputs(grid, mask)?;

    let linear = linear_complement(grid, mask)?;
    let target = boundary_color_histogram(grid, mask).or_else(|| known_color_histogram(grid, mask));
    let Some(target) = target else {
        return Err("KL補完に使える既知pixelがありません。".to_owned());
    };

    let representatives = target.representative_colors();
    let mut quotas = target.quotas_for(mask.target_count());
    let mut out = linear.clone();

    for y in 0..grid.height {
        for x in 0..grid.width {
            if !mask.is_target(x, y) {
                continue;
            }
            let Some(best_bin) = nearest_available_bin(linear.get(x, y), &representatives, &quotas)
            else {
                return Ok(out);
            };
            out.set(x, y, representatives[best_bin]);
            quotas[best_bin] -= 1;
        }
    }

    Ok(out)
}

pub fn evaluate_mask(
    predicted: &ImageGrid,
    truth: &ImageGrid,
    mask: &MaskGrid,
) -> Result<Evaluation, String> {
    ensure_same_size(predicted, mask)?;
    ensure_same_size(truth, mask)?;

    let mut absolute_error = 0.0;
    let mut comparisons = 0.0;
    let target_pixels = mask.target_count();

    for y in 0..mask.height {
        for x in 0..mask.width {
            if !mask.is_target(x, y) {
                continue;
            }
            let p = predicted.get(x, y);
            let t = truth.get(x, y);
            absolute_error += (p.r as f64 - t.r as f64).abs();
            absolute_error += (p.g as f64 - t.g as f64).abs();
            absolute_error += (p.b as f64 - t.b as f64).abs();
            comparisons += 3.0;
        }
    }

    let mean_absolute_error = if comparisons > 0.0 {
        absolute_error / comparisons
    } else {
        0.0
    };
    let similarity_percent = (100.0 * (1.0 - mean_absolute_error / 255.0)).clamp(0.0, 100.0);
    Ok(Evaluation {
        similarity_percent,
        mean_absolute_error,
        kl_divergence: histogram_kl_divergence(
            &target_color_histogram(truth, mask),
            &target_color_histogram(predicted, mask),
        ),
        target_pixels,
    })
}

pub fn mode_label(mode: ComplementMode) -> &'static str {
    match mode {
        ComplementMode::Linear => "線形補完",
        ComplementMode::Kl => "KL補完",
    }
}

pub fn kl_divergence(p: [f64; 3], q: [f64; 3]) -> f64 {
    p.into_iter()
        .zip(q)
        .map(|(pi, qi)| {
            let pi = pi.max(EPSILON);
            let qi = qi.max(EPSILON);
            pi * (pi / qi).ln()
        })
        .sum()
}

fn validate_complement_inputs(grid: &ImageGrid, mask: &MaskGrid) -> Result<(), String> {
    ensure_same_size(grid, mask)?;
    let target_count = mask.target_count();
    if target_count == 0 {
        return Err("マスク画像に白い補正対象がありません。".to_owned());
    }
    if target_count == grid.pixels.len() {
        return Err("画像全体が補正対象です。黒い既知領域を残してください。".to_owned());
    }
    Ok(())
}

fn ensure_same_size(grid: &ImageGrid, mask: &MaskGrid) -> Result<(), String> {
    if grid.width != mask.width || grid.height != mask.height {
        return Err(format!(
            "画像とマスクのサイズが一致しません: image={}x{}, mask={}x{}",
            grid.width, grid.height, mask.width, mask.height
        ));
    }
    Ok(())
}

fn known_mean_color(grid: &ImageGrid, mask: &MaskGrid) -> Option<Rgb8> {
    let mut sums = [0.0; 3];
    let mut count = 0.0;
    for y in 0..grid.height {
        for x in 0..grid.width {
            if mask.is_target(x, y) {
                continue;
            }
            let pixel = grid.get(x, y);
            sums[0] += pixel.r as f64;
            sums[1] += pixel.g as f64;
            sums[2] += pixel.b as f64;
            count += 1.0;
        }
    }
    (count > 0.0).then(|| Rgb8::from_f64(sums[0] / count, sums[1] / count, sums[2] / count))
}

fn neighbors4(
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> impl Iterator<Item = (usize, usize)> {
    let mut out = [(usize::MAX, usize::MAX); 4];
    let mut count = 0usize;
    if x > 0 {
        out[count] = (x - 1, y);
        count += 1;
    }
    if x + 1 < width {
        out[count] = (x + 1, y);
        count += 1;
    }
    if y > 0 {
        out[count] = (x, y - 1);
        count += 1;
    }
    if y + 1 < height {
        out[count] = (x, y + 1);
        count += 1;
    }
    out.into_iter().take(count)
}

fn has_target_neighbor8(mask: &MaskGrid, x: usize, y: usize) -> bool {
    let y0 = y.saturating_sub(1);
    let y1 = (y + 1).min(mask.height - 1);
    let x0 = x.saturating_sub(1);
    let x1 = (x + 1).min(mask.width - 1);
    for ny in y0..=y1 {
        for nx in x0..=x1 {
            if nx == x && ny == y {
                continue;
            }
            if mask.is_target(nx, ny) {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Debug)]
struct ColorHistogram {
    counts: [usize; HISTOGRAM_BIN_COUNT],
    sums: [[u64; 3]; HISTOGRAM_BIN_COUNT],
    total: usize,
}

impl ColorHistogram {
    fn new() -> Self {
        Self {
            counts: [0; HISTOGRAM_BIN_COUNT],
            sums: [[0; 3]; HISTOGRAM_BIN_COUNT],
            total: 0,
        }
    }

    fn add(&mut self, pixel: Rgb8) {
        let bin = color_bin(pixel);
        self.counts[bin] += 1;
        self.sums[bin][0] += pixel.r as u64;
        self.sums[bin][1] += pixel.g as u64;
        self.sums[bin][2] += pixel.b as u64;
        self.total += 1;
    }

    fn representative_colors(&self) -> [Rgb8; HISTOGRAM_BIN_COUNT] {
        let mut colors = [Rgb8::BLACK; HISTOGRAM_BIN_COUNT];
        for (bin, color) in colors.iter_mut().enumerate() {
            let count = self.counts[bin];
            *color = if count > 0 {
                Rgb8::from_f64(
                    self.sums[bin][0] as f64 / count as f64,
                    self.sums[bin][1] as f64 / count as f64,
                    self.sums[bin][2] as f64 / count as f64,
                )
            } else {
                bin_center_color(bin)
            };
        }
        colors
    }

    fn quotas_for(&self, target_count: usize) -> [usize; HISTOGRAM_BIN_COUNT] {
        let mut quotas = [0; HISTOGRAM_BIN_COUNT];
        if self.total == 0 || target_count == 0 {
            return quotas;
        }

        let non_empty_bins: Vec<usize> = self
            .counts
            .iter()
            .enumerate()
            .filter_map(|(bin, count)| (*count > 0).then_some(bin))
            .collect();
        if non_empty_bins.is_empty() {
            return quotas;
        }

        if non_empty_bins.len() >= target_count {
            let mut bins_by_count = non_empty_bins;
            bins_by_count.sort_by_key(|bin| std::cmp::Reverse(self.counts[*bin]));
            for bin in bins_by_count.into_iter().take(target_count) {
                quotas[bin] = 1;
            }
            return quotas;
        }

        for bin in &non_empty_bins {
            quotas[*bin] = 1;
        }

        let remaining = target_count - non_empty_bins.len();
        let mut assigned_extra = 0usize;
        let mut remainders = Vec::with_capacity(non_empty_bins.len());

        for bin in &non_empty_bins {
            let desired = self.counts[*bin] as f64 * remaining as f64 / self.total as f64;
            let extra = desired.floor() as usize;
            quotas[*bin] += extra;
            assigned_extra += extra;
            remainders.push((*bin, desired - extra as f64));
        }

        remainders.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        for (bin, _) in remainders.into_iter().take(remaining - assigned_extra) {
            quotas[bin] += 1;
        }

        quotas
    }
}

fn known_color_histogram(grid: &ImageGrid, mask: &MaskGrid) -> Option<ColorHistogram> {
    let mut histogram = ColorHistogram::new();
    for y in 0..grid.height {
        for x in 0..grid.width {
            if !mask.is_target(x, y) {
                histogram.add(grid.get(x, y));
            }
        }
    }
    (histogram.total > 0).then_some(histogram)
}

fn boundary_color_histogram(grid: &ImageGrid, mask: &MaskGrid) -> Option<ColorHistogram> {
    let mut histogram = ColorHistogram::new();
    for y in 0..grid.height {
        for x in 0..grid.width {
            if !mask.is_target(x, y) && has_target_neighbor8(mask, x, y) {
                histogram.add(grid.get(x, y));
            }
        }
    }
    (histogram.total > 0).then_some(histogram)
}

fn target_color_histogram(grid: &ImageGrid, mask: &MaskGrid) -> ColorHistogram {
    let mut histogram = ColorHistogram::new();
    for y in 0..grid.height {
        for x in 0..grid.width {
            if mask.is_target(x, y) {
                histogram.add(grid.get(x, y));
            }
        }
    }
    histogram
}

fn histogram_kl_divergence(p: &ColorHistogram, q: &ColorHistogram) -> f64 {
    if p.total == 0 || q.total == 0 {
        return 0.0;
    }

    let smooth = EPSILON;
    let p_total = p.total as f64 + smooth * HISTOGRAM_BIN_COUNT as f64;
    let q_total = q.total as f64 + smooth * HISTOGRAM_BIN_COUNT as f64;

    p.counts
        .iter()
        .zip(q.counts.iter())
        .map(|(p_count, q_count)| {
            let pi = (*p_count as f64 + smooth) / p_total;
            let qi = (*q_count as f64 + smooth) / q_total;
            pi * (pi / qi).ln()
        })
        .sum()
}

fn nearest_available_bin(
    reference: Rgb8,
    representatives: &[Rgb8; HISTOGRAM_BIN_COUNT],
    quotas: &[usize; HISTOGRAM_BIN_COUNT],
) -> Option<usize> {
    representatives
        .iter()
        .enumerate()
        .filter(|(bin, _)| quotas[*bin] > 0)
        .min_by_key(|(_, candidate)| squared_color_distance(reference, **candidate))
        .map(|(bin, _)| bin)
}

fn squared_color_distance(a: Rgb8, b: Rgb8) -> u32 {
    let dr = a.r as i32 - b.r as i32;
    let dg = a.g as i32 - b.g as i32;
    let db = a.b as i32 - b.b as i32;
    (dr * dr + dg * dg + db * db) as u32
}

fn color_bin(pixel: Rgb8) -> usize {
    let r = channel_bin(pixel.r);
    let g = channel_bin(pixel.g);
    let b = channel_bin(pixel.b);
    (r * HISTOGRAM_BINS_PER_CHANNEL + g) * HISTOGRAM_BINS_PER_CHANNEL + b
}

fn channel_bin(value: u8) -> usize {
    (value as usize * HISTOGRAM_BINS_PER_CHANNEL / 256).min(HISTOGRAM_BINS_PER_CHANNEL - 1)
}

fn bin_center_color(bin: usize) -> Rgb8 {
    let b = bin % HISTOGRAM_BINS_PER_CHANNEL;
    let g = (bin / HISTOGRAM_BINS_PER_CHANNEL) % HISTOGRAM_BINS_PER_CHANNEL;
    let r = bin / (HISTOGRAM_BINS_PER_CHANNEL * HISTOGRAM_BINS_PER_CHANNEL);
    let step = 256.0 / HISTOGRAM_BINS_PER_CHANNEL as f64;
    Rgb8::from_f64(
        r as f64 * step + step * 0.5,
        g as f64 * step + step * 0.5,
        b as f64 * step + step * 0.5,
    )
}

fn clamp_channel(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_grid() -> ImageGrid {
        ImageGrid::from_fn(8, 8, |x, y| Rgb8::new((x * 20) as u8, (y * 20) as u8, 80))
    }

    fn center_mask() -> MaskGrid {
        MaskGrid::from_bools(
            8,
            8,
            (0..8)
                .flat_map(|y| (0..8).map(move |x| (2..=5).contains(&x) && (2..=5).contains(&y)))
                .collect(),
        )
        .unwrap()
    }

    #[test]
    fn masked_view_whites_only_mask_target_pixels() {
        let grid = sample_grid();
        let mask = center_mask();
        let masked = masked_view(&grid, &mask).unwrap();

        assert_eq!(masked.get(3, 3), Rgb8::WHITE);
        assert_eq!(masked.get(1, 3), grid.get(1, 3));
        assert_eq!(masked.get(3, 1), grid.get(3, 1));
        assert_eq!(masked.get(6, 3), grid.get(6, 3));
        assert_eq!(masked.get(3, 6), grid.get(3, 6));
    }

    #[test]
    fn linear_complement_fills_arbitrary_mask() {
        let grid = sample_grid();
        let mask = center_mask();
        let filled = linear_complement(&grid, &mask).unwrap();

        assert_ne!(filled.get(3, 3), Rgb8::WHITE);
        assert_eq!(filled.get(1, 1), grid.get(1, 1));
        assert_eq!(filled.width(), grid.width());
        assert_eq!(filled.height(), grid.height());
    }

    #[test]
    fn kl_complement_moves_target_histogram_toward_boundary_pixels() {
        let grid = ImageGrid::from_fn(12, 12, |x, y| {
            if x == 3 || x == 8 || y == 3 || y == 8 {
                Rgb8::new(30, 30, 220)
            } else {
                Rgb8::new(220, 30, 30)
            }
        });
        let mask = MaskGrid::from_bools(
            12,
            12,
            (0..12)
                .flat_map(|y| (0..12).map(move |x| (4..=7).contains(&x) && (4..=7).contains(&y)))
                .collect(),
        )
        .unwrap();

        let linear = linear_complement(&grid, &mask).unwrap();
        let kl = kl_complement(&grid, &mask).unwrap();
        let target = boundary_color_histogram(&grid, &mask).unwrap();
        let linear_distance =
            histogram_kl_divergence(&target, &target_color_histogram(&linear, &mask));
        let kl_distance = histogram_kl_divergence(&target, &target_color_histogram(&kl, &mask));

        assert!(kl_distance <= linear_distance);
    }

    #[test]
    fn kl_complement_differs_from_linear_when_distribution_disagrees() {
        let grid = ImageGrid::from_fn(12, 12, |x, y| {
            if x == 3 || x == 8 || y == 3 || y == 8 {
                Rgb8::new(30, 30, 220)
            } else {
                Rgb8::new(220, 30, 30)
            }
        });
        let mask = MaskGrid::from_bools(
            12,
            12,
            (0..12)
                .flat_map(|y| (0..12).map(move |x| (4..=7).contains(&x) && (4..=7).contains(&y)))
                .collect(),
        )
        .unwrap();

        let linear = linear_complement(&grid, &mask).unwrap();
        let kl = kl_complement(&grid, &mask).unwrap();
        let changed_pixels = (0..mask.height())
            .flat_map(|y| (0..mask.width()).map(move |x| (x, y)))
            .filter(|(x, y)| mask.is_target(*x, *y) && linear.get(*x, *y) != kl.get(*x, *y))
            .count();

        assert!(changed_pixels > 0);
    }

    #[test]
    fn evaluate_exact_mask_match_is_perfect() {
        let grid = sample_grid();
        let mask = center_mask();
        let evaluation = evaluate_mask(&grid, &grid, &mask).unwrap();

        assert_eq!(evaluation.similarity_percent, 100.0);
        assert_eq!(evaluation.target_pixels, 16);
        assert!(evaluation.kl_divergence.abs() < 1.0e-12);
    }
}
