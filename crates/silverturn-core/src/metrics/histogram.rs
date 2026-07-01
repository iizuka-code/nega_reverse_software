/// A simple histogram with a fixed number of bins covering [0.0, 1.0].
pub struct Histogram {
    bins: Vec<u64>,
    num_bins: usize,
}

impl Histogram {
    /// Create a new histogram with the given number of bins.
    pub fn new(num_bins: usize) -> Self {
        Self {
            bins: vec![0; num_bins],
            num_bins,
        }
    }

    /// Add a value to the histogram. Values outside [0, 1] are clamped.
    #[inline]
    pub fn add(&mut self, value: f32) {
        let clamped = value.clamp(0.0, 1.0 - f32::EPSILON);
        let idx = (clamped * self.num_bins as f32) as usize;
        self.bins[idx.min(self.num_bins - 1)] += 1;
    }

    /// Total number of samples.
    pub fn total(&self) -> u64 {
        self.bins.iter().sum()
    }

    /// Get the value at a given percentile (0.0–1.0).
    pub fn percentile(&self, p: f32) -> f32 {
        let total = self.total();
        if total == 0 {
            return 0.0;
        }
        let target = (total as f64 * p as f64) as u64;
        let mut cumulative = 0u64;
        for (i, &count) in self.bins.iter().enumerate() {
            cumulative += count;
            if cumulative >= target {
                return (i as f32 + 0.5) / self.num_bins as f32;
            }
        }
        1.0
    }

    /// Shannon entropy of the distribution (in nats).
    pub fn entropy(&self) -> f32 {
        let total = self.total() as f64;
        if total == 0.0 {
            return 0.0;
        }
        let mut ent = 0.0f64;
        for &count in &self.bins {
            if count > 0 {
                let p = count as f64 / total;
                ent -= p * p.ln();
            }
        }
        ent as f32
    }

    pub fn bins(&self) -> &[u64] {
        &self.bins
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_uniform_histogram() {
        let mut hist = Histogram::new(10);
        for i in 0..1000 {
            hist.add(i as f32 / 1000.0);
        }
        assert_eq!(hist.total(), 1000);
        // Each bin should have ~100 samples
        for &count in hist.bins() {
            assert!((count as i64 - 100).unsigned_abs() <= 1);
        }
    }

    #[test]
    fn test_percentile() {
        let mut hist = Histogram::new(100);
        for i in 0..10000 {
            hist.add(i as f32 / 10000.0);
        }
        let p50 = hist.percentile(0.5);
        assert!(
            (p50 - 0.5).abs() < 0.02,
            "median should be ~0.5, got {}",
            p50
        );
    }

    #[test]
    fn test_entropy_uniform() {
        let mut hist = Histogram::new(10);
        for i in 0..10000 {
            hist.add(i as f32 / 10000.0);
        }
        let ent = hist.entropy();
        let max_ent = (10.0f32).ln(); // ln(10) for uniform over 10 bins
        assert!(
            (ent - max_ent).abs() < 0.01,
            "uniform entropy should be ~ln(10)={}, got {}",
            max_ent,
            ent
        );
    }
}
