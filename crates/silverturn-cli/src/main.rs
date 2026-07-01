mod args;
mod diagnostics;
mod progress;

use args::{Args, Command};
use clap::Parser;
use image::{codecs::png::PngEncoder, ColorType, ImageEncoder};
use silverturn_app::{
    render_export_image, write_export_result, AppContext, DatasetMode, ExportImageFormat,
    ExportRecordInfo, SessionStartInfo,
};
use silverturn_core::render::{
    EditRecipe, ExportColorMetadata, ExportResolution, ExportSpec, RollProfile,
};
use silverturn_core::{
    detect_dust, list_available_gpus, preferred_d3d12_gpu_config,
    run_cuda_full_density_pipeline_self_test, run_cuda_pipeline_self_test, run_cuda_smoke_test,
    run_cuda_stress_test, run_gpu_adapter_self_test, run_gpu_identity_roundtrip,
    run_gpu_smoke_test, run_gpu_stress_test, DustDetectionConfig, DustDetectionResult,
    GpuApiBackend, GpuSelectionConfig, GpuStressTestOptions, ImageBuffer,
};
use silverturn_dataset::FileDatasetSink;
use silverturn_dataset::SourceImageRef;
use silverturn_io::supported_extensions;
use std::fs;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::{error, info};

const DUST_MASK_XMP_NS: &str = "https://silverturn.local/ns/dust-mask/1.0/";
const DUST_MASK_XMP_FORMAT: &str = "silverturn-dust-mask-xmp-v1";
const DUST_MASK_OUTPUT_MODE: &str = "legacy_plus_xmp";

#[cfg(windows)]
#[used]
#[no_mangle]
pub static NvOptimusEnablement: u32 = 1;

#[cfg(windows)]
#[used]
#[no_mangle]
pub static AmdPowerXpressRequestHighPerformance: u32 = 1;

#[derive(Debug, Clone)]
struct RunContext {
    run_id: String,
    output_dir: PathBuf,
    dataset_run_root: Option<PathBuf>,
}

fn main() {
    let args = Args::parse();

    // Initialize tracing
    let level = if args.verbose { "debug" } else { "info" };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(level)),
        )
        .init();

    if args.list_gpus {
        print_gpu_list();
        return;
    }

    if args.gpu_self_test {
        let passed = print_gpu_self_test();
        if !passed {
            std::process::exit(1);
        }
        return;
    }

    if args.gpu_identity_self_test {
        let passed = print_gpu_identity_self_test();
        if !passed {
            std::process::exit(1);
        }
        return;
    }

    if args.cuda_self_test {
        let passed = print_cuda_self_test();
        if !passed {
            std::process::exit(1);
        }
        return;
    }

    if args.cuda_pipeline_self_test {
        let passed = print_cuda_pipeline_self_test();
        if !passed {
            std::process::exit(1);
        }
        return;
    }

    if args.cuda_full_density_pipeline_test || args.cuda_production_self_test {
        let passed = print_cuda_full_density_pipeline_self_test();
        if !passed {
            std::process::exit(1);
        }
        return;
    }

    if args.cuda_stress_test {
        let passed = print_cuda_stress_test(&args);
        if !passed {
            std::process::exit(1);
        }
        return;
    }

    if args.gpu_adapter_self_test {
        let passed = print_gpu_adapter_self_test();
        if !passed {
            std::process::exit(1);
        }
        return;
    }

    if args.gpu_stress_test {
        let passed = print_gpu_stress_test(&args);
        if !passed {
            std::process::exit(1);
        }
        return;
    }

    if let Some(Command::DiagnoseInversion(diagnose_args)) = args.command {
        if let Err(err) = diagnostics::run_diagnose_inversion(diagnose_args) {
            error!(error = %err, "inversion diagnostics failed");
            std::process::exit(1);
        }
        return;
    }

    let input = match args.input.as_ref() {
        Some(value) => value,
        None => {
            error!("--input is required unless a subcommand is used");
            std::process::exit(2);
        }
    };
    let output = match args.output.as_ref() {
        Some(value) => value,
        None => {
            error!("--output is required unless a subcommand is used");
            std::process::exit(2);
        }
    };
    let export_resolution = match ExportResolution::from_config_value(&args.export_resolution) {
        Some(value) => value,
        None => {
            error!(
                value = %args.export_resolution,
                "invalid --export-resolution; use low, medium, high, or original"
            );
            std::process::exit(2);
        }
    };

    let run_context = match prepare_run_context(output, args.dataset_root.as_deref()) {
        Ok(ctx) => ctx,
        Err(e) => {
            error!(error = %e, "failed to prepare run directories");
            std::process::exit(1);
        }
    };

    let app_context = build_app_context(run_context.dataset_run_root.as_deref());
    let session_info = build_session_start_info();

    // Configure thread pool
    let num_threads = if args.jobs == 0 {
        (num_cpus() / 2).max(1)
    } else {
        args.jobs
    };

    rayon::ThreadPoolBuilder::new()
        .num_threads(num_threads)
        .build_global()
        .expect("failed to build rayon thread pool");

    info!(threads = num_threads, "SilverTurn starting");
    info!(
        run_id = %run_context.run_id,
        output_dir = %run_context.output_dir.display(),
        dataset_dir = ?run_context
            .dataset_run_root
            .as_ref()
            .map(|p| p.display().to_string()),
        "prepared run directories"
    );

    app_context.record_session_started(&session_info);

    // Collect input files
    let input_files = collect_input_files(input);
    if input_files.is_empty() {
        error!("no supported image files found in {:?}", input);
        std::process::exit(1);
    }

    info!(count = input_files.len(), "found input files");

    let pb = progress::create_progress_bar(input_files.len() as u64);

    let mut success = 0usize;
    let mut failed = 0usize;

    for input_path in &input_files {
        let filename = input_path.file_name().unwrap_or_default().to_string_lossy();
        pb.set_message(filename.to_string());

        match process_file(
            &app_context,
            &session_info.session_id,
            &run_context.run_id,
            input_path,
            &run_context.output_dir,
            args.verbose,
            args.display_gamma,
            export_resolution,
            args.dust_mask,
        ) {
            Ok(()) => success += 1,
            Err(e) => {
                error!(file = %filename, error = %e, "conversion failed");
                failed += 1;
            }
        }
        pb.inc(1);
    }

    pb.finish_with_message("done");

    info!(success, failed, run_id = %run_context.run_id, "batch complete");

    if failed > 0 {
        std::process::exit(1);
    }
}

fn print_gpu_list() {
    for device in list_available_gpus() {
        println!(
            "[{}] {} | vendor={} | backend={} | type={} | memory_mb={} | available_mb={} | luid={} | vendor_id={} | device_id={} | subsystem_id={} | revision={} | dedicated_vram_bytes={} | software={} | cuda_ordinal={} | cuda_uuid={} | cuda_luid={}",
            device.index,
            device.name,
            device.vendor,
            device.api_backend.label(),
            device.device_type.label(),
            device
                .memory_total_mb
                .map(|value| value.to_string())
                .unwrap_or_else(|| "unknown".to_string()),
            device
                .memory_available_mb
                .map(|value| value.to_string())
                .unwrap_or_else(|| "unknown".to_string()),
            match (device.adapter_luid_high, device.adapter_luid_low) {
                (Some(high), Some(low)) => format!("{:08X}:{:08X}", high as u32, low),
                _ => "unknown".to_string(),
            },
            device
                .vendor_id
                .map(|value| format!("0x{value:04X}"))
                .unwrap_or_else(|| "unknown".to_string()),
            device
                .device_id
                .map(|value| format!("0x{value:04X}"))
                .unwrap_or_else(|| "unknown".to_string()),
            device
                .subsystem_id
                .map(|value| format!("0x{value:08X}"))
                .unwrap_or_else(|| "unknown".to_string()),
            device
                .revision
                .map(|value| value.to_string())
                .unwrap_or_else(|| "unknown".to_string()),
            device
                .dedicated_video_memory_bytes
                .map(|value| value.to_string())
                .unwrap_or_else(|| "unknown".to_string()),
            device.is_software_adapter,
            device
                .cuda_ordinal
                .map(|value| value.to_string())
                .unwrap_or_else(|| "unknown".to_string()),
            device.cuda_uuid.as_deref().unwrap_or("unknown"),
            device.cuda_luid.as_deref().unwrap_or("unknown")
        );
    }
    println!(
        "Use --gpu-identity-self-test for the RGBA32Float identity roundtrip, --gpu-self-test for the D3D12 compute smoke test, or --cuda-self-test for the CUDA compute smoke test."
    );
}

fn print_gpu_adapter_self_test() -> bool {
    let config = preferred_d3d12_gpu_config().unwrap_or_default();
    match run_gpu_adapter_self_test(&config) {
        Ok(result) => {
            println_gpu_stress_result("gpu-adapter-self-test", &result);
            result.adapter_match && result.verification_passed && !result.fallback_entered
        }
        Err(error) => {
            println!("gpu-adapter-self-test passed=false error={error}");
            false
        }
    }
}

fn print_gpu_stress_test(args: &Args) -> bool {
    let backend = args
        .backend
        .parse::<GpuApiBackend>()
        .unwrap_or(GpuApiBackend::D3d12);
    let (adapter_luid_high, adapter_luid_low) = args
        .adapter_luid
        .map(|(high, low)| (Some(high), Some(low)))
        .unwrap_or((None, None));
    let options = GpuStressTestOptions {
        backend,
        adapter_name: args.adapter_name.clone(),
        adapter_luid_low,
        adapter_luid_high,
        seconds: args.seconds,
        width: args.width,
        height: args.height,
        repeat: args.repeat,
        hold_mb: silverturn_core::gpu_stress_hold_mb_from_env(),
    };
    match run_gpu_stress_test(&options) {
        Ok(result) => {
            println_gpu_stress_result("gpu-stress-test", &result);
            result.adapter_match
                && result.verification_passed
                && !result.fallback_entered
                && result.gpu_timestamp_ms.unwrap_or(0.0) > 0.0
        }
        Err(error) => {
            println!("gpu-stress-test passed=false error={error}");
            false
        }
    }
}

fn print_cuda_stress_test(args: &Args) -> bool {
    let (adapter_luid_high, adapter_luid_low) = args
        .adapter_luid
        .map(|(high, low)| (Some(high), Some(low)))
        .unwrap_or((None, None));
    let options = GpuStressTestOptions {
        backend: GpuApiBackend::Cuda,
        adapter_name: args.adapter_name.clone(),
        adapter_luid_low,
        adapter_luid_high,
        seconds: args.seconds,
        width: args.width,
        height: args.height,
        repeat: args.repeat,
        hold_mb: silverturn_core::gpu_stress_hold_mb_from_env(),
    };
    match run_cuda_stress_test(&options) {
        Ok(result) => {
            println_cuda_stress_result("cuda-stress-test", &result);
            result.verification_passed
                && !result.fallback_entered
                && result.real_cuda_gpu_ms.unwrap_or(0.0) > 0.0
        }
        Err(error) => {
            println!("cuda-stress-test passed=false error={error}");
            false
        }
    }
}

fn println_cuda_stress_result(label: &str, result: &silverturn_core::CudaStressTestResult) {
    println!(
        "{label} backend={} adapter=\"{}\" vendor={} ordinal={:?} uuid={} luid={} fallback={} verification_passed={} allocated_device_bytes={} upload_bytes={} readback_bytes={} repeat={} groups={} real_cuda_gpu_ms={:.6} cpu_upload_ms={:.3} cpu_submit_wait_ms={:.3} cpu_readback_ms={:.3}",
        result.backend,
        result.adapter_name,
        result.adapter_vendor,
        result.adapter_ordinal,
        result.adapter_uuid.as_deref().unwrap_or("none"),
        result.adapter_luid.as_deref().unwrap_or("none"),
        result.fallback_entered,
        result.verification_passed,
        result.allocated_device_bytes,
        result.upload_bytes,
        result.readback_bytes,
        result.repeat,
        result.dispatch_group_count,
        result.real_cuda_gpu_ms.unwrap_or(0.0),
        result.cpu_upload_ms,
        result.cpu_submit_wait_ms,
        result.cpu_readback_ms
    );
    println!(
        "cuda_memory_before free={:?} total={:?}",
        result.cuda_free_before_bytes, result.cuda_total_before_bytes
    );
    println!(
        "cuda_memory_after_alloc free={:?} total={:?} delta_used={:?}",
        result.cuda_free_after_alloc_bytes,
        result.cuda_total_after_alloc_bytes,
        match (
            result.cuda_free_before_bytes,
            result.cuda_free_after_alloc_bytes
        ) {
            (Some(before), Some(after)) => Some::<u64>(before.saturating_sub(after)),
            _ => None,
        }
    );
    println!(
        "cuda_memory_after_finish free={:?} total={:?}",
        result.cuda_free_after_finish_bytes, result.cuda_total_after_finish_bytes
    );
    println!(
        "cuda_memory_after_free free={:?} total={:?}",
        result.cuda_free_after_free_bytes, result.cuda_total_after_free_bytes
    );
}

fn println_gpu_stress_result(label: &str, result: &silverturn_core::GpuStressTestResult) {
    println!(
        "{label} backend={} selected_adapter=\"{}\" selected_luid={} actual_adapter=\"{}\" actual_luid={} adapter_match={} fallback={} verification_passed={} allocated_default_heap_bytes={} upload_bytes={} readback_bytes={} repeat={} groups={} gpu_timestamp_ms={:.6} cpu_upload_ms={:.3} cpu_submit_wait_ms={:.3} cpu_readback_ms={:.3}",
        result.backend,
        result.selected_adapter.name,
        result.selected_adapter.luid_label(),
        result.actual_adapter.name,
        result.actual_adapter.luid_label(),
        result.adapter_match,
        result.fallback_entered,
        result.verification_passed,
        result.allocated_default_heap_bytes,
        result.upload_bytes,
        result.readback_bytes,
        result.repeat,
        result.dispatch_group_count,
        result.gpu_timestamp_ms.unwrap_or(0.0),
        result.cpu_upload_ms,
        result.cpu_submit_wait_ms,
        result.cpu_readback_ms
    );
    println!(
        "memory_before budget={} current_usage={} available={}",
        result.memory_budget_before_bytes,
        result.memory_current_before_bytes,
        result.memory_available_before_bytes
    );
    println!(
        "memory_after_alloc budget={} current_usage={} available={} delta_current_usage={}",
        result.memory_budget_after_alloc_bytes,
        result.memory_current_after_alloc_bytes,
        result.memory_available_after_alloc_bytes,
        result
            .memory_current_after_alloc_bytes
            .saturating_sub(result.memory_current_before_bytes)
    );
    println!(
        "memory_after_finish budget={} current_usage={} available={} delta_current_usage={}",
        result.memory_budget_after_finish_bytes,
        result.memory_current_after_finish_bytes,
        result.memory_available_after_finish_bytes,
        result
            .memory_current_after_finish_bytes
            .saturating_sub(result.memory_current_before_bytes)
    );
}

fn print_gpu_self_test() -> bool {
    let result = run_gpu_smoke_test(&GpuSelectionConfig::default());
    println!(
        "backend={} adapter=\"{}\" vendor={} input_len={} mean_abs_error={:.8} max_abs_error={:.8} p99_abs_error={:.8} elapsed_ms={} passed={}",
        result.backend,
        result.adapter_name,
        result.adapter_vendor,
        result.input_len,
        result.mean_abs_error,
        result.max_abs_error,
        result.p99_abs_error,
        result.elapsed_ms,
        result.passed
    );
    if let Some(reason) = result.skipped_reason.as_ref() {
        println!("skipped_reason={reason}");
    }
    if let Some(error) = result.error.as_ref() {
        println!("error={error}");
    }
    result.passed
}

fn print_gpu_identity_self_test() -> bool {
    let image = ImageBuffer::from_u8(
        &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 230, 120, 80],
        5,
        1,
    );
    let result = run_gpu_identity_roundtrip(&GpuSelectionConfig::default(), &image);
    match result {
        Ok(output) => {
            let actual = output.image.to_u8();
            let expected = image.to_u8();
            let passed = actual == expected;
            println!(
                "backend={} adapter=\"{}\" vendor={} width={} height={} elapsed_ms={} passed={}",
                output.device.api_backend.label(),
                output.device.name,
                output.device.vendor,
                output.image.width(),
                output.image.height(),
                output.elapsed_ms,
                passed
            );
            if !passed {
                println!("expected={expected:?}");
                println!("actual={actual:?}");
            }
            passed
        }
        Err(err) => {
            println!("backend=unknown adapter=\"\" vendor=unknown passed=false error={err}");
            false
        }
    }
}

fn print_cuda_self_test() -> bool {
    let result = run_cuda_smoke_test(&GpuSelectionConfig::default());
    println!(
        "backend={} adapter=\"{}\" vendor={} input_len={} mean_abs_error={:.8} max_abs_error={:.8} p99_abs_error={:.8} elapsed_ms={} passed={}",
        result.backend,
        result.adapter_name,
        result.adapter_vendor,
        result.input_len,
        result.mean_abs_error,
        result.max_abs_error,
        result.p99_abs_error,
        result.elapsed_ms,
        result.passed
    );
    if let Some(reason) = result.skipped_reason.as_ref() {
        println!("skipped_reason={reason}");
    }
    if let Some(error) = result.error.as_ref() {
        println!("error={error}");
    }
    result.passed
}

fn print_cuda_pipeline_self_test() -> bool {
    let result = run_cuda_pipeline_self_test(&GpuSelectionConfig::default());
    println!(
        "backend={} adapter=\"{}\" vendor={} ordinal={:?} uuid={} luid={} input_len={} mean_abs_error={:.8} max_abs_error={:.8} p99_abs_error={:.8} elapsed_ms={} real_cuda_gpu_ms={:?} upload_ms={:?} submit_sync_ms={:?} readback_ms={:?} upload_bytes={} readback_bytes={} device_bytes={} intermediate_readback_count={} kernel_count={} cache_used={} smoke_wrapper_used={} device_resident_chain={} cuda_free_before={:?} cuda_total_before={:?} cuda_free_after={:?} cuda_total_after={:?} passed={}",
        result.backend,
        result.adapter_name,
        result.adapter_vendor,
        result.adapter_ordinal,
        result.adapter_uuid.as_deref().unwrap_or("unknown"),
        result.adapter_luid.as_deref().unwrap_or("unknown"),
        result.input_len,
        result.mean_abs_error,
        result.max_abs_error,
        result.p99_abs_error,
        result.elapsed_ms,
        result.real_cuda_gpu_ms,
        result.cpu_upload_ms,
        result.cpu_submit_sync_ms,
        result.cpu_readback_ms,
        result.upload_bytes,
        result.readback_bytes,
        result.device_bytes,
        result.intermediate_readback_count,
        result.kernel_count,
        result.cache_used,
        result.smoke_wrapper_used,
        result.device_resident_chain_used,
        result.cuda_free_before_bytes,
        result.cuda_total_before_bytes,
        result.cuda_free_after_bytes,
        result.cuda_total_after_bytes,
        result.passed
    );
    if let Some(error) = result.error.as_ref() {
        println!("error={error}");
    }
    result.passed
}

fn print_cuda_full_density_pipeline_self_test() -> bool {
    let result = run_cuda_full_density_pipeline_self_test(&GpuSelectionConfig::default());
    println!(
        "backend={} adapter=\"{}\" vendor={} ordinal={:?} uuid={} luid={} input_len={} mean_abs_error={:.8} max_abs_error={:.8} p99_abs_error={:.8} elapsed_ms={} real_cuda_gpu_ms={:?} upload_ms={:?} submit_sync_ms={:?} readback_ms={:?} upload_bytes={} readback_bytes={} device_bytes={} intermediate_readback_count={} kernel_count={} cache_used={} smoke_wrapper_used={} device_resident_chain={} cuda_free_before={:?} cuda_total_before={:?} cuda_free_after={:?} cuda_total_after={:?} passed={}",
        result.backend,
        result.adapter_name,
        result.adapter_vendor,
        result.adapter_ordinal,
        result.adapter_uuid.as_deref().unwrap_or("unknown"),
        result.adapter_luid.as_deref().unwrap_or("unknown"),
        result.input_len,
        result.mean_abs_error,
        result.max_abs_error,
        result.p99_abs_error,
        result.elapsed_ms,
        result.real_cuda_gpu_ms,
        result.cpu_upload_ms,
        result.cpu_submit_sync_ms,
        result.cpu_readback_ms,
        result.upload_bytes,
        result.readback_bytes,
        result.device_bytes,
        result.intermediate_readback_count,
        result.kernel_count,
        result.cache_used,
        result.smoke_wrapper_used,
        result.device_resident_chain_used,
        result.cuda_free_before_bytes,
        result.cuda_total_before_bytes,
        result.cuda_free_after_bytes,
        result.cuda_total_after_bytes,
        result.passed
    );
    if let Some(error) = result.error.as_ref() {
        println!("error={error}");
    }
    result.passed
}

fn process_file(
    app_context: &AppContext,
    session_id: &str,
    run_id: &str,
    input_path: &Path,
    output_dir: &Path,
    enable_diagnostics: bool,
    display_gamma: bool,
    export_resolution: ExportResolution,
    dust_mask: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let total_start = Instant::now();
    let render_start = Instant::now();
    let export_spec = ExportSpec {
        color_metadata: ExportColorMetadata::SidecarJson,
        resolution: export_resolution,
        ..ExportSpec::from_display_gamma(display_gamma)
    };
    let result = render_export_image(
        input_path,
        &RollProfile::neutral_density_default(),
        &EditRecipe::default(),
        export_spec,
    )?;
    let render_elapsed = render_start.elapsed();
    let image = &result.image;

    let dust_detection = if dust_mask {
        Some(detect_dust(image, &DustDetectionConfig::default()))
    } else {
        None
    };

    if enable_diagnostics {
        let u16_data = image.to_u16();
        let min_u16 = u16_data.iter().copied().min().unwrap_or(0);
        let max_u16 = u16_data.iter().copied().max().unwrap_or(0);
        let sum: u64 = u16_data.iter().map(|&v| v as u64).sum();
        let mean_u16 = if !u16_data.is_empty() {
            sum as f64 / u16_data.len() as f64
        } else {
            0.0
        };
        tracing::debug!(
            min = min_u16,
            max = max_u16,
            mean = mean_u16 as f32,
            "pre-write u16 stats"
        );
    }

    let out_name = input_path.file_stem().unwrap_or_default().to_string_lossy();
    let out_path = output_dir.join(format!("{}_{}_pos.tiff", run_id, out_name));
    let write_artifacts =
        write_export_result(&result, &out_path, ExportImageFormat::Tiff, &export_spec)?;
    if let Some(dust_detection) = dust_detection.as_ref() {
        let (mask_path, report_path, xmp_path) =
            write_dust_artifacts(run_id, &out_name, output_dir, dust_detection)?;
        info!(
            file = %out_name,
            dust_spots = dust_detection.spots.len(),
            dust_coverage = dust_detection.coverage_ratio(),
            dust_mask = %mask_path.display(),
            dust_report = %report_path.display(),
            dust_xmp = %xmp_path.display(),
            "wrote dust mask artifacts"
        );
    }
    app_context.record_exported(&build_export_record_info(
        session_id, &out_name, input_path, &out_path,
    )?);

    let total_elapsed = total_start.elapsed();
    let accounted = render_elapsed
        + write_artifacts.export_prep
        + write_artifacts.encode
        + write_artifacts.color_metadata;
    let other_elapsed = total_elapsed.checked_sub(accounted).unwrap_or_default();

    if let Some(metrics) = result.statistics.metrics.as_ref() {
        info!(
            file = %out_name,
            clipping_r = metrics.clipping_rate_r,
            clipping_g = metrics.clipping_rate_g,
            clipping_b = metrics.clipping_rate_b,
            dynamic_range = metrics.dynamic_range_stops,
            "converted"
        );
    } else {
        info!(file = %out_name, output = %out_path.display(), "converted");
    }

    info!(
        file = %out_name,
        run_id = %run_id,
        output = %out_path.display(),
        render_ms = duration_ms(render_elapsed),
        convert_prep_ms = duration_ms(result.timings.prep_ms),
        convert_inversion_cap_ms = duration_ms(result.timings.inversion_cap_ms),
        convert_auto_expose_ms = duration_ms(result.timings.auto_expose_ms),
        convert_white_balance_ms = duration_ms(result.timings.white_balance_ms),
        convert_metrics_ms = duration_ms(result.timings.metrics_ms),
        convert_other_ms = duration_ms(result.timings.other_ms),
        convert_internal_total_ms = duration_ms(result.timings.total_ms),
        export_prep_ms = duration_ms(write_artifacts.export_prep),
        write_ms = duration_ms(write_artifacts.encode),
        color_metadata_ms = duration_ms(write_artifacts.color_metadata),
        other_ms = duration_ms(other_elapsed),
        total_ms = duration_ms(total_elapsed),
        "timing"
    );

    Ok(())
}

fn write_dust_artifacts(
    run_id: &str,
    out_name: &str,
    output_dir: &Path,
    detection: &DustDetectionResult,
) -> Result<(PathBuf, PathBuf, PathBuf), Box<dyn std::error::Error>> {
    let mask_path = output_dir.join(format!("{}_{}_dust_mask.tiff", run_id, out_name));
    let report_path = output_dir.join(format!("{}_{}_dust_mask.json", run_id, out_name));
    let xmp_path = output_dir.join(format!("{}_{}_dust_mask.xmp", run_id, out_name));

    let mask_image = detection.to_mask_image();
    silverturn_io::write_tiff_16bit(&mask_image, &mask_path)?;

    let report_json = serde_json::to_string_pretty(detection)?;
    let report_file = File::create(&report_path)?;
    let mut writer = BufWriter::new(report_file);
    writer.write_all(report_json.as_bytes())?;
    writer.write_all(b"\n")?;

    write_dust_mask_xmp(&xmp_path, out_name, detection, &report_json)?;

    Ok((mask_path, report_path, xmp_path))
}

fn write_dust_mask_xmp(
    path: &Path,
    out_name: &str,
    detection: &DustDetectionResult,
    report_json: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let body = dust_mask_xmp_body(out_name, detection, report_json)?;
    fs::write(path, body)?;
    Ok(())
}

fn dust_mask_xmp_body(
    out_name: &str,
    detection: &DustDetectionResult,
    report_json: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let png_bytes = dust_mask_png_bytes(detection)?;
    let encoded_png = wrap_base64(&base64_encode(&png_bytes), 76, 8);
    let created = current_utc_rfc3339();
    let name = xml_escape(out_name);
    let report = xml_escape(report_json);
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="silverturn">
  <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
    <rdf:Description rdf:about=""
      xmlns:dmr="{ns}"
      dmr:format="{format}"
      dmr:role="silverturn_dust_detection"
      dmr:outputMode="{output_mode}"
      dmr:createdUtc="{created}"
      dmr:sourceName="{name}"
      dmr:maskWidth="{width}"
      dmr:maskHeight="{height}"
      dmr:maskPixels="{pixels}"
      dmr:candidatePixels="{candidates}"
      dmr:spotCount="{spots}">
      <dmr:MaskPngEncoding>base64/png</dmr:MaskPngEncoding>
      <dmr:MaskPng>
{encoded_png}
      </dmr:MaskPng>
      <dmr:ReportJson>{report}</dmr:ReportJson>
    </rdf:Description>
  </rdf:RDF>
</x:xmpmeta>
"#,
        ns = DUST_MASK_XMP_NS,
        format = DUST_MASK_XMP_FORMAT,
        output_mode = DUST_MASK_OUTPUT_MODE,
        created = xml_escape(&created),
        name = name,
        width = detection.width,
        height = detection.height,
        pixels = detection.masked_pixels,
        candidates = detection.candidate_pixels,
        spots = detection.spots.len(),
        encoded_png = encoded_png,
        report = report
    ))
}

fn dust_mask_png_bytes(
    detection: &DustDetectionResult,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let pixels: Vec<u8> = detection
        .mask_pixels
        .iter()
        .map(|value| if *value == 0 { 0 } else { 255 })
        .collect();
    let mut out = Vec::new();
    let encoder = PngEncoder::new(&mut out);
    encoder.write_image(
        &pixels,
        detection.width,
        detection.height,
        ColorType::L8.into(),
    )?;
    Ok(out)
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut index = 0usize;
    while index < bytes.len() {
        let b0 = bytes[index];
        let b1 = bytes.get(index + 1).copied().unwrap_or(0);
        let b2 = bytes.get(index + 2).copied().unwrap_or(0);
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);

        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if index + 1 < bytes.len() {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if index + 2 < bytes.len() {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        index += 3;
    }
    out
}

fn wrap_base64(encoded: &str, line_width: usize, indent: usize) -> String {
    let prefix = " ".repeat(indent);
    encoded
        .as_bytes()
        .chunks(line_width)
        .map(|chunk| format!("{}{}", prefix, String::from_utf8_lossy(chunk)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn prepare_run_context(
    output_parent: &Path,
    dataset_root: Option<&Path>,
) -> Result<RunContext, Box<dyn std::error::Error>> {
    fs::create_dir_all(output_parent)?;

    let run_number = next_run_number(output_parent)?;
    let run_id = format!("run-{:03}", run_number);
    let output_dir = output_parent.join(&run_id);
    fs::create_dir_all(&output_dir)?;

    let dataset_run_root = if let Some(root) = dataset_root {
        fs::create_dir_all(root)?;
        let run_root = root.join(&run_id);
        fs::create_dir_all(&run_root)?;
        Some(run_root)
    } else {
        None
    };

    Ok(RunContext {
        run_id,
        output_dir,
        dataset_run_root,
    })
}

fn next_run_number(parent: &Path) -> Result<u32, Box<dyn std::error::Error>> {
    let mut max_run = 0u32;

    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }

        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some(number) = parse_run_number(&name) {
            max_run = max_run.max(number);
        }
    }

    Ok(max_run + 1)
}

fn parse_run_number(name: &str) -> Option<u32> {
    let suffix = name.strip_prefix("run-")?;
    suffix.parse::<u32>().ok()
}

fn collect_input_files(path: &PathBuf) -> Vec<PathBuf> {
    if path.is_file() {
        return vec![path.clone()];
    }

    let exts = supported_extensions();
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(ext) = p.extension() {
                    let ext = ext.to_string_lossy().to_lowercase();
                    if exts.contains(&ext.as_str()) {
                        files.push(p);
                    }
                }
            }
        }
    }
    files.sort();
    files
}

fn num_cpus() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

fn build_app_context(dataset_root: Option<&Path>) -> AppContext {
    let dataset_sink = dataset_root.map(|root| {
        Arc::new(FileDatasetSink::new(root.to_path_buf())) as Arc<dyn silverturn_app::DatasetSink>
    });

    AppContext { dataset_sink }
}

fn build_session_start_info() -> SessionStartInfo {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let nanos = now.subsec_nanos();
    let stamp = current_utc_rfc3339();

    SessionStartInfo {
        event_id: format!("session_start_{}_{}", secs, nanos),
        session_id: format!("session_{}_{}", secs, nanos),
        created_at_utc: stamp,
        mode: DatasetMode::Product,
        operator_id: None,
        scanner_id: None,
        scanner_setup_id: None,
        app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        notes: None,
    }
}

fn build_export_record_info(
    session_id: &str,
    image_id: &str,
    input_path: &Path,
    output_path: &Path,
) -> Result<ExportRecordInfo, Box<dyn std::error::Error>> {
    let now = SystemTime::now();
    let now_unix = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = now_unix.as_secs();
    let nanos = now_unix.subsec_nanos();
    let source_meta = fs::metadata(input_path)?;
    let modified = source_meta.modified().unwrap_or(UNIX_EPOCH);

    Ok(ExportRecordInfo {
        event_id: format!("export_{}_{}", secs, nanos),
        session_id: session_id.to_string(),
        created_at_utc: format_system_time_rfc3339(now),
        mode: DatasetMode::Product,
        image_id: Some(image_id.to_string()),
        source_image: SourceImageRef {
            path: input_path.to_string_lossy().to_string(),
            file_size_bytes: source_meta.len(),
            modified_at_utc: format_system_time_rfc3339(modified),
            hash: None,
        },
        output_path: output_path.to_string_lossy().to_string(),
        format: "tiff16".to_string(),
    })
}

fn current_utc_rfc3339() -> String {
    format_system_time_rfc3339(SystemTime::now())
}

fn duration_ms(duration: Duration) -> u128 {
    duration.as_millis()
}

fn format_system_time_rfc3339(time: SystemTime) -> String {
    let now = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_secs = now.as_secs() as i64;
    let secs_of_day = total_secs.rem_euclid(86_400);
    let days = total_secs.div_euclid(86_400);

    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Civil date conversion from days since Unix epoch (1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if month <= 2 { 1 } else { 0 };

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, month, day, hour, minute, second
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_encoder_matches_standard_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn dust_xmp_embeds_png_mask_and_escaped_report() {
        let detection = DustDetectionResult {
            width: 2,
            height: 2,
            config: DustDetectionConfig::default(),
            spots: Vec::new(),
            candidate_pixels: 2,
            masked_pixels: 2,
            mask_pixels: vec![0, 1, 1, 0],
        };

        let png = dust_mask_png_bytes(&detection).expect("mask PNG");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        let body =
            dust_mask_xmp_body("frame & one", &detection, r#"{"name":"a&b"}"#).expect("XMP body");
        assert!(body.contains(DUST_MASK_XMP_FORMAT));
        assert!(body.contains(r#"dmr:outputMode="legacy_plus_xmp""#));
        assert!(body.contains(r#"dmr:sourceName="frame &amp; one""#));
        assert!(body.contains(r#"dmr:maskWidth="2""#));
        assert!(body.contains(r#"dmr:maskHeight="2""#));
        assert!(body.contains("iVBOR"));
        assert!(body.contains("{&quot;name&quot;:&quot;a&amp;b&quot;}"));
    }

    #[test]
    fn dust_artifacts_keep_tiff_json_and_add_xmp() {
        let detection = DustDetectionResult {
            width: 2,
            height: 2,
            config: DustDetectionConfig::default(),
            spots: Vec::new(),
            candidate_pixels: 2,
            masked_pixels: 2,
            mask_pixels: vec![0, 1, 1, 0],
        };
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("silverturn_dust_xmp_test_{unique}"));
        std::fs::create_dir_all(&dir).expect("test output dir");

        let (mask_path, report_path, xmp_path) =
            write_dust_artifacts("run-001", "frame", &dir, &detection).expect("dust artifacts");

        assert!(mask_path.ends_with("run-001_frame_dust_mask.tiff"));
        assert!(report_path.ends_with("run-001_frame_dust_mask.json"));
        assert!(xmp_path.ends_with("run-001_frame_dust_mask.xmp"));
        assert!(mask_path.exists());
        assert!(report_path.exists());
        assert!(xmp_path.exists());

        let report = std::fs::read_to_string(&report_path).expect("report JSON");
        assert!(report.contains(r#""masked_pixels": 2"#));
        let xmp = std::fs::read_to_string(&xmp_path).expect("XMP sidecar");
        assert!(xmp.contains(DUST_MASK_XMP_FORMAT));
        assert!(xmp.contains(r#"dmr:outputMode="legacy_plus_xmp""#));
        assert!(xmp.contains("base64/png"));
        assert!(xmp.contains("iVBOR"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
