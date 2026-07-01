use indicatif::{ProgressBar, ProgressStyle};

/// Create a progress bar for batch processing.
pub fn create_progress_bar(total: u64) -> ProgressBar {
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("[{elapsed_precise}] {bar:40.cyan/blue} {pos}/{len} ({eta}) {msg}")
            .expect("valid template")
            .progress_chars("##-"),
    );
    pb
}
