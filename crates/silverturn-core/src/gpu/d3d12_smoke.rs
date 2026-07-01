use super::{
    classify_device, looks_like_high_performance_gpu, populate_trace_config, record_gpu_trace,
    utf16_device_name, vendor_name, D3d12AdapterIdentity, DensityMappingParams,
    DensityPipelineParams, FullDensityPipelineParams, GpuApiBackend, GpuDeviceInfo, GpuDeviceType,
    GpuSelectionConfig, GpuStressTestOptions, GpuStressTestResult, GpuTraceRecord,
    NeutralDensityParams, NoiseReductionParams, NormalizeBaseLogParams, RenderSrgbParams,
};
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::{size_of, ManuallyDrop};
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{Interface, PCSTR};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D12::{
    D3D12CreateDevice, D3D12SerializeRootSignature, ID3D12CommandAllocator, ID3D12CommandList,
    ID3D12CommandQueue, ID3D12Device, ID3D12Fence, ID3D12GraphicsCommandList, ID3D12PipelineState,
    ID3D12QueryHeap, ID3D12Resource, ID3D12RootSignature, D3D12_COMMAND_LIST_TYPE_COMPUTE,
    D3D12_COMMAND_QUEUE_DESC, D3D12_COMMAND_QUEUE_FLAG_NONE, D3D12_COMMAND_QUEUE_PRIORITY_NORMAL,
    D3D12_COMPUTE_PIPELINE_STATE_DESC, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_READBACK, D3D12_HEAP_TYPE_UPLOAD,
    D3D12_PIPELINE_STATE_FLAG_NONE, D3D12_QUERY_HEAP_DESC, D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
    D3D12_QUERY_TYPE_TIMESTAMP, D3D12_RANGE, D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_0,
    D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_BARRIER_FLAG_NONE,
    D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATES,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE,
    D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
    D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_ROOT_DESCRIPTOR, D3D12_ROOT_PARAMETER,
    D3D12_ROOT_PARAMETER_0, D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
    D3D12_ROOT_PARAMETER_TYPE_SRV, D3D12_ROOT_PARAMETER_TYPE_UAV, D3D12_ROOT_SIGNATURE_DESC,
    D3D12_ROOT_SIGNATURE_FLAG_NONE, D3D12_SHADER_BYTECODE, D3D12_SHADER_VISIBILITY_ALL,
    D3D12_TEXTURE_LAYOUT_ROW_MAJOR, D3D_ROOT_SIGNATURE_VERSION_1,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory6, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
};

const DENSITY_MAPPING_SHADER_SOURCE: &str = include_str!("d3d12_density_mapping.hlsl");
const NORMALIZE_BASE_LOG_SHADER_SOURCE: &str = include_str!("d3d12_normalize_base_log.hlsl");
const NEUTRAL_DENSITY_SHADER_SOURCE: &str = include_str!("d3d12_neutral_density.hlsl");
const NOISE_REDUCTION_SHADER_SOURCE: &str = include_str!("d3d12_noise_reduction.hlsl");
const BAYER_PROXY_SHADER_SOURCE: &str = include_str!("d3d12_bayer_proxy.hlsl");
const DISPLAY_SRGB_SHADER_SOURCE: &str = include_str!("d3d12_display_srgb.hlsl");
const IDENTITY_SHADER_SOURCE: &str = include_str!("d3d12_identity.hlsl");
const RENDER_SRGB_SHADER_SOURCE: &str = include_str!("d3d12_render_srgb.hlsl");
const RENDER_LINEAR_SRGB_SHADER_SOURCE: &str = include_str!("d3d12_render_linear_srgb.hlsl");
const THREADS_PER_GROUP: u32 = 64;
const MAX_DISPATCH_GROUPS_PER_DIMENSION: u32 = 65_535;
const ROOT_CONSTANT_COUNT: u32 = 16;

struct NativeAdapter {
    adapter: IDXGIAdapter1,
    info: GpuDeviceInfo,
}

struct DensityPipelineReadback {
    p_linear: Option<Vec<[f32; 4]>>,
    p_denoised: Option<Vec<[f32; 4]>>,
    p_gamut_mapped: Vec<[f32; 4]>,
    final_srgb: Vec<[f32; 4]>,
}

thread_local! {
    static PRODUCTION_DENSITY_CACHE: RefCell<Option<ProductionDensityPipelineCache>> = const { RefCell::new(None) };
}

struct TimestampSupport {
    query_heap: ID3D12QueryHeap,
    readback: ID3D12Resource,
    frequency: u64,
}

struct ProductionDensityPipelineCache {
    adapter_key: String,
    config: GpuSelectionConfig,
    selected_adapter: D3d12AdapterIdentity,
    actual_adapter: D3d12AdapterIdentity,
    device: ID3D12Device,
    root_signature: ID3D12RootSignature,
    normalize_pipeline: ID3D12PipelineState,
    neutral_pipeline: ID3D12PipelineState,
    density_pipeline: ID3D12PipelineState,
    noise_pipeline: ID3D12PipelineState,
    bayer_proxy_pipeline: ID3D12PipelineState,
    display_pipeline: ID3D12PipelineState,
    render_pipeline: ID3D12PipelineState,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    command_list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    fence_value: u64,
    timestamps: Option<TimestampSupport>,
    buffers: Option<ProductionDensityBuffers>,
}

struct ProductionDensityBuffers {
    capacity_byte_len: u64,
    has_prior_output: bool,
    has_prior_density_output: bool,
    final_srgb_is_copy_source: bool,
    input_buffer: ID3D12Resource,
    density_buffer: ID3D12Resource,
    p_linear_buffer: ID3D12Resource,
    p_denoised_buffer: ID3D12Resource,
    p_gamut_mapped_buffer: ID3D12Resource,
    final_srgb_buffer: ID3D12Resource,
    p_gamut_mapped_readback: ID3D12Resource,
    final_srgb_readback: ID3D12Resource,
}

pub fn run_density_mapping_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: DensityMappingParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let constants = density_constants(input.len(), params);
    let output = unsafe {
        run_shader_on_adapter(
            &adapter.adapter,
            input,
            DENSITY_MAPPING_SHADER_SOURCE,
            &constants,
        )
    }
    .map_err(|err| format!("D3D12 smoke test failed on {}: {err}", adapter.info.name))?;
    Ok((adapter.info, output))
}

pub fn run_normalize_base_log_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: NormalizeBaseLogParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let constants = normalize_base_log_constants(input.len(), params);
    let output = unsafe {
        run_shader_on_adapter(
            &adapter.adapter,
            input,
            NORMALIZE_BASE_LOG_SHADER_SOURCE,
            &constants,
        )
    }
    .map_err(|err| {
        format!(
            "D3D12 normalize_base_log smoke test failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output))
}

pub fn run_noise_reduction_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: NoiseReductionParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let constants = noise_constants(input.len(), params);
    let output = unsafe {
        run_shader_on_adapter(
            &adapter.adapter,
            input,
            NOISE_REDUCTION_SHADER_SOURCE,
            &constants,
        )
    }
    .map_err(|err| {
        format!(
            "D3D12 noise_reduction smoke test failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output))
}

pub fn run_render_srgb_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: RenderSrgbParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let constants = render_constants(input.len(), params);
    let output = unsafe {
        run_shader_on_adapter(
            &adapter.adapter,
            input,
            RENDER_SRGB_SHADER_SOURCE,
            &constants,
        )
    }
    .map_err(|err| {
        format!(
            "D3D12 render_srgb smoke test failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output))
}

pub fn run_display_srgb_production(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    input_color_space: u32,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let adapter_identity = adapter
        .info
        .d3d12_identity()
        .ok_or_else(|| "selected D3D12 adapter has no identity".to_string())?;
    let adapter_key = d3d12_adapter_key(&adapter_identity);
    let output = unsafe {
        PRODUCTION_DENSITY_CACHE.with(|slot| {
            let mut slot = slot.borrow_mut();
            let must_rebuild = slot
                .as_ref()
                .map_or(true, |cache| cache.adapter_key != adapter_key);
            if must_rebuild {
                *slot = Some(ProductionDensityPipelineCache::new(
                    &adapter.adapter,
                    adapter_key.clone(),
                    adapter_identity.clone(),
                    config.clone(),
                )?);
            }
            let cache = slot
                .as_mut()
                .expect("production D3D12 cache was just initialized");
            cache.config = config.clone();
            cache.run_display_srgb(input, input_color_space)
        })
    }
    .map_err(|err| {
        format!(
            "D3D12 production display sRGB transform failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output))
}

pub fn run_identity_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let constants = identity_constants(input.len());
    let output = unsafe {
        run_shader_on_adapter(&adapter.adapter, input, IDENTITY_SHADER_SOURCE, &constants)
    }
    .map_err(|err| {
        format!(
            "D3D12 RGBA32Float identity smoke test failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output))
}

pub fn run_bayer_proxy_production(
    config: &GpuSelectionConfig,
    mosaic: &[u32],
    constants: &[u32],
    output_len: usize,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let adapter_identity = adapter
        .info
        .d3d12_identity()
        .ok_or_else(|| "selected D3D12 adapter has no identity".to_string())?;
    let adapter_key = d3d12_adapter_key(&adapter_identity);
    let output = unsafe {
        PRODUCTION_DENSITY_CACHE.with(|slot| {
            let mut slot = slot.borrow_mut();
            let must_rebuild = slot
                .as_ref()
                .map_or(true, |cache| cache.adapter_key != adapter_key);
            if must_rebuild {
                *slot = Some(ProductionDensityPipelineCache::new(
                    &adapter.adapter,
                    adapter_key.clone(),
                    adapter_identity.clone(),
                    config.clone(),
                )?);
            }
            let cache = slot
                .as_mut()
                .expect("production D3D12 cache was just initialized");
            cache.config = config.clone();
            cache.run_bayer_proxy(mosaic, constants, output_len)
        })
    }
    .map_err(|err| {
        format!(
            "D3D12 production Bayer proxy generation failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output))
}

pub fn run_density_noise_render_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: DensityPipelineParams,
) -> Result<
    (
        GpuDeviceInfo,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
    ),
    String,
> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let output =
        unsafe { run_density_noise_render_on_adapter(&adapter.adapter, input, params, true) }
            .map_err(|err| {
                format!(
                    "D3D12 density/noise/render pipeline failed on {}: {err}",
                    adapter.info.name
                )
            })?;
    Ok((
        adapter.info,
        output.p_linear.unwrap_or_default(),
        output.p_denoised.unwrap_or_default(),
        output.p_gamut_mapped,
        output.final_srgb,
    ))
}

pub fn run_density_noise_render_production(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: DensityPipelineParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let adapter_identity = adapter
        .info
        .d3d12_identity()
        .ok_or_else(|| "selected D3D12 adapter has no identity".to_string())?;
    let adapter_key = d3d12_adapter_key(&adapter_identity);
    let output = unsafe {
        PRODUCTION_DENSITY_CACHE.with(|slot| {
            let mut slot = slot.borrow_mut();
            let must_rebuild = slot
                .as_ref()
                .map_or(true, |cache| cache.adapter_key != adapter_key);
            if must_rebuild {
                *slot = Some(ProductionDensityPipelineCache::new(
                    &adapter.adapter,
                    adapter_key.clone(),
                    adapter_identity.clone(),
                    config.clone(),
                )?);
            }
            let cache = slot
                .as_mut()
                .expect("production D3D12 cache was just initialized");
            cache.config = config.clone();
            cache.run(input, params)
        })
    }
    .map_err(|err| {
        format!(
            "D3D12 production density/noise/render pipeline failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output.p_gamut_mapped, output.final_srgb))
}

pub fn run_full_density_pipeline_production(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: FullDensityPipelineParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let adapter_identity = adapter
        .info
        .d3d12_identity()
        .ok_or_else(|| "selected D3D12 adapter has no identity".to_string())?;
    let adapter_key = d3d12_adapter_key(&adapter_identity);
    let output = unsafe {
        PRODUCTION_DENSITY_CACHE.with(|slot| {
            let mut slot = slot.borrow_mut();
            let must_rebuild = slot
                .as_ref()
                .map_or(true, |cache| cache.adapter_key != adapter_key);
            if must_rebuild {
                *slot = Some(ProductionDensityPipelineCache::new(
                    &adapter.adapter,
                    adapter_key.clone(),
                    adapter_identity.clone(),
                    config.clone(),
                )?);
            }
            let cache = slot
                .as_mut()
                .expect("production D3D12 cache was just initialized");
            cache.config = config.clone();
            cache.run_full(input, params)
        })
    }
    .map_err(|err| {
        format!(
            "D3D12 production full density pipeline failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output.p_gamut_mapped, output.final_srgb))
}

pub fn run_neutral_density_production(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: NeutralDensityParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let adapter_identity = adapter
        .info
        .d3d12_identity()
        .ok_or_else(|| "selected D3D12 adapter has no identity".to_string())?;
    let adapter_key = d3d12_adapter_key(&adapter_identity);
    let output = unsafe {
        PRODUCTION_DENSITY_CACHE.with(|slot| {
            let mut slot = slot.borrow_mut();
            let must_rebuild = slot
                .as_ref()
                .map_or(true, |cache| cache.adapter_key != adapter_key);
            if must_rebuild {
                *slot = Some(ProductionDensityPipelineCache::new(
                    &adapter.adapter,
                    adapter_key.clone(),
                    adapter_identity.clone(),
                    config.clone(),
                )?);
            }
            let cache = slot
                .as_mut()
                .expect("production D3D12 cache was just initialized");
            cache.config = config.clone();
            cache.run_neutral(input, params)
        })
    }
    .map_err(|err| {
        format!(
            "D3D12 production neutral-density pipeline failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((adapter.info, output))
}

pub fn run_full_density_pipeline_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: FullDensityPipelineParams,
) -> Result<
    (
        GpuDeviceInfo,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
    ),
    String,
> {
    let adapter = select_native_adapter(config)
        .ok_or_else(|| "No D3D12 adapter matched the requested GPU settings.".to_string())?;
    let output = unsafe { run_full_density_pipeline_on_adapter(&adapter.adapter, input, params) }
        .map_err(|err| {
        format!(
            "D3D12 full density pipeline failed on {}: {err}",
            adapter.info.name
        )
    })?;
    Ok((
        adapter.info,
        output.0,
        output.1,
        output.2,
        output.3,
        output.4,
    ))
}

pub fn run_stress_test(options: &GpuStressTestOptions) -> Result<GpuStressTestResult, String> {
    let adapter = select_stress_adapter(options).ok_or_else(|| {
        "No D3D12 adapter matched the requested stress-test settings.".to_string()
    })?;
    let selected_identity = adapter
        .info
        .d3d12_identity()
        .ok_or_else(|| "selected D3D12 stress adapter has no identity".to_string())?;
    unsafe { run_stress_on_adapter(&adapter.adapter, selected_identity, options) }
}

fn select_stress_adapter(options: &GpuStressTestOptions) -> Option<NativeAdapter> {
    let adapters = enumerate_native_adapters();
    if let (Some(high), Some(low)) = (options.adapter_luid_high, options.adapter_luid_low) {
        return adapters
            .iter()
            .find(|adapter| {
                adapter
                    .info
                    .d3d12_identity()
                    .as_ref()
                    .is_some_and(|identity| {
                        identity.adapter_luid_high == high && identity.adapter_luid_low == low
                    })
            })
            .map(clone_native_adapter);
    }
    if let Some(name) = options.adapter_name.as_ref() {
        let needle = name.to_ascii_lowercase();
        return adapters
            .iter()
            .find(|adapter| adapter.info.name.to_ascii_lowercase().contains(&needle))
            .map(clone_native_adapter);
    }
    adapters
        .iter()
        .find(|adapter| {
            adapter.info.is_discrete || looks_like_high_performance_gpu(&adapter.info.name)
        })
        .map(clone_native_adapter)
        .or_else(|| adapters.into_iter().next())
}

unsafe fn run_stress_on_adapter(
    adapter: &IDXGIAdapter1,
    selected_identity: D3d12AdapterIdentity,
    options: &GpuStressTestOptions,
) -> Result<GpuStressTestResult, String> {
    let memory_before = query_d3d12_memory_info(adapter)
        .ok_or_else(|| "QueryVideoMemoryInfo failed".to_string())?;
    let available_before = memory_available_bytes(&memory_before);
    let requested_hold_mb = options
        .hold_mb
        .or_else(super::gpu_stress_hold_mb_from_env)
        .unwrap_or(256)
        .clamp(16, 512);
    let requested_bytes = requested_hold_mb * 1024 * 1024;
    let safe_budget_bytes = available_before / 2;
    let total_default_heap_bytes = requested_bytes.min(safe_budget_bytes).max(16 * 1024 * 1024);
    if total_default_heap_bytes > available_before.saturating_sub(64 * 1024 * 1024) {
        return Err(format!(
            "stress allocation would exceed local video memory budget: requested={} available={}",
            total_default_heap_bytes, available_before
        ));
    }

    let requested_pixels = (options.width as u64)
        .saturating_mul(options.height as u64)
        .max(1);
    let max_compute_bytes = (total_default_heap_bytes / 8)
        .clamp(16 * 1024 * 1024, total_default_heap_bytes)
        .max(size_of::<[f32; 4]>() as u64);
    let capacity_pixels = (max_compute_bytes / size_of::<[f32; 4]>() as u64).max(1);
    let pixel_count = requested_pixels.min(capacity_pixels) as usize;
    let byte_len = (pixel_count * size_of::<[f32; 4]>()) as u64;
    let hold_bytes = total_default_heap_bytes
        .saturating_sub(byte_len)
        .max(size_of::<[f32; 4]>() as u64);
    let group_count = dispatch_grid_1d(pixel_count)?.2;

    let mut device: Option<ID3D12Device> = None;
    D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device)
        .map_err(|err| err.to_string())?;
    let device = device.ok_or_else(|| "D3D12CreateDevice returned no device".to_string())?;
    let actual_identity = device_adapter_identity(&device)?;
    if !selected_identity.matches_runtime_luid(&actual_identity) {
        return Err(format!(
            "D3D12 stress device adapter mismatch: selected {} but actual {}",
            selected_identity.stable_label(),
            actual_identity.stable_label()
        ));
    }

    let shader = compile_shader(IDENTITY_SHADER_SOURCE)?;
    let root_signature = create_root_signature(&device)?;
    let pipeline = create_pipeline_state(&device, &root_signature, &shader)?;
    let input_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let output_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let hold_buffer = create_buffer(
        &device,
        hold_bytes,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let readback_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let timestamp_readback = create_buffer(
        &device,
        (2 * size_of::<u64>()) as u64,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let query_heap_desc = D3D12_QUERY_HEAP_DESC {
        Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
        Count: 2,
        NodeMask: 0,
    };
    let mut query_heap: Option<ID3D12QueryHeap> = None;
    device
        .CreateQueryHeap(&query_heap_desc, &mut query_heap)
        .map_err(|err| format!("CreateQueryHeap(timestamp): {err}"))?;
    let query_heap =
        query_heap.ok_or_else(|| "CreateQueryHeap(timestamp) returned no heap".to_string())?;

    let memory_after_alloc = query_d3d12_memory_info(adapter)
        .ok_or_else(|| "QueryVideoMemoryInfo failed".to_string())?;
    let input: Vec<[f32; 4]> = (0..pixel_count)
        .map(|idx| {
            let t = (idx as f32 % 1024.0) / 1023.0;
            [t, 1.0 - t, (t * 0.5) + 0.25, 1.0]
        })
        .collect();
    let upload_start = std::time::Instant::now();
    upload_float4_data(&input_buffer, &input)?;
    let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

    let queue_desc = D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
        Priority: D3D12_COMMAND_QUEUE_PRIORITY_NORMAL.0,
        Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
        NodeMask: 0,
    };
    let queue: ID3D12CommandQueue = device
        .CreateCommandQueue(&queue_desc)
        .map_err(|err| err.to_string())?;
    let timestamp_frequency = queue
        .GetTimestampFrequency()
        .map_err(|err| format!("GetTimestampFrequency: {err}"))?;
    let allocator: ID3D12CommandAllocator = device
        .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)
        .map_err(|err| err.to_string())?;
    let command_list: ID3D12GraphicsCommandList = device
        .CreateCommandList(
            0,
            D3D12_COMMAND_LIST_TYPE_COMPUTE,
            &allocator,
            None::<&ID3D12PipelineState>,
        )
        .map_err(|err| err.to_string())?;

    command_list.SetComputeRootSignature(&root_signature);
    command_list.SetPipelineState(&pipeline);
    let constants = identity_constants(pixel_count);
    command_list.SetComputeRoot32BitConstants(
        0,
        constants.len() as u32,
        constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, input_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, output_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(3, hold_buffer.GetGPUVirtualAddress());
    command_list.EndQuery(&query_heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
    for _ in 0..options.repeat.max(1) {
        dispatch_1d(&command_list, pixel_count)?;
    }
    command_list.EndQuery(&query_heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
    command_list.ResourceBarrier(&[transition_barrier(
        &output_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_COPY_SOURCE,
    )]);
    command_list.CopyResource(&readback_buffer, &output_buffer);
    command_list.ResolveQueryData(
        &query_heap,
        D3D12_QUERY_TYPE_TIMESTAMP,
        0,
        2,
        &timestamp_readback,
        0,
    );
    command_list.Close().map_err(|err| err.to_string())?;

    let submit_start = std::time::Instant::now();
    let base_list: ID3D12CommandList = command_list.cast().map_err(|err| err.to_string())?;
    queue.ExecuteCommandLists(&[Some(base_list)]);
    let fence: ID3D12Fence = device
        .CreateFence(
            0,
            windows::Win32::Graphics::Direct3D12::D3D12_FENCE_FLAG_NONE,
        )
        .map_err(|err| err.to_string())?;
    queue.Signal(&fence, 1).map_err(|err| err.to_string())?;
    while fence.GetCompletedValue() < 1 {
        thread::sleep(Duration::from_millis(1));
    }
    let cpu_submit_wait_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

    let timestamps = readback_u64_data(&timestamp_readback, 2)?;
    let gpu_timestamp_ms = if timestamps.len() == 2 && timestamp_frequency > 0 {
        Some(
            timestamps[1].saturating_sub(timestamps[0]) as f64 * 1000.0
                / timestamp_frequency as f64,
        )
    } else {
        None
    };

    let readback_start = std::time::Instant::now();
    let output = readback_float4_data(&readback_buffer, pixel_count)?;
    let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
    let verification_passed = verify_stress_output(&input, &output);

    if options.seconds > 0 {
        thread::sleep(Duration::from_secs(options.seconds.min(60)));
    }
    let memory_after_finish = query_d3d12_memory_info(adapter)
        .ok_or_else(|| "QueryVideoMemoryInfo failed".to_string())?;

    let result = GpuStressTestResult {
        backend: "d3d12".to_string(),
        selected_adapter: selected_identity.clone(),
        actual_adapter: actual_identity.clone(),
        adapter_match: selected_identity.matches_runtime_luid(&actual_identity),
        allocated_default_heap_bytes: byte_len + hold_bytes,
        upload_bytes: byte_len,
        readback_bytes: byte_len,
        repeat: options.repeat.max(1),
        dispatch_group_count: group_count,
        gpu_timestamp_ms,
        cpu_upload_ms,
        cpu_submit_wait_ms,
        cpu_readback_ms,
        memory_budget_before_bytes: memory_before.Budget as u64,
        memory_current_before_bytes: memory_before.CurrentUsage as u64,
        memory_available_before_bytes: memory_available_bytes(&memory_before),
        memory_budget_after_alloc_bytes: memory_after_alloc.Budget as u64,
        memory_current_after_alloc_bytes: memory_after_alloc.CurrentUsage as u64,
        memory_available_after_alloc_bytes: memory_available_bytes(&memory_after_alloc),
        memory_budget_after_finish_bytes: memory_after_finish.Budget as u64,
        memory_current_after_finish_bytes: memory_after_finish.CurrentUsage as u64,
        memory_available_after_finish_bytes: memory_available_bytes(&memory_after_finish),
        verification_passed,
        fallback_entered: false,
    };
    record_gpu_trace(GpuTraceRecord {
        function_name: "run_gpu_stress_test".to_string(),
        shader_name: "identity_stress".to_string(),
        selected_adapter: Some(selected_identity),
        actual_adapter: Some(actual_identity),
        input_width: Some(options.width),
        input_height: Some(options.height),
        input_channels: Some(4),
        input_format: "RGBA32Float StructuredBuffer<float4>".to_string(),
        upload_bytes: byte_len,
        default_heap_bytes: byte_len + hold_bytes,
        readback_bytes: byte_len,
        queue_type: "compute".to_string(),
        dispatch_group_count: group_count,
        cpu_upload_ms: Some(cpu_upload_ms),
        cpu_submit_wait_ms: Some(cpu_submit_wait_ms),
        gpu_timestamp_ms,
        cpu_readback_ms: Some(cpu_readback_ms),
        memory_budget_before_bytes: Some(memory_before.Budget as u64),
        memory_current_before_bytes: Some(memory_before.CurrentUsage as u64),
        memory_available_before_bytes: Some(memory_available_bytes(&memory_before)),
        memory_budget_after_bytes: Some(memory_after_finish.Budget as u64),
        memory_current_after_bytes: Some(memory_after_finish.CurrentUsage as u64),
        memory_available_after_bytes: Some(memory_available_bytes(&memory_after_finish)),
        fallback_entered: false,
        fallback_reason: None,
        ..GpuTraceRecord::default()
    });
    Ok(result)
}

impl ProductionDensityPipelineCache {
    unsafe fn new(
        adapter: &IDXGIAdapter1,
        adapter_key: String,
        selected_adapter: D3d12AdapterIdentity,
        config: GpuSelectionConfig,
    ) -> Result<Self, String> {
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device)
            .map_err(|err| err.to_string())?;
        let device = device.ok_or_else(|| "D3D12CreateDevice returned no device".to_string())?;
        let actual_adapter = device_adapter_identity(&device)?;
        if !selected_adapter.matches_runtime_luid(&actual_adapter) {
            return Err(format!(
                "D3D12 device adapter mismatch: selected {} but D3D12CreateDevice produced {}",
                selected_adapter.stable_label(),
                actual_adapter.stable_label()
            ));
        }

        let root_signature = create_root_signature(&device)?;
        let normalize_shader = compile_shader(NORMALIZE_BASE_LOG_SHADER_SOURCE)?;
        let neutral_shader = compile_shader(NEUTRAL_DENSITY_SHADER_SOURCE)?;
        let density_shader = compile_shader(DENSITY_MAPPING_SHADER_SOURCE)?;
        let noise_shader = compile_shader(NOISE_REDUCTION_SHADER_SOURCE)?;
        let bayer_proxy_shader = compile_shader(BAYER_PROXY_SHADER_SOURCE)?;
        let display_shader = compile_shader(DISPLAY_SRGB_SHADER_SOURCE)?;
        let render_shader = compile_shader(RENDER_LINEAR_SRGB_SHADER_SOURCE)?;
        let normalize_pipeline =
            create_pipeline_state(&device, &root_signature, &normalize_shader)?;
        let neutral_pipeline = create_pipeline_state(&device, &root_signature, &neutral_shader)?;
        let density_pipeline = create_pipeline_state(&device, &root_signature, &density_shader)?;
        let noise_pipeline = create_pipeline_state(&device, &root_signature, &noise_shader)?;
        let bayer_proxy_pipeline =
            create_pipeline_state(&device, &root_signature, &bayer_proxy_shader)?;
        let display_pipeline = create_pipeline_state(&device, &root_signature, &display_shader)?;
        let render_pipeline = create_pipeline_state(&device, &root_signature, &render_shader)?;

        let queue_desc = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
            Priority: D3D12_COMMAND_QUEUE_PRIORITY_NORMAL.0,
            Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
            NodeMask: 0,
        };
        let queue: ID3D12CommandQueue = device
            .CreateCommandQueue(&queue_desc)
            .map_err(|err| err.to_string())?;
        let allocator: ID3D12CommandAllocator = device
            .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)
            .map_err(|err| err.to_string())?;
        let command_list: ID3D12GraphicsCommandList = device
            .CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_COMPUTE,
                &allocator,
                None::<&ID3D12PipelineState>,
            )
            .map_err(|err| err.to_string())?;
        command_list.Close().map_err(|err| err.to_string())?;
        let fence: ID3D12Fence = device
            .CreateFence(
                0,
                windows::Win32::Graphics::Direct3D12::D3D12_FENCE_FLAG_NONE,
            )
            .map_err(|err| err.to_string())?;
        let timestamps = create_timestamp_support(&device, &queue).ok();
        let mut trace = GpuTraceRecord {
            function_name: "ProductionDensityPipelineCache::new".to_string(),
            shader_name: "d3d12_context".to_string(),
            selected_adapter: Some(selected_adapter.clone()),
            actual_adapter: Some(actual_adapter.clone()),
            queue_type: "compute".to_string(),
            ..GpuTraceRecord::default()
        };
        populate_trace_config(&mut trace, &config, GpuApiBackend::D3d12);
        record_gpu_trace(trace);

        Ok(Self {
            adapter_key,
            config,
            selected_adapter: selected_adapter.clone(),
            actual_adapter: actual_adapter.clone(),
            device,
            root_signature,
            normalize_pipeline,
            neutral_pipeline,
            density_pipeline,
            noise_pipeline,
            bayer_proxy_pipeline,
            display_pipeline,
            render_pipeline,
            queue,
            allocator,
            command_list,
            fence,
            fence_value: 0,
            timestamps,
            buffers: None,
        })
    }

    unsafe fn run(
        &mut self,
        input: &[[f32; 4]],
        params: DensityPipelineParams,
    ) -> Result<DensityPipelineReadback, String> {
        if input.is_empty() {
            return Ok(DensityPipelineReadback {
                p_linear: None,
                p_denoised: None,
                p_gamut_mapped: Vec::new(),
                final_srgb: Vec::new(),
            });
        }

        let byte_len = std::mem::size_of_val(input) as u64;
        self.ensure_buffers(byte_len)?;
        let buffers = self
            .buffers
            .as_ref()
            .expect("production D3D12 buffers were just initialized");

        let memory_before = self.query_local_memory_info();
        let upload_start = Instant::now();
        upload_float4_data(&buffers.input_buffer, input)?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        self.allocator.Reset().map_err(|err| err.to_string())?;
        self.command_list
            .Reset(&self.allocator, None::<&ID3D12PipelineState>)
            .map_err(|err| err.to_string())?;
        self.command_list
            .SetComputeRootSignature(&self.root_signature);

        if buffers.has_prior_output || buffers.final_srgb_is_copy_source {
            let mut reset_barriers = Vec::with_capacity(4);
            if buffers.has_prior_output {
                reset_barriers.extend([
                    transition_barrier(
                        &buffers.p_linear_buffer,
                        D3D12_RESOURCE_STATE_GENERIC_READ,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    ),
                    transition_barrier(
                        &buffers.p_denoised_buffer,
                        D3D12_RESOURCE_STATE_GENERIC_READ,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    ),
                    transition_barrier(
                        &buffers.p_gamut_mapped_buffer,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    ),
                ]);
            }
            if buffers.final_srgb_is_copy_source {
                reset_barriers.push(transition_barrier(
                    &buffers.final_srgb_buffer,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ));
            }
            self.command_list.ResourceBarrier(&reset_barriers);
        }

        let group_count = dispatch_grid_1d(input.len())?.2;

        let density_constants = density_constants(input.len(), params.density);
        self.command_list.SetPipelineState(&self.density_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            density_constants.len() as u32,
            density_constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.input_buffer.GetGPUVirtualAddress());
        self.command_list
            .SetComputeRootUnorderedAccessView(2, buffers.p_linear_buffer.GetGPUVirtualAddress());
        self.begin_timestamp();
        dispatch_1d(&self.command_list, input.len())?;
        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.p_linear_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )]);

        let noise_constants = noise_constants(input.len(), params.noise);
        self.command_list.SetPipelineState(&self.noise_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            noise_constants.len() as u32,
            noise_constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.p_linear_buffer.GetGPUVirtualAddress());
        self.command_list
            .SetComputeRootUnorderedAccessView(2, buffers.p_denoised_buffer.GetGPUVirtualAddress());
        dispatch_1d(&self.command_list, input.len())?;
        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.p_denoised_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )]);

        let render_constants = render_constants(input.len(), params.render);
        self.command_list.SetPipelineState(&self.render_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            render_constants.len() as u32,
            render_constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.p_denoised_buffer.GetGPUVirtualAddress());
        self.command_list.SetComputeRootUnorderedAccessView(
            2,
            buffers.p_gamut_mapped_buffer.GetGPUVirtualAddress(),
        );
        self.command_list
            .SetComputeRootUnorderedAccessView(3, buffers.final_srgb_buffer.GetGPUVirtualAddress());
        dispatch_1d(&self.command_list, input.len())?;

        let output_barriers = [
            transition_barrier(
                &buffers.p_gamut_mapped_buffer,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            ),
            transition_barrier(
                &buffers.final_srgb_buffer,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            ),
        ];
        self.command_list.ResourceBarrier(&output_barriers);
        self.command_list.CopyResource(
            &buffers.p_gamut_mapped_readback,
            &buffers.p_gamut_mapped_buffer,
        );
        self.command_list
            .CopyResource(&buffers.final_srgb_readback, &buffers.final_srgb_buffer);
        self.end_timestamp_and_resolve();
        self.command_list.Close().map_err(|err| err.to_string())?;

        let submit_start = Instant::now();
        let base_list: ID3D12CommandList =
            self.command_list.cast().map_err(|err| err.to_string())?;
        self.queue.ExecuteCommandLists(&[Some(base_list)]);
        self.fence_value = self.fence_value.saturating_add(1);
        self.queue
            .Signal(&self.fence, self.fence_value)
            .map_err(|err| err.to_string())?;
        while self.fence.GetCompletedValue() < self.fence_value {
            thread::sleep(Duration::from_millis(1));
        }
        let cpu_submit_wait_ms = submit_start.elapsed().as_secs_f64() * 1000.0;
        let gpu_timestamp_ms = self.read_timestamp_ms();

        let readback_start = Instant::now();
        let output = DensityPipelineReadback {
            p_linear: None,
            p_denoised: None,
            p_gamut_mapped: readback_float4_data(&buffers.p_gamut_mapped_readback, input.len())?,
            final_srgb: readback_float4_data(&buffers.final_srgb_readback, input.len())?,
        };
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = self.query_local_memory_info();
        let buffers = self
            .buffers
            .as_mut()
            .expect("production D3D12 buffers were just used");
        buffers.has_prior_output = true;
        buffers.final_srgb_is_copy_source = true;
        self.record_trace(
            "run_density_noise_render_production",
            "density_mapping+noise_reduction+render_linear_srgb",
            input.len(),
            byte_len,
            byte_len * 5,
            byte_len * 2,
            group_count,
            Some(cpu_upload_ms),
            Some(cpu_submit_wait_ms),
            gpu_timestamp_ms,
            Some(cpu_readback_ms),
            memory_before,
            memory_after,
        );
        Ok(output)
    }

    unsafe fn run_display_srgb(
        &mut self,
        input: &[[f32; 4]],
        input_color_space: u32,
    ) -> Result<Vec<[f32; 4]>, String> {
        if input.is_empty() {
            return Ok(Vec::new());
        }

        let byte_len = std::mem::size_of_val(input) as u64;
        self.ensure_buffers(byte_len)?;
        let buffers = self
            .buffers
            .as_ref()
            .expect("production D3D12 buffers were just initialized");
        let final_srgb_is_copy_source = buffers.final_srgb_is_copy_source;

        let memory_before = self.query_local_memory_info();
        let upload_start = Instant::now();
        upload_float4_data(&buffers.input_buffer, input)?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        self.allocator.Reset().map_err(|err| err.to_string())?;
        self.command_list
            .Reset(&self.allocator, None::<&ID3D12PipelineState>)
            .map_err(|err| err.to_string())?;
        self.command_list
            .SetComputeRootSignature(&self.root_signature);

        if final_srgb_is_copy_source {
            self.command_list.ResourceBarrier(&[transition_barrier(
                &buffers.final_srgb_buffer,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            )]);
        }

        let group_count = dispatch_grid_1d(input.len())?.2;
        let display_constants = display_srgb_constants(input.len(), input_color_space);
        self.command_list.SetPipelineState(&self.display_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            display_constants.len() as u32,
            display_constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.input_buffer.GetGPUVirtualAddress());
        self.command_list
            .SetComputeRootUnorderedAccessView(2, buffers.final_srgb_buffer.GetGPUVirtualAddress());
        self.begin_timestamp();
        dispatch_1d(&self.command_list, input.len())?;

        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.final_srgb_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        self.command_list
            .CopyResource(&buffers.final_srgb_readback, &buffers.final_srgb_buffer);
        self.end_timestamp_and_resolve();
        self.command_list.Close().map_err(|err| err.to_string())?;

        let submit_start = Instant::now();
        let base_list: ID3D12CommandList =
            self.command_list.cast().map_err(|err| err.to_string())?;
        self.queue.ExecuteCommandLists(&[Some(base_list)]);
        self.fence_value = self.fence_value.saturating_add(1);
        self.queue
            .Signal(&self.fence, self.fence_value)
            .map_err(|err| err.to_string())?;
        while self.fence.GetCompletedValue() < self.fence_value {
            thread::sleep(Duration::from_millis(1));
        }
        let cpu_submit_wait_ms = submit_start.elapsed().as_secs_f64() * 1000.0;
        let gpu_timestamp_ms = self.read_timestamp_ms();

        let readback_start = Instant::now();
        let output = readback_float4_data(&buffers.final_srgb_readback, input.len())?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = self.query_local_memory_info();
        self.buffers
            .as_mut()
            .expect("production D3D12 buffers were just used")
            .final_srgb_is_copy_source = true;
        self.record_trace(
            "run_display_srgb_production",
            "display_srgb",
            input.len(),
            byte_len,
            byte_len,
            byte_len,
            group_count,
            Some(cpu_upload_ms),
            Some(cpu_submit_wait_ms),
            gpu_timestamp_ms,
            Some(cpu_readback_ms),
            memory_before,
            memory_after,
        );
        Ok(output)
    }

    unsafe fn run_bayer_proxy(
        &mut self,
        mosaic: &[u32],
        constants: &[u32],
        output_len: usize,
    ) -> Result<Vec<[f32; 4]>, String> {
        if mosaic.is_empty() || output_len == 0 {
            return Ok(Vec::new());
        }
        if constants.len() > ROOT_CONSTANT_COUNT as usize {
            return Err(format!(
                "Bayer proxy constants exceed root signature limit: {} > {}",
                constants.len(),
                ROOT_CONSTANT_COUNT
            ));
        }

        let input_byte_len = std::mem::size_of_val(mosaic) as u64;
        let output_byte_len = (output_len * size_of::<[f32; 4]>()) as u64;
        self.ensure_buffers(input_byte_len.max(output_byte_len))?;
        let buffers = self
            .buffers
            .as_ref()
            .expect("production D3D12 buffers were just initialized");
        let final_srgb_is_copy_source = buffers.final_srgb_is_copy_source;

        let memory_before = self.query_local_memory_info();
        let upload_start = Instant::now();
        upload_u32_data(&buffers.input_buffer, mosaic)
            .map_err(|err| format!("upload Bayer mosaic: {err}"))?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        self.allocator
            .Reset()
            .map_err(|err| format!("reset Bayer proxy command allocator: {err}"))?;
        self.command_list
            .Reset(&self.allocator, None::<&ID3D12PipelineState>)
            .map_err(|err| format!("reset Bayer proxy command list: {err}"))?;
        self.command_list
            .SetComputeRootSignature(&self.root_signature);

        if final_srgb_is_copy_source {
            self.command_list.ResourceBarrier(&[transition_barrier(
                &buffers.final_srgb_buffer,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            )]);
        }

        let group_count = dispatch_grid_1d(output_len)?.2;
        self.command_list
            .SetPipelineState(&self.bayer_proxy_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            constants.len() as u32,
            constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.input_buffer.GetGPUVirtualAddress());
        self.command_list
            .SetComputeRootUnorderedAccessView(2, buffers.final_srgb_buffer.GetGPUVirtualAddress());
        self.begin_timestamp();
        dispatch_1d(&self.command_list, output_len)?;

        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.final_srgb_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        self.command_list
            .CopyResource(&buffers.final_srgb_readback, &buffers.final_srgb_buffer);
        self.end_timestamp_and_resolve();
        self.command_list
            .Close()
            .map_err(|err| format!("close Bayer proxy command list: {err}"))?;

        let submit_start = Instant::now();
        let base_list: ID3D12CommandList = self
            .command_list
            .cast()
            .map_err(|err| format!("cast Bayer proxy command list: {err}"))?;
        self.queue.ExecuteCommandLists(&[Some(base_list)]);
        self.fence_value = self.fence_value.saturating_add(1);
        self.queue
            .Signal(&self.fence, self.fence_value)
            .map_err(|err| format!("signal Bayer proxy fence: {err}"))?;
        while self.fence.GetCompletedValue() < self.fence_value {
            thread::sleep(Duration::from_millis(1));
        }
        let cpu_submit_wait_ms = submit_start.elapsed().as_secs_f64() * 1000.0;
        let gpu_timestamp_ms = self.read_timestamp_ms();

        let readback_start = Instant::now();
        let output = readback_float4_data(&buffers.final_srgb_readback, output_len)
            .map_err(|err| format!("read back Bayer proxy: {err}"))?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = self.query_local_memory_info();
        self.buffers
            .as_mut()
            .expect("production D3D12 buffers were just used")
            .final_srgb_is_copy_source = true;
        self.record_trace(
            "run_bayer_proxy_production",
            "bayer_proxy",
            output_len,
            input_byte_len,
            output_byte_len,
            output_byte_len,
            group_count,
            Some(cpu_upload_ms),
            Some(cpu_submit_wait_ms),
            gpu_timestamp_ms,
            Some(cpu_readback_ms),
            memory_before,
            memory_after,
        );
        Ok(output)
    }

    unsafe fn run_neutral(
        &mut self,
        input: &[[f32; 4]],
        params: NeutralDensityParams,
    ) -> Result<Vec<[f32; 4]>, String> {
        if input.is_empty() {
            return Ok(Vec::new());
        }

        let byte_len = std::mem::size_of_val(input) as u64;
        self.ensure_buffers(byte_len)?;
        let buffers = self
            .buffers
            .as_ref()
            .expect("production D3D12 buffers were just initialized");

        let memory_before = self.query_local_memory_info();
        let upload_start = Instant::now();
        upload_float4_data(&buffers.input_buffer, input)?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        self.allocator.Reset().map_err(|err| err.to_string())?;
        self.command_list
            .Reset(&self.allocator, None::<&ID3D12PipelineState>)
            .map_err(|err| err.to_string())?;
        self.command_list
            .SetComputeRootSignature(&self.root_signature);

        let mut reset_barriers = Vec::with_capacity(5);
        if buffers.has_prior_density_output {
            reset_barriers.push(transition_barrier(
                &buffers.density_buffer,
                D3D12_RESOURCE_STATE_GENERIC_READ,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            ));
        }
        if buffers.has_prior_output {
            reset_barriers.extend([
                transition_barrier(
                    &buffers.p_linear_buffer,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
                transition_barrier(
                    &buffers.p_denoised_buffer,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
                transition_barrier(
                    &buffers.p_gamut_mapped_buffer,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
            ]);
        }
        if buffers.final_srgb_is_copy_source {
            reset_barriers.push(transition_barrier(
                &buffers.final_srgb_buffer,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            ));
        }
        if !reset_barriers.is_empty() {
            self.command_list.ResourceBarrier(&reset_barriers);
        }

        let constants = neutral_density_constants(input.len(), params);
        self.command_list.SetPipelineState(&self.neutral_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            constants.len() as u32,
            constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.input_buffer.GetGPUVirtualAddress());
        self.command_list.SetComputeRootUnorderedAccessView(
            2,
            buffers.p_gamut_mapped_buffer.GetGPUVirtualAddress(),
        );
        self.command_list
            .SetComputeRootUnorderedAccessView(3, buffers.final_srgb_buffer.GetGPUVirtualAddress());
        let group_count = dispatch_grid_1d(input.len())?.2;
        self.begin_timestamp();
        dispatch_1d(&self.command_list, input.len())?;

        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.p_gamut_mapped_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        self.command_list.CopyResource(
            &buffers.p_gamut_mapped_readback,
            &buffers.p_gamut_mapped_buffer,
        );
        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.p_gamut_mapped_buffer,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )]);
        self.end_timestamp_and_resolve();
        self.command_list.Close().map_err(|err| err.to_string())?;

        let submit_start = Instant::now();
        let base_list: ID3D12CommandList =
            self.command_list.cast().map_err(|err| err.to_string())?;
        self.queue.ExecuteCommandLists(&[Some(base_list)]);
        self.fence_value = self.fence_value.saturating_add(1);
        self.queue
            .Signal(&self.fence, self.fence_value)
            .map_err(|err| err.to_string())?;
        while self.fence.GetCompletedValue() < self.fence_value {
            thread::sleep(Duration::from_millis(1));
        }
        let cpu_submit_wait_ms = submit_start.elapsed().as_secs_f64() * 1000.0;
        let gpu_timestamp_ms = self.read_timestamp_ms();

        let readback_start = Instant::now();
        let output = readback_float4_data(&buffers.p_gamut_mapped_readback, input.len())?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = self.query_local_memory_info();
        let buffers = self
            .buffers
            .as_mut()
            .expect("production D3D12 buffers were just used");
        buffers.has_prior_density_output = false;
        buffers.has_prior_output = false;
        buffers.final_srgb_is_copy_source = false;
        self.record_trace(
            "run_neutral_density_production",
            "neutral_density",
            input.len(),
            byte_len,
            byte_len,
            byte_len,
            group_count,
            Some(cpu_upload_ms),
            Some(cpu_submit_wait_ms),
            gpu_timestamp_ms,
            Some(cpu_readback_ms),
            memory_before,
            memory_after,
        );
        Ok(output)
    }

    unsafe fn run_full(
        &mut self,
        input: &[[f32; 4]],
        params: FullDensityPipelineParams,
    ) -> Result<DensityPipelineReadback, String> {
        if input.is_empty() {
            return Ok(DensityPipelineReadback {
                p_linear: None,
                p_denoised: None,
                p_gamut_mapped: Vec::new(),
                final_srgb: Vec::new(),
            });
        }

        let byte_len = std::mem::size_of_val(input) as u64;
        self.ensure_buffers(byte_len)?;
        let buffers = self
            .buffers
            .as_ref()
            .expect("production D3D12 buffers were just initialized");

        let memory_before = self.query_local_memory_info();
        let upload_start = Instant::now();
        upload_float4_data(&buffers.input_buffer, input)?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        self.allocator.Reset().map_err(|err| err.to_string())?;
        self.command_list
            .Reset(&self.allocator, None::<&ID3D12PipelineState>)
            .map_err(|err| err.to_string())?;
        self.command_list
            .SetComputeRootSignature(&self.root_signature);

        let mut reset_barriers = Vec::with_capacity(5);
        if buffers.has_prior_density_output {
            reset_barriers.push(transition_barrier(
                &buffers.density_buffer,
                D3D12_RESOURCE_STATE_GENERIC_READ,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            ));
        }
        if buffers.has_prior_output {
            reset_barriers.extend([
                transition_barrier(
                    &buffers.p_linear_buffer,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
                transition_barrier(
                    &buffers.p_denoised_buffer,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
                transition_barrier(
                    &buffers.p_gamut_mapped_buffer,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                ),
            ]);
        }
        if buffers.final_srgb_is_copy_source {
            reset_barriers.push(transition_barrier(
                &buffers.final_srgb_buffer,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            ));
        }
        if !reset_barriers.is_empty() {
            self.command_list.ResourceBarrier(&reset_barriers);
        }

        let group_count = dispatch_grid_1d(input.len())?.2;

        let normalize_constants = normalize_base_log_constants(input.len(), params.normalize);
        self.command_list.SetPipelineState(&self.normalize_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            normalize_constants.len() as u32,
            normalize_constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.input_buffer.GetGPUVirtualAddress());
        self.command_list
            .SetComputeRootUnorderedAccessView(2, buffers.density_buffer.GetGPUVirtualAddress());
        self.begin_timestamp();
        dispatch_1d(&self.command_list, input.len())?;
        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.density_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )]);

        let density_constants = density_constants(input.len(), params.density);
        self.command_list.SetPipelineState(&self.density_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            density_constants.len() as u32,
            density_constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.density_buffer.GetGPUVirtualAddress());
        self.command_list
            .SetComputeRootUnorderedAccessView(2, buffers.p_linear_buffer.GetGPUVirtualAddress());
        dispatch_1d(&self.command_list, input.len())?;
        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.p_linear_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )]);

        let noise_constants = noise_constants(input.len(), params.noise);
        self.command_list.SetPipelineState(&self.noise_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            noise_constants.len() as u32,
            noise_constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.p_linear_buffer.GetGPUVirtualAddress());
        self.command_list
            .SetComputeRootUnorderedAccessView(2, buffers.p_denoised_buffer.GetGPUVirtualAddress());
        dispatch_1d(&self.command_list, input.len())?;
        self.command_list.ResourceBarrier(&[transition_barrier(
            &buffers.p_denoised_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )]);

        let render_constants = render_constants(input.len(), params.render);
        self.command_list.SetPipelineState(&self.render_pipeline);
        self.command_list.SetComputeRoot32BitConstants(
            0,
            render_constants.len() as u32,
            render_constants.as_ptr() as _,
            0,
        );
        self.command_list
            .SetComputeRootShaderResourceView(1, buffers.p_denoised_buffer.GetGPUVirtualAddress());
        self.command_list.SetComputeRootUnorderedAccessView(
            2,
            buffers.p_gamut_mapped_buffer.GetGPUVirtualAddress(),
        );
        self.command_list
            .SetComputeRootUnorderedAccessView(3, buffers.final_srgb_buffer.GetGPUVirtualAddress());
        dispatch_1d(&self.command_list, input.len())?;

        let output_barriers = [
            transition_barrier(
                &buffers.p_gamut_mapped_buffer,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            ),
            transition_barrier(
                &buffers.final_srgb_buffer,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            ),
        ];
        self.command_list.ResourceBarrier(&output_barriers);
        self.command_list.CopyResource(
            &buffers.p_gamut_mapped_readback,
            &buffers.p_gamut_mapped_buffer,
        );
        self.command_list
            .CopyResource(&buffers.final_srgb_readback, &buffers.final_srgb_buffer);
        self.end_timestamp_and_resolve();
        self.command_list.Close().map_err(|err| err.to_string())?;

        let submit_start = Instant::now();
        let base_list: ID3D12CommandList =
            self.command_list.cast().map_err(|err| err.to_string())?;
        self.queue.ExecuteCommandLists(&[Some(base_list)]);
        self.fence_value = self.fence_value.saturating_add(1);
        self.queue
            .Signal(&self.fence, self.fence_value)
            .map_err(|err| err.to_string())?;
        while self.fence.GetCompletedValue() < self.fence_value {
            thread::sleep(Duration::from_millis(1));
        }
        let cpu_submit_wait_ms = submit_start.elapsed().as_secs_f64() * 1000.0;
        let gpu_timestamp_ms = self.read_timestamp_ms();

        let readback_start = Instant::now();
        let output = DensityPipelineReadback {
            p_linear: None,
            p_denoised: None,
            p_gamut_mapped: readback_float4_data(&buffers.p_gamut_mapped_readback, input.len())?,
            final_srgb: readback_float4_data(&buffers.final_srgb_readback, input.len())?,
        };
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = self.query_local_memory_info();
        let buffers = self
            .buffers
            .as_mut()
            .expect("production D3D12 buffers were just used");
        buffers.has_prior_density_output = true;
        buffers.has_prior_output = true;
        buffers.final_srgb_is_copy_source = true;
        self.record_trace(
            "run_full_density_pipeline_production",
            "normalize_base_log+density_mapping+noise_reduction+render_linear_srgb",
            input.len(),
            byte_len,
            byte_len * 6,
            byte_len * 2,
            group_count,
            Some(cpu_upload_ms),
            Some(cpu_submit_wait_ms),
            gpu_timestamp_ms,
            Some(cpu_readback_ms),
            memory_before,
            memory_after,
        );
        Ok(output)
    }

    fn query_local_memory_info(
        &self,
    ) -> Option<windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO> {
        query_d3d12_memory_info_by_identity(&self.actual_adapter)
    }

    unsafe fn begin_timestamp(&self) {
        if let Some(timestamps) = &self.timestamps {
            self.command_list
                .EndQuery(&timestamps.query_heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
        }
    }

    unsafe fn end_timestamp_and_resolve(&self) {
        if let Some(timestamps) = &self.timestamps {
            self.command_list
                .EndQuery(&timestamps.query_heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            self.command_list.ResolveQueryData(
                &timestamps.query_heap,
                D3D12_QUERY_TYPE_TIMESTAMP,
                0,
                2,
                &timestamps.readback,
                0,
            );
        }
    }

    unsafe fn read_timestamp_ms(&self) -> Option<f64> {
        let timestamps = self.timestamps.as_ref()?;
        let values = readback_u64_data(&timestamps.readback, 2).ok()?;
        if values.len() == 2 && timestamps.frequency > 0 {
            Some(values[1].saturating_sub(values[0]) as f64 * 1000.0 / timestamps.frequency as f64)
        } else {
            None
        }
    }

    fn record_trace(
        &self,
        function_name: &str,
        shader_name: &str,
        pixel_count: usize,
        upload_bytes: u64,
        default_heap_bytes: u64,
        readback_bytes: u64,
        dispatch_group_count: u32,
        cpu_upload_ms: Option<f64>,
        cpu_submit_wait_ms: Option<f64>,
        gpu_timestamp_ms: Option<f64>,
        cpu_readback_ms: Option<f64>,
        memory_before: Option<windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO>,
        memory_after: Option<windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO>,
    ) {
        let mut trace = GpuTraceRecord {
            function_name: function_name.to_string(),
            shader_name: shader_name.to_string(),
            selected_adapter: Some(self.selected_adapter.clone()),
            actual_adapter: Some(self.actual_adapter.clone()),
            input_width: Some(pixel_count as u32),
            input_height: Some(1),
            input_channels: Some(4),
            input_format: "RGBA32Float StructuredBuffer<float4>".to_string(),
            upload_bytes,
            default_heap_bytes,
            readback_bytes,
            queue_type: "compute".to_string(),
            dispatch_group_count,
            cpu_upload_ms,
            cpu_submit_wait_ms,
            gpu_timestamp_ms,
            cpu_readback_ms,
            memory_budget_before_bytes: memory_before.as_ref().map(|info| info.Budget as u64),
            memory_current_before_bytes: memory_before
                .as_ref()
                .map(|info| info.CurrentUsage as u64),
            memory_available_before_bytes: memory_before.as_ref().map(memory_available_bytes),
            memory_budget_after_bytes: memory_after.as_ref().map(|info| info.Budget as u64),
            memory_current_after_bytes: memory_after.as_ref().map(|info| info.CurrentUsage as u64),
            memory_available_after_bytes: memory_after.as_ref().map(memory_available_bytes),
            fallback_entered: false,
            ..GpuTraceRecord::default()
        };
        populate_trace_config(&mut trace, &self.config, GpuApiBackend::D3d12);
        record_gpu_trace(trace);
    }

    unsafe fn ensure_buffers(&mut self, byte_len: u64) -> Result<(), String> {
        if self
            .buffers
            .as_ref()
            .is_some_and(|buffers| buffers.capacity_byte_len >= byte_len)
        {
            return Ok(());
        }

        self.buffers = Some(ProductionDensityBuffers {
            capacity_byte_len: byte_len,
            has_prior_output: false,
            has_prior_density_output: false,
            final_srgb_is_copy_source: false,
            input_buffer: create_buffer(
                &self.device,
                byte_len,
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
                D3D12_RESOURCE_FLAG_NONE,
            )?,
            density_buffer: create_buffer(
                &self.device,
                byte_len,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )?,
            p_linear_buffer: create_buffer(
                &self.device,
                byte_len,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )?,
            p_denoised_buffer: create_buffer(
                &self.device,
                byte_len,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )?,
            p_gamut_mapped_buffer: create_buffer(
                &self.device,
                byte_len,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )?,
            final_srgb_buffer: create_buffer(
                &self.device,
                byte_len,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )?,
            p_gamut_mapped_readback: create_buffer(
                &self.device,
                byte_len,
                D3D12_HEAP_TYPE_READBACK,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_FLAG_NONE,
            )?,
            final_srgb_readback: create_buffer(
                &self.device,
                byte_len,
                D3D12_HEAP_TYPE_READBACK,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_FLAG_NONE,
            )?,
        });
        Ok(())
    }
}

fn density_constants(len: usize, params: DensityMappingParams) -> Vec<u32> {
    vec![
        len as u32,
        params.black[0].to_bits(),
        params.black[1].to_bits(),
        params.black[2].to_bits(),
        params.white[0].to_bits(),
        params.white[1].to_bits(),
        params.white[2].to_bits(),
        params.epsilon.to_bits(),
    ]
}

fn normalize_base_log_constants(len: usize, params: NormalizeBaseLogParams) -> Vec<u32> {
    vec![
        len as u32,
        params.black[0].to_bits(),
        params.black[1].to_bits(),
        params.black[2].to_bits(),
        params.base[0].to_bits(),
        params.base[1].to_bits(),
        params.base[2].to_bits(),
        params.density_gains[0].to_bits(),
        params.density_gains[1].to_bits(),
        params.density_gains[2].to_bits(),
        params.chroma_density_gain.to_bits(),
        params.epsilon.to_bits(),
    ]
}

fn neutral_density_constants(len: usize, params: NeutralDensityParams) -> Vec<u32> {
    vec![
        len as u32,
        params.base[0].to_bits(),
        params.base[1].to_bits(),
        params.base[2].to_bits(),
        params.black[0].to_bits(),
        params.black[1].to_bits(),
        params.black[2].to_bits(),
        params.white[0].to_bits(),
        params.white[1].to_bits(),
        params.white[2].to_bits(),
        params.gains[0].to_bits(),
        params.gains[1].to_bits(),
        params.gains[2].to_bits(),
        params.soft_shoulder.to_bits(),
        params.epsilon.to_bits(),
        0,
    ]
}

fn display_srgb_constants(len: usize, input_color_space: u32) -> Vec<u32> {
    vec![len as u32, input_color_space, 0, 0, 0, 0, 0, 0]
}

fn identity_constants(len: usize) -> Vec<u32> {
    vec![len as u32, 0, 0, 0, 0, 0, 0, 0]
}

fn noise_constants(len: usize, params: NoiseReductionParams) -> Vec<u32> {
    vec![
        len as u32,
        params.width,
        params.height,
        params.radius,
        params.luma_strength.to_bits(),
        params.chroma_strength.to_bits(),
        params.spatial_sigma.to_bits(),
        params.range_sigma.to_bits(),
        params.edge_protection.to_bits(),
        params.epsilon.to_bits(),
        0,
        0,
    ]
}

fn render_constants(len: usize, params: RenderSrgbParams) -> Vec<u32> {
    vec![
        len as u32,
        params.tone_curve_mode,
        params.gamut_mode,
        params.render_contrast.to_bits(),
        params.render_saturation.to_bits(),
        params.epsilon.to_bits(),
        0,
        0,
    ]
}

fn select_native_adapter(config: &GpuSelectionConfig) -> Option<NativeAdapter> {
    let adapters = enumerate_native_adapters();
    if let Some(identity) = config.selected_d3d12_identity.as_ref() {
        if let Some(adapter) = adapters
            .iter()
            .find(|adapter| {
                adapter
                    .info
                    .d3d12_identity()
                    .as_ref()
                    .is_some_and(|candidate| candidate.matches_runtime_luid(identity))
            })
            .map(clone_native_adapter)
        {
            return Some(adapter);
        }
        if let Some(adapter) = adapters
            .iter()
            .find(|adapter| {
                adapter
                    .info
                    .d3d12_identity()
                    .as_ref()
                    .is_some_and(|candidate| candidate.matches_stable_identity(identity))
            })
            .map(clone_native_adapter)
        {
            return Some(adapter);
        }
    }
    if let Some(index) = config.gpu_index {
        return adapters
            .into_iter()
            .find(|adapter| adapter.info.index == index);
    }
    if let Some(name) = config.force_gpu_name.as_ref() {
        let needle = name.to_ascii_lowercase();
        if let Some(adapter) = adapters
            .into_iter()
            .find(|adapter| adapter.info.name.to_ascii_lowercase().contains(&needle))
        {
            return Some(adapter);
        }
        return None;
    }
    if config.prefer_high_performance_gpu {
        if let Some(adapter) = adapters
            .iter()
            .find(|adapter| {
                adapter.info.is_discrete || looks_like_high_performance_gpu(&adapter.info.name)
            })
            .map(clone_native_adapter)
        {
            return Some(adapter);
        }
    }
    adapters.into_iter().next()
}

fn clone_native_adapter(adapter: &NativeAdapter) -> NativeAdapter {
    NativeAdapter {
        adapter: adapter.adapter.clone(),
        info: adapter.info.clone(),
    }
}

fn d3d12_adapter_key(identity: &D3d12AdapterIdentity) -> String {
    format!(
        "luid={}|vendor=0x{:04X}|device=0x{:04X}|name={}",
        identity.luid_label(),
        identity.vendor_id,
        identity.device_id,
        identity.name
    )
}

fn enumerate_native_adapters() -> Vec<NativeAdapter> {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory6>() }) else {
        return Vec::new();
    };
    let mut adapters = Vec::new();
    let mut index = 0u32;
    loop {
        let adapter = unsafe {
            factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                index,
                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
            )
        };
        let Ok(adapter) = adapter else {
            break;
        };
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let name = utf16_device_name(&desc.Description);
            if name.eq_ignore_ascii_case("Microsoft Basic Render Driver") {
                index += 1;
                continue;
            }
            let dedicated_bytes = desc.DedicatedVideoMemory as u64;
            let dedicated_mb = dedicated_bytes / (1024 * 1024);
            let memory_available_mb = query_d3d12_available_memory_mb(&adapter)
                .map(|available| available.min(dedicated_mb));
            let device_type = classify_device(&name, dedicated_mb);
            let is_software_adapter = (desc.Flags
                & windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)
                != 0;
            adapters.push(NativeAdapter {
                adapter,
                info: GpuDeviceInfo {
                    index: adapters.len() + 1,
                    name,
                    vendor: vendor_name(desc.VendorId),
                    device_type,
                    api_backend: GpuApiBackend::D3d12,
                    is_integrated: device_type == GpuDeviceType::Integrated,
                    is_discrete: device_type == GpuDeviceType::Discrete,
                    memory_total_mb: Some(dedicated_mb),
                    memory_available_mb,
                    adapter_luid_low: Some(desc.AdapterLuid.LowPart),
                    adapter_luid_high: Some(desc.AdapterLuid.HighPart),
                    vendor_id: Some(desc.VendorId),
                    device_id: Some(desc.DeviceId),
                    subsystem_id: Some(desc.SubSysId),
                    revision: Some(desc.Revision),
                    dedicated_video_memory_bytes: Some(dedicated_bytes),
                    is_software_adapter,
                    cuda_ordinal: None,
                    cuda_uuid: None,
                    cuda_luid: None,
                    cuda_device_node_mask: None,
                },
            });
        }
        index += 1;
    }
    adapters
}

fn query_d3d12_available_memory_mb(adapter: &IDXGIAdapter1) -> Option<u64> {
    query_d3d12_memory_info(adapter)
        .map(|info| info.Budget.saturating_sub(info.CurrentUsage) / (1024 * 1024))
}

fn query_d3d12_memory_info(
    adapter: &IDXGIAdapter1,
) -> Option<windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO> {
    let adapter3 = adapter
        .cast::<windows::Win32::Graphics::Dxgi::IDXGIAdapter3>()
        .ok()?;
    let mut info = windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    unsafe {
        adapter3
            .QueryVideoMemoryInfo(
                0,
                windows::Win32::Graphics::Dxgi::DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
                &mut info,
            )
            .ok()?;
    }
    Some(info)
}

fn memory_available_bytes(
    info: &windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO,
) -> u64 {
    info.Budget.saturating_sub(info.CurrentUsage) as u64
}

unsafe fn create_timestamp_support(
    device: &ID3D12Device,
    queue: &ID3D12CommandQueue,
) -> Result<TimestampSupport, String> {
    let query_heap_desc = D3D12_QUERY_HEAP_DESC {
        Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
        Count: 2,
        NodeMask: 0,
    };
    let mut query_heap: Option<ID3D12QueryHeap> = None;
    device
        .CreateQueryHeap(&query_heap_desc, &mut query_heap)
        .map_err(|err| format!("CreateQueryHeap(timestamp): {err}"))?;
    let query_heap =
        query_heap.ok_or_else(|| "CreateQueryHeap(timestamp) returned no heap".to_string())?;
    let readback = create_buffer(
        device,
        (2 * size_of::<u64>()) as u64,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let frequency = queue
        .GetTimestampFrequency()
        .map_err(|err| format!("GetTimestampFrequency: {err}"))?;
    Ok(TimestampSupport {
        query_heap,
        readback,
        frequency,
    })
}

fn query_d3d12_memory_info_by_identity(
    identity: &D3d12AdapterIdentity,
) -> Option<windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO> {
    enumerate_native_adapters()
        .into_iter()
        .find(|adapter| {
            adapter
                .info
                .d3d12_identity()
                .as_ref()
                .is_some_and(|candidate| candidate.matches_runtime_luid(identity))
        })
        .and_then(|adapter| query_d3d12_memory_info(&adapter.adapter))
}

fn find_adapter_identity_by_luid(low: u32, high: i32) -> Option<D3d12AdapterIdentity> {
    enumerate_native_adapters()
        .into_iter()
        .filter_map(|adapter| adapter.info.d3d12_identity())
        .find(|identity| identity.adapter_luid_low == low && identity.adapter_luid_high == high)
}

fn device_adapter_identity(device: &ID3D12Device) -> Result<D3d12AdapterIdentity, String> {
    let luid = unsafe { device.GetAdapterLuid() };
    find_adapter_identity_by_luid(luid.LowPart, luid.HighPart).ok_or_else(|| {
        format!(
            "D3D12 device adapter LUID {:08X}:{:08X} was not found in DXGI enumeration",
            luid.HighPart as u32, luid.LowPart
        )
    })
}

unsafe fn run_shader_on_adapter(
    adapter: &IDXGIAdapter1,
    input: &[[f32; 4]],
    shader_source: &str,
    constants: &[u32],
) -> Result<Vec<[f32; 4]>, String> {
    if input.is_empty() {
        return Ok(Vec::new());
    }

    let mut device: Option<ID3D12Device> = None;
    D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device)
        .map_err(|err| err.to_string())?;
    let device = device.ok_or_else(|| "D3D12CreateDevice returned no device".to_string())?;

    let shader = compile_shader(shader_source)?;
    let root_signature = create_root_signature(&device)?;
    let pipeline = create_pipeline_state(&device, &root_signature, &shader)?;

    let byte_len = std::mem::size_of_val(input) as u64;
    let input_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let output_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let readback_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;

    upload_float4_data(&input_buffer, input)?;

    let queue_desc = D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
        Priority: D3D12_COMMAND_QUEUE_PRIORITY_NORMAL.0,
        Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
        NodeMask: 0,
    };
    let queue: ID3D12CommandQueue = device
        .CreateCommandQueue(&queue_desc)
        .map_err(|err| err.to_string())?;
    let allocator: ID3D12CommandAllocator = device
        .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)
        .map_err(|err| err.to_string())?;
    let command_list: ID3D12GraphicsCommandList = device
        .CreateCommandList(
            0,
            D3D12_COMMAND_LIST_TYPE_COMPUTE,
            &allocator,
            None::<&ID3D12PipelineState>,
        )
        .map_err(|err| err.to_string())?;

    command_list.SetPipelineState(&pipeline);
    command_list.SetComputeRootSignature(&root_signature);
    command_list.SetComputeRoot32BitConstants(
        0,
        constants.len() as u32,
        constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, input_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, output_buffer.GetGPUVirtualAddress());
    dispatch_1d(&command_list, input.len())?;

    let barrier = transition_barrier(
        &output_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_COPY_SOURCE,
    );
    command_list.ResourceBarrier(&[barrier]);
    command_list.CopyResource(&readback_buffer, &output_buffer);
    command_list.Close().map_err(|err| err.to_string())?;

    let base_list: ID3D12CommandList = command_list.cast().map_err(|err| err.to_string())?;
    queue.ExecuteCommandLists(&[Some(base_list)]);
    let fence: ID3D12Fence = device
        .CreateFence(
            0,
            windows::Win32::Graphics::Direct3D12::D3D12_FENCE_FLAG_NONE,
        )
        .map_err(|err| err.to_string())?;
    queue.Signal(&fence, 1).map_err(|err| err.to_string())?;
    while fence.GetCompletedValue() < 1 {
        thread::sleep(Duration::from_millis(1));
    }

    readback_float4_data(&readback_buffer, input.len())
}

unsafe fn run_density_noise_render_on_adapter(
    adapter: &IDXGIAdapter1,
    input: &[[f32; 4]],
    params: DensityPipelineParams,
    readback_all: bool,
) -> Result<DensityPipelineReadback, String> {
    if input.is_empty() {
        return Ok(DensityPipelineReadback {
            p_linear: if readback_all { Some(Vec::new()) } else { None },
            p_denoised: if readback_all { Some(Vec::new()) } else { None },
            p_gamut_mapped: Vec::new(),
            final_srgb: Vec::new(),
        });
    }

    let mut device: Option<ID3D12Device> = None;
    D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device)
        .map_err(|err| err.to_string())?;
    let device = device.ok_or_else(|| "D3D12CreateDevice returned no device".to_string())?;

    let root_signature = create_root_signature(&device)?;
    let density_shader = compile_shader(DENSITY_MAPPING_SHADER_SOURCE)?;
    let noise_shader = compile_shader(NOISE_REDUCTION_SHADER_SOURCE)?;
    let render_shader = compile_shader(RENDER_LINEAR_SRGB_SHADER_SOURCE)?;
    let density_pipeline = create_pipeline_state(&device, &root_signature, &density_shader)?;
    let noise_pipeline = create_pipeline_state(&device, &root_signature, &noise_shader)?;
    let render_pipeline = create_pipeline_state(&device, &root_signature, &render_shader)?;

    let byte_len = std::mem::size_of_val(input) as u64;
    let input_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let p_linear_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let p_denoised_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let final_srgb_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let p_gamut_mapped_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let p_linear_readback = if readback_all {
        Some(create_buffer(
            &device,
            byte_len,
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_FLAG_NONE,
        )?)
    } else {
        None
    };
    let p_denoised_readback = if readback_all {
        Some(create_buffer(
            &device,
            byte_len,
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_FLAG_NONE,
        )?)
    } else {
        None
    };
    let final_srgb_readback = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let p_gamut_mapped_readback = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;

    upload_float4_data(&input_buffer, input)?;

    let queue_desc = D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
        Priority: D3D12_COMMAND_QUEUE_PRIORITY_NORMAL.0,
        Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
        NodeMask: 0,
    };
    let queue: ID3D12CommandQueue = device
        .CreateCommandQueue(&queue_desc)
        .map_err(|err| err.to_string())?;
    let allocator: ID3D12CommandAllocator = device
        .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)
        .map_err(|err| err.to_string())?;
    let command_list: ID3D12GraphicsCommandList = device
        .CreateCommandList(
            0,
            D3D12_COMMAND_LIST_TYPE_COMPUTE,
            &allocator,
            None::<&ID3D12PipelineState>,
        )
        .map_err(|err| err.to_string())?;

    command_list.SetComputeRootSignature(&root_signature);

    let density_constants = density_constants(input.len(), params.density);
    command_list.SetPipelineState(&density_pipeline);
    command_list.SetComputeRoot32BitConstants(
        0,
        density_constants.len() as u32,
        density_constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, input_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, p_linear_buffer.GetGPUVirtualAddress());
    dispatch_1d(&command_list, input.len())?;
    command_list.ResourceBarrier(&[transition_barrier(
        &p_linear_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )]);

    let noise_constants = noise_constants(input.len(), params.noise);
    command_list.SetPipelineState(&noise_pipeline);
    command_list.SetComputeRoot32BitConstants(
        0,
        noise_constants.len() as u32,
        noise_constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, p_linear_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, p_denoised_buffer.GetGPUVirtualAddress());
    dispatch_1d(&command_list, input.len())?;
    command_list.ResourceBarrier(&[transition_barrier(
        &p_denoised_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )]);

    let render_constants = render_constants(input.len(), params.render);
    command_list.SetPipelineState(&render_pipeline);
    command_list.SetComputeRoot32BitConstants(
        0,
        render_constants.len() as u32,
        render_constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, p_denoised_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, p_gamut_mapped_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(3, final_srgb_buffer.GetGPUVirtualAddress());
    dispatch_1d(&command_list, input.len())?;

    let mut barriers = Vec::with_capacity(if readback_all { 4 } else { 2 });
    if readback_all {
        barriers.push(transition_barrier(
            &p_linear_buffer,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        ));
        barriers.push(transition_barrier(
            &p_denoised_buffer,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        ));
    }
    barriers.push(transition_barrier(
        &p_gamut_mapped_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_COPY_SOURCE,
    ));
    barriers.push(transition_barrier(
        &final_srgb_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_COPY_SOURCE,
    ));
    command_list.ResourceBarrier(&barriers);
    if let Some(readback) = p_linear_readback.as_ref() {
        command_list.CopyResource(readback, &p_linear_buffer);
    }
    if let Some(readback) = p_denoised_readback.as_ref() {
        command_list.CopyResource(readback, &p_denoised_buffer);
    }
    command_list.CopyResource(&p_gamut_mapped_readback, &p_gamut_mapped_buffer);
    command_list.CopyResource(&final_srgb_readback, &final_srgb_buffer);
    command_list.Close().map_err(|err| err.to_string())?;

    let base_list: ID3D12CommandList = command_list.cast().map_err(|err| err.to_string())?;
    queue.ExecuteCommandLists(&[Some(base_list)]);
    let fence: ID3D12Fence = device
        .CreateFence(
            0,
            windows::Win32::Graphics::Direct3D12::D3D12_FENCE_FLAG_NONE,
        )
        .map_err(|err| err.to_string())?;
    queue.Signal(&fence, 1).map_err(|err| err.to_string())?;
    while fence.GetCompletedValue() < 1 {
        thread::sleep(Duration::from_millis(1));
    }

    Ok(DensityPipelineReadback {
        p_linear: p_linear_readback
            .as_ref()
            .map(|readback| readback_float4_data(readback, input.len()))
            .transpose()?,
        p_denoised: p_denoised_readback
            .as_ref()
            .map(|readback| readback_float4_data(readback, input.len()))
            .transpose()?,
        p_gamut_mapped: readback_float4_data(&p_gamut_mapped_readback, input.len())?,
        final_srgb: readback_float4_data(&final_srgb_readback, input.len())?,
    })
}

unsafe fn run_full_density_pipeline_on_adapter(
    adapter: &IDXGIAdapter1,
    input: &[[f32; 4]],
    params: FullDensityPipelineParams,
) -> Result<
    (
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
        Vec<[f32; 4]>,
    ),
    String,
> {
    if input.is_empty() {
        return Ok((Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()));
    }

    let mut device: Option<ID3D12Device> = None;
    D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device)
        .map_err(|err| err.to_string())?;
    let device = device.ok_or_else(|| "D3D12CreateDevice returned no device".to_string())?;

    let root_signature = create_root_signature(&device)?;
    let normalize_shader = compile_shader(NORMALIZE_BASE_LOG_SHADER_SOURCE)?;
    let density_shader = compile_shader(DENSITY_MAPPING_SHADER_SOURCE)?;
    let noise_shader = compile_shader(NOISE_REDUCTION_SHADER_SOURCE)?;
    let render_shader = compile_shader(RENDER_LINEAR_SRGB_SHADER_SOURCE)?;
    let normalize_pipeline = create_pipeline_state(&device, &root_signature, &normalize_shader)?;
    let density_pipeline = create_pipeline_state(&device, &root_signature, &density_shader)?;
    let noise_pipeline = create_pipeline_state(&device, &root_signature, &noise_shader)?;
    let render_pipeline = create_pipeline_state(&device, &root_signature, &render_shader)?;

    let byte_len = std::mem::size_of_val(input) as u64;
    let input_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let density_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let p_linear_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let p_denoised_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let p_gamut_mapped_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let final_srgb_buffer = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    )?;
    let density_readback = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let p_linear_readback = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let p_denoised_readback = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let p_gamut_mapped_readback = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;
    let final_srgb_readback = create_buffer(
        &device,
        byte_len,
        D3D12_HEAP_TYPE_READBACK,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_FLAG_NONE,
    )?;

    upload_float4_data(&input_buffer, input)?;

    let queue_desc = D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
        Priority: D3D12_COMMAND_QUEUE_PRIORITY_NORMAL.0,
        Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
        NodeMask: 0,
    };
    let queue: ID3D12CommandQueue = device
        .CreateCommandQueue(&queue_desc)
        .map_err(|err| err.to_string())?;
    let allocator: ID3D12CommandAllocator = device
        .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)
        .map_err(|err| err.to_string())?;
    let command_list: ID3D12GraphicsCommandList = device
        .CreateCommandList(
            0,
            D3D12_COMMAND_LIST_TYPE_COMPUTE,
            &allocator,
            None::<&ID3D12PipelineState>,
        )
        .map_err(|err| err.to_string())?;

    command_list.SetComputeRootSignature(&root_signature);

    let normalize_constants = normalize_base_log_constants(input.len(), params.normalize);
    command_list.SetPipelineState(&normalize_pipeline);
    command_list.SetComputeRoot32BitConstants(
        0,
        normalize_constants.len() as u32,
        normalize_constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, input_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, density_buffer.GetGPUVirtualAddress());
    dispatch_1d(&command_list, input.len())?;
    command_list.ResourceBarrier(&[transition_barrier(
        &density_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )]);

    let density_constants = density_constants(input.len(), params.density);
    command_list.SetPipelineState(&density_pipeline);
    command_list.SetComputeRoot32BitConstants(
        0,
        density_constants.len() as u32,
        density_constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, density_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, p_linear_buffer.GetGPUVirtualAddress());
    dispatch_1d(&command_list, input.len())?;
    command_list.ResourceBarrier(&[transition_barrier(
        &p_linear_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )]);

    let noise_constants = noise_constants(input.len(), params.noise);
    command_list.SetPipelineState(&noise_pipeline);
    command_list.SetComputeRoot32BitConstants(
        0,
        noise_constants.len() as u32,
        noise_constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, p_linear_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, p_denoised_buffer.GetGPUVirtualAddress());
    dispatch_1d(&command_list, input.len())?;
    command_list.ResourceBarrier(&[transition_barrier(
        &p_denoised_buffer,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )]);

    let render_constants = render_constants(input.len(), params.render);
    command_list.SetPipelineState(&render_pipeline);
    command_list.SetComputeRoot32BitConstants(
        0,
        render_constants.len() as u32,
        render_constants.as_ptr() as _,
        0,
    );
    command_list.SetComputeRootShaderResourceView(1, p_denoised_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(2, p_gamut_mapped_buffer.GetGPUVirtualAddress());
    command_list.SetComputeRootUnorderedAccessView(3, final_srgb_buffer.GetGPUVirtualAddress());
    dispatch_1d(&command_list, input.len())?;

    let barriers = [
        transition_barrier(
            &density_buffer,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        ),
        transition_barrier(
            &p_linear_buffer,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        ),
        transition_barrier(
            &p_denoised_buffer,
            D3D12_RESOURCE_STATE_GENERIC_READ,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        ),
        transition_barrier(
            &p_gamut_mapped_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        ),
        transition_barrier(
            &final_srgb_buffer,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        ),
    ];
    command_list.ResourceBarrier(&barriers);
    command_list.CopyResource(&density_readback, &density_buffer);
    command_list.CopyResource(&p_linear_readback, &p_linear_buffer);
    command_list.CopyResource(&p_denoised_readback, &p_denoised_buffer);
    command_list.CopyResource(&p_gamut_mapped_readback, &p_gamut_mapped_buffer);
    command_list.CopyResource(&final_srgb_readback, &final_srgb_buffer);
    command_list.Close().map_err(|err| err.to_string())?;

    let base_list: ID3D12CommandList = command_list.cast().map_err(|err| err.to_string())?;
    queue.ExecuteCommandLists(&[Some(base_list)]);
    let fence: ID3D12Fence = device
        .CreateFence(
            0,
            windows::Win32::Graphics::Direct3D12::D3D12_FENCE_FLAG_NONE,
        )
        .map_err(|err| err.to_string())?;
    queue.Signal(&fence, 1).map_err(|err| err.to_string())?;
    while fence.GetCompletedValue() < 1 {
        thread::sleep(Duration::from_millis(1));
    }

    Ok((
        readback_float4_data(&density_readback, input.len())?,
        readback_float4_data(&p_linear_readback, input.len())?,
        readback_float4_data(&p_denoised_readback, input.len())?,
        readback_float4_data(&p_gamut_mapped_readback, input.len())?,
        readback_float4_data(&final_srgb_readback, input.len())?,
    ))
}

unsafe fn compile_shader(source: &str) -> Result<ID3DBlob, String> {
    let mut shader: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let result = D3DCompile(
        source.as_ptr() as *const c_void,
        source.len(),
        PCSTR::null(),
        None,
        None::<&ID3DInclude>,
        PCSTR(b"main\0".as_ptr()),
        PCSTR(b"cs_5_1\0".as_ptr()),
        0,
        0,
        &mut shader,
        Some(&mut errors),
    );
    match result {
        Ok(()) => shader.ok_or_else(|| "D3DCompile returned no shader blob".to_string()),
        Err(err) => {
            let details = errors
                .as_ref()
                .map(|blob| blob_to_string(blob))
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| err.to_string());
            Err(details)
        }
    }
}

unsafe fn create_root_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature, String> {
    let params = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: windows::Win32::Graphics::Direct3D12::D3D12_ROOT_CONSTANTS {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                    Num32BitValues: ROOT_CONSTANT_COUNT,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR {
                    ShaderRegister: 1,
                    RegisterSpace: 0,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    let mut blob: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    if let Err(err) = D3D12SerializeRootSignature(
        &desc,
        D3D_ROOT_SIGNATURE_VERSION_1,
        &mut blob,
        Some(&mut errors),
    ) {
        let details = errors
            .as_ref()
            .map(|blob| blob_to_string(blob))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| err.to_string());
        return Err(details);
    }
    let blob = blob.ok_or_else(|| "D3D12SerializeRootSignature returned no blob".to_string())?;
    let bytes = blob_bytes(&blob);
    device
        .CreateRootSignature(0, bytes)
        .map_err(|err| err.to_string())
}

unsafe fn create_pipeline_state(
    device: &ID3D12Device,
    root_signature: &ID3D12RootSignature,
    shader: &ID3DBlob,
) -> Result<ID3D12PipelineState, String> {
    let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC::default();
    desc.pRootSignature = ManuallyDrop::new(Some(root_signature.clone()));
    desc.CS = D3D12_SHADER_BYTECODE {
        pShaderBytecode: shader.GetBufferPointer(),
        BytecodeLength: shader.GetBufferSize(),
    };
    desc.NodeMask = 0;
    desc.CachedPSO = Default::default();
    desc.Flags = D3D12_PIPELINE_STATE_FLAG_NONE;
    device
        .CreateComputePipelineState(&desc)
        .map_err(|err| err.to_string())
}

fn dispatch_grid_1d(element_count: usize) -> Result<(u32, u32, u32), String> {
    let groups_total = (element_count as u64).div_ceil(THREADS_PER_GROUP as u64);
    if groups_total == 0 {
        return Ok((0, 0, 0));
    }
    let groups_x = groups_total.min(MAX_DISPATCH_GROUPS_PER_DIMENSION as u64) as u32;
    let groups_y = groups_total.div_ceil(groups_x as u64);
    if groups_y > MAX_DISPATCH_GROUPS_PER_DIMENSION as u64 {
        return Err(format!(
            "D3D12 dispatch is too large: {groups_total} groups exceed {}x{}",
            MAX_DISPATCH_GROUPS_PER_DIMENSION, MAX_DISPATCH_GROUPS_PER_DIMENSION
        ));
    }
    Ok((groups_x, groups_y as u32, groups_total as u32))
}

unsafe fn dispatch_1d(
    command_list: &ID3D12GraphicsCommandList,
    element_count: usize,
) -> Result<u32, String> {
    let (groups_x, groups_y, groups_total) = dispatch_grid_1d(element_count)?;
    if groups_total > 0 {
        command_list.Dispatch(groups_x, groups_y, 1);
    }
    Ok(groups_total)
}

unsafe fn create_buffer(
    device: &ID3D12Device,
    byte_len: u64,
    heap_type: windows::Win32::Graphics::Direct3D12::D3D12_HEAP_TYPE,
    initial_state: D3D12_RESOURCE_STATES,
    flags: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAGS,
) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES {
        Type: heap_type,
        CPUPageProperty: Default::default(),
        MemoryPoolPreference: Default::default(),
        CreationNodeMask: 1,
        VisibleNodeMask: 1,
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Alignment: 0,
        Width: byte_len,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
    };
    let mut resource: Option<ID3D12Resource> = None;
    device
        .CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            initial_state,
            None,
            &mut resource,
        )
        .map_err(|err| err.to_string())?;
    resource.ok_or_else(|| "CreateCommittedResource returned no resource".to_string())
}

unsafe fn upload_float4_data(resource: &ID3D12Resource, data: &[[f32; 4]]) -> Result<(), String> {
    let byte_len = std::mem::size_of_val(data);
    let mut mapped: *mut c_void = ptr::null_mut();
    let written = D3D12_RANGE {
        Begin: 0,
        End: byte_len,
    };
    resource
        .Map(0, None, Some(&mut mapped))
        .map_err(|err| err.to_string())?;
    let src = std::slice::from_raw_parts(data.as_ptr() as *const u8, byte_len);
    let dst = std::slice::from_raw_parts_mut(mapped as *mut u8, byte_len);
    dst.copy_from_slice(src);
    resource.Unmap(0, Some(&written));
    Ok(())
}

unsafe fn upload_u32_data(resource: &ID3D12Resource, data: &[u32]) -> Result<(), String> {
    let byte_len = std::mem::size_of_val(data);
    let mut mapped: *mut c_void = ptr::null_mut();
    let written = D3D12_RANGE {
        Begin: 0,
        End: byte_len,
    };
    resource
        .Map(0, None, Some(&mut mapped))
        .map_err(|err| err.to_string())?;
    let src = std::slice::from_raw_parts(data.as_ptr() as *const u8, byte_len);
    let dst = std::slice::from_raw_parts_mut(mapped as *mut u8, byte_len);
    dst.copy_from_slice(src);
    resource.Unmap(0, Some(&written));
    Ok(())
}

unsafe fn readback_float4_data(
    resource: &ID3D12Resource,
    len: usize,
) -> Result<Vec<[f32; 4]>, String> {
    let byte_len = len * size_of::<[f32; 4]>();
    let read_range = D3D12_RANGE {
        Begin: 0,
        End: byte_len,
    };
    let mut mapped: *mut c_void = ptr::null_mut();
    resource
        .Map(0, Some(&read_range), Some(&mut mapped))
        .map_err(|err| err.to_string())?;
    let src = std::slice::from_raw_parts(mapped as *const [f32; 4], len);
    let output = src.to_vec();
    let empty_range = D3D12_RANGE { Begin: 0, End: 0 };
    resource.Unmap(0, Some(&empty_range));
    Ok(output)
}

unsafe fn readback_u64_data(resource: &ID3D12Resource, len: usize) -> Result<Vec<u64>, String> {
    let byte_len = len * size_of::<u64>();
    let read_range = D3D12_RANGE {
        Begin: 0,
        End: byte_len,
    };
    let mut mapped: *mut c_void = ptr::null_mut();
    resource
        .Map(0, Some(&read_range), Some(&mut mapped))
        .map_err(|err| err.to_string())?;
    let src = std::slice::from_raw_parts(mapped as *const u64, len);
    let output = src.to_vec();
    let empty_range = D3D12_RANGE { Begin: 0, End: 0 };
    resource.Unmap(0, Some(&empty_range));
    Ok(output)
}

fn verify_stress_output(input: &[[f32; 4]], output: &[[f32; 4]]) -> bool {
    if input.len() != output.len() || input.is_empty() {
        return false;
    }
    let indices = [0usize, input.len() / 2, input.len() - 1];
    indices.into_iter().all(|idx| {
        let a = input[idx];
        let b = output[idx];
        (a[0] - b[0]).abs() <= 1.0e-6
            && (a[1] - b[1]).abs() <= 1.0e-6
            && (a[2] - b[2]).abs() <= 1.0e-6
            && (b[3] - 1.0).abs() <= 1.0e-6
    })
}

fn transition_barrier(
    resource: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: ManuallyDrop::new(Some(resource.clone())),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

unsafe fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize())
}

unsafe fn blob_to_string(blob: &ID3DBlob) -> String {
    let bytes = blob_bytes(blob);
    String::from_utf8_lossy(bytes)
        .trim_end_matches('\0')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_grid_keeps_group_dimensions_within_d3d12_limit() {
        let max_single_dispatch_elements =
            MAX_DISPATCH_GROUPS_PER_DIMENSION as usize * THREADS_PER_GROUP as usize;

        assert_eq!(dispatch_grid_1d(0).unwrap(), (0, 0, 0));
        assert_eq!(dispatch_grid_1d(1).unwrap(), (1, 1, 1));
        assert_eq!(
            dispatch_grid_1d(max_single_dispatch_elements).unwrap(),
            (
                MAX_DISPATCH_GROUPS_PER_DIMENSION,
                1,
                MAX_DISPATCH_GROUPS_PER_DIMENSION
            )
        );

        let (groups_x, groups_y, groups_total) =
            dispatch_grid_1d(max_single_dispatch_elements + 1).unwrap();
        assert_eq!(groups_x, MAX_DISPATCH_GROUPS_PER_DIMENSION);
        assert_eq!(groups_y, 2);
        assert_eq!(groups_total, MAX_DISPATCH_GROUPS_PER_DIMENSION + 1);
    }
}
