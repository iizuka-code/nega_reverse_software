use silverturn_core::render::{
    build_bayer_sensor_proxy, BayerSensorProxySpec, ExportSpec, PreviewSpec, RawMeta,
    RawSensorKind, SensorProxyResult, SourceAsset, SourceFormat,
};
use silverturn_core::{
    gpu_require_enabled, log_gpu_fallback, run_gpu_bayer_sensor_proxy, ColorSpace,
    GpuSelectionConfig, ImageBuffer, ImageMetadata, SilverTurnError,
};
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::tags::Tag;

const DECODER_MODE_BAYER_PROCESSED_RGB: &str = "libraw_processed_rgb_bayer";
const DECODER_MODE_XTRANS_FALLBACK: &str = "libraw_processed_rgb_xtrans";
const DECODER_MODE_MONO_FALLBACK: &str = "libraw_processed_rgb_monochrome";
const DECODER_MODE_UNKNOWN_FALLBACK: &str = "libraw_processed_rgb_fallback";
const DECODER_MODE_BAYER_SENSOR_PROXY_GPU: &str = "raw_sensor_proxy_bayer_gpu";
const DECODER_MODE_BAYER_SENSOR_PROXY_CPU: &str = "raw_sensor_proxy_bayer_cpu";
const DECODER_MODE_FFF_TIFF_RGB: &str = "fff_tiff_rgb_body";
const DECODER_MODE_FFF_LIBRAW_CAMERA: &str = "fff_libraw_camera_raw";

fn env_flag_enabled(name: &str) -> bool {
    std::env::var(name)
        .map(|value| {
            let value = value.trim();
            value == "1" || value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes")
        })
        .unwrap_or(false)
}

fn raw_trace_enabled() -> bool {
    env_flag_enabled("SILVERTURN_RAW_TRACE") || env_flag_enabled("SILVERTURN_GPU_TRACE")
}

struct LibRawGuard {
    ptr: *mut rsraw_sys::libraw_data_t,
}

impl Drop for LibRawGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { rsraw_sys::libraw_close(self.ptr) };
        }
    }
}

struct MemImageGuard {
    ptr: *mut rsraw_sys::libraw_processed_image_t,
}

impl Drop for MemImageGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { rsraw_sys::libraw_dcraw_clear_mem(self.ptr) };
        }
    }
}

fn check_libraw(rc: std::ffi::c_int, context: &str) -> Result<(), SilverTurnError> {
    if rc != 0 {
        let detail = unsafe {
            let ptr = rsraw_sys::libraw_strerror(rc);
            if ptr.is_null() {
                None
            } else {
                Some(std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned())
            }
        };
        return Err(SilverTurnError::RawDecode(format!(
            "{} failed (libraw error code {}{})",
            context,
            rc,
            detail
                .as_deref()
                .map(|message| format!(", {}", message))
                .unwrap_or_default()
        )));
    }
    Ok(())
}

fn with_libraw<T>(
    path: &Path,
    mut configure: impl FnMut(*mut rsraw_sys::libraw_data_t),
    action: impl FnOnce(*mut rsraw_sys::libraw_data_t) -> Result<T, SilverTurnError>,
) -> Result<T, SilverTurnError> {
    unsafe {
        let lr = rsraw_sys::libraw_init(0);
        if lr.is_null() {
            return Err(SilverTurnError::RawDecode(
                "libraw_init returned null".into(),
            ));
        }
        let _guard = LibRawGuard { ptr: lr };

        (*lr).params.output_bps = 16;
        (*lr).params.no_auto_bright = 1;
        (*lr).params.output_color = 1;
        (*lr).params.use_camera_wb = 1;
        (*lr).params.use_camera_matrix = 1;
        (*lr).params.user_qual = 3;
        (*lr).params.gamm[0] = 1.0;
        (*lr).params.gamm[1] = 1.0;
        configure(lr);

        open_libraw_path(lr, path)?;
        action(lr)
    }
}

#[cfg(windows)]
fn open_libraw_path(lr: *mut rsraw_sys::libraw_data_t, path: &Path) -> Result<(), SilverTurnError> {
    use std::os::windows::ffi::OsStrExt;

    let mut wide_path: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide_path.push(0);
    let wide_rc = unsafe { rsraw_sys::libraw_open_wfile(lr, wide_path.as_ptr().cast()) };
    if wide_rc == 0 {
        return Ok(());
    }

    match open_libraw_narrow_path(lr, path) {
        Ok(()) => Ok(()),
        Err(narrow_error) => Err(SilverTurnError::RawDecode(format!(
            "failed to open RAW source {} via Unicode path (libraw error code {}) and narrow fallback ({})",
            path.display(),
            wide_rc,
            narrow_error
        ))),
    }
}

#[cfg(not(windows))]
fn open_libraw_path(lr: *mut rsraw_sys::libraw_data_t, path: &Path) -> Result<(), SilverTurnError> {
    open_libraw_narrow_path(lr, path)
}

fn open_libraw_narrow_path(
    lr: *mut rsraw_sys::libraw_data_t,
    path: &Path,
) -> Result<(), SilverTurnError> {
    let path_str = path
        .to_str()
        .ok_or_else(|| SilverTurnError::RawDecode("path contains invalid UTF-8".into()))?;
    let c_path = std::ffi::CString::new(path_str)
        .map_err(|_| SilverTurnError::RawDecode("path contains null byte".into()))?;

    unsafe {
        check_libraw(
            rsraw_sys::libraw_open_file(lr, c_path.as_ptr()),
            "libraw_open_file",
        )
    }
}

pub fn inspect_raw_source(path: &Path) -> Result<SourceAsset, SilverTurnError> {
    if is_fff_path(path) {
        let tiff_asset = match inspect_fff_tiff_source(path) {
            Ok(asset) => Some(asset),
            Err(error) => {
                log_fff_event(
                    path,
                    "fff_tiff_inspect_failed",
                    &format!(
                        "TIFF/3F source path did not produce a body image; trying LibRaw camera RAW path: {error}"
                    ),
                );
                None
            }
        };
        let libraw_asset = match inspect_libraw_source(path) {
            Ok(asset) => Some(asset),
            Err(error) => {
                log_fff_event(path, "fff_libraw_inspect_failed", &format!("{error}"));
                None
            }
        };

        match (tiff_asset, libraw_asset) {
            (Some(tiff), Some(libraw)) => {
                let tiff_pixels = u64::from(tiff.width) * u64::from(tiff.height);
                let libraw_pixels = u64::from(libraw.width) * u64::from(libraw.height);
                if libraw_pixels > tiff_pixels.saturating_mul(2) {
                    log_fff_event(
                        path,
                        "fff_tiff_preview_only",
                        &format!(
                            "selected_tiff_rgb={}x{} libraw_body={}x{} using_libraw_body_for_asset_dimensions",
                            tiff.width, tiff.height, libraw.width, libraw.height
                        ),
                    );
                    Ok(libraw)
                } else {
                    Ok(tiff)
                }
            }
            (Some(tiff), None) => Ok(tiff),
            (None, Some(libraw)) => Ok(libraw),
            (None, None) => Err(SilverTurnError::UnsupportedFormat {
                reason: "FFF body decode unsupported: neither TIFF/3F body nor LibRaw camera RAW path is available".into(),
            }),
        }
    } else {
        inspect_libraw_source(path)
    }
}

fn inspect_libraw_source(path: &Path) -> Result<SourceAsset, SilverTurnError> {
    with_libraw(
        path,
        |_| {},
        |lr| unsafe {
            check_libraw(rsraw_sys::libraw_unpack(lr), "libraw_unpack")?;
            let _ = rsraw_sys::libraw_adjust_sizes_info_only(lr);
            log_libraw_metadata(lr, path, false, None);

            let sizes = (*lr).sizes;
            let iparams = &(*lr).idata;
            let sensor_kind = detect_sensor_kind(iparams);
            let raw_width = sizes.raw_width as u32;
            let raw_height = sizes.raw_height as u32;
            let width = u32::from(sizes.iwidth.max(sizes.width).max(sizes.raw_width));
            let height = u32::from(sizes.iheight.max(sizes.height).max(sizes.raw_height));

            Ok(SourceAsset {
                path: path.to_path_buf(),
                format: SourceFormat::Raw,
                width,
                height,
                revision_key: super::loader::revision_key_for(path)?,
                raw_meta: Some(RawMeta {
                    sensor_kind,
                    cfa: cdesc_string(iparams),
                    cfa_filters: if sensor_kind == RawSensorKind::Bayer {
                        Some(iparams.filters)
                    } else {
                        None
                    },
                    black_level: black_levels(&(*lr).color),
                    white_level: white_level(lr),
                    capture_wb: capture_wb(lr),
                    active_area: active_area(&sizes, raw_width, raw_height),
                    camera_to_rgb: camera_to_rgb(&(*lr).color),
                    decoder_mode: if is_fff_path(path) {
                        DECODER_MODE_FFF_LIBRAW_CAMERA.to_string()
                    } else {
                        decoder_mode(sensor_kind, !(*lr).rawdata.raw_image.is_null()).to_string()
                    },
                }),
            })
        },
    )
}

pub fn read_raw_to_linear_rgb(path: &Path) -> Result<ImageBuffer, SilverTurnError> {
    if is_fff_path(path) {
        if let Ok(image) = decode_fff_tiff_source(path) {
            return Ok(image);
        }
    }
    decode_raw_with_options(path, RawDecodeOptions::default())
}

pub fn decode_raw_proxy(
    path: &Path,
    preview_spec: &PreviewSpec,
) -> Result<ImageBuffer, SilverTurnError> {
    decode_raw_proxy_with_gpu(path, preview_spec, None)
}

pub fn decode_raw_proxy_with_gpu(
    path: &Path,
    preview_spec: &PreviewSpec,
    gpu_config: Option<&GpuSelectionConfig>,
) -> Result<ImageBuffer, SilverTurnError> {
    if is_fff_path(path) {
        match decode_fff_tiff_source(path) {
            Ok(image) => return Ok(image.downsample_to_max(preview_spec.max_proxy_dim)),
            Err(error) => {
                log_fff_event(
                    path,
                    "fff_tiff_proxy_failed",
                    &format!("falling back to LibRaw camera RAW decode without GPU proxy: {error}"),
                );
                let cooked = decode_raw_with_options(
                    path,
                    RawDecodeOptions {
                        half_size: matches!(preview_spec.max_proxy_dim, 1..=2200),
                        user_qual: 3,
                    },
                )?;
                return Ok(cooked.downsample_to_max(preview_spec.max_proxy_dim));
            }
        }
    }

    if preview_spec.max_proxy_dim != u32::MAX {
        if let Ok(proxy) = decode_raw_sensor_proxy(path, preview_spec, gpu_config) {
            return Ok(proxy);
        }
    }

    let use_half_size = matches!(preview_spec.max_proxy_dim, 1..=2200);
    let cooked = decode_raw_with_options(
        path,
        RawDecodeOptions {
            half_size: use_half_size,
            user_qual: 3,
        },
    )?;
    Ok(cooked.downsample_to_max(preview_spec.max_proxy_dim))
}

pub fn decode_raw_export(
    path: &Path,
    export_spec: &ExportSpec,
) -> Result<ImageBuffer, SilverTurnError> {
    if is_fff_path(path) {
        if export_spec.resolution != silverturn_core::render::ExportResolution::Low {
            match decode_raw_with_options(
                path,
                RawDecodeOptions {
                    half_size: false,
                    user_qual: if export_spec.high_quality_decode {
                        11
                    } else {
                        3
                    },
                },
            ) {
                Ok(image) => return Ok(image),
                Err(error) => {
                    log_fff_event(
                        path,
                        "fff_libraw_export_failed",
                        &format!("falling back to TIFF/3F body decode: {error}"),
                    );
                }
            }
        }

        match decode_fff_tiff_source(path) {
            Ok(image) => return Ok(image),
            Err(error) => {
                log_fff_event(
                    path,
                    "fff_tiff_export_failed",
                    &format!("falling back to LibRaw camera RAW decode: {error}"),
                );
            }
        }
    }

    decode_raw_with_options(
        path,
        RawDecodeOptions {
            half_size: false,
            user_qual: if export_spec.high_quality_decode {
                11
            } else {
                3
            },
        },
    )
}

#[derive(Debug, Clone, Copy)]
struct RawDecodeOptions {
    half_size: bool,
    user_qual: i32,
}

impl Default for RawDecodeOptions {
    fn default() -> Self {
        Self {
            half_size: false,
            user_qual: 3,
        }
    }
}

fn decode_raw_with_options(
    path: &Path,
    options: RawDecodeOptions,
) -> Result<ImageBuffer, SilverTurnError> {
    with_libraw(
        path,
        |lr| unsafe {
            (*lr).params.half_size = i32::from(options.half_size);
            (*lr).params.user_qual = options.user_qual;
        },
        |lr| unsafe {
            check_libraw(rsraw_sys::libraw_unpack(lr), "libraw_unpack")?;
            log_libraw_metadata(
                lr,
                path,
                false,
                Some((options.half_size, options.user_qual)),
            );
            check_libraw(rsraw_sys::libraw_dcraw_process(lr), "libraw_dcraw_process")?;
            log_libraw_metadata(lr, path, true, Some((options.half_size, options.user_qual)));

            let mut errc: std::ffi::c_int = 0;
            let img = rsraw_sys::libraw_dcraw_make_mem_image(lr, &mut errc);
            if img.is_null() {
                return Err(SilverTurnError::RawDecode(format!(
                    "libraw_dcraw_make_mem_image returned null (error code {})",
                    errc
                )));
            }
            let _img_guard = MemImageGuard { ptr: img };

            let width = (*img).width as u32;
            let height = (*img).height as u32;
            let colors = (*img).colors as u32;
            let bits = (*img).bits as u32;
            let data_size = (*img).data_size as usize;

            if colors != 3 {
                return Err(SilverTurnError::RawDecode(format!(
                    "expected 3 color channels, got {}",
                    colors
                )));
            }
            if bits != 16 {
                return Err(SilverTurnError::RawDecode(format!(
                    "expected 16-bit output, got {}-bit",
                    bits
                )));
            }

            let expected_bytes = width as usize * height as usize * 3 * 2;
            if data_size != expected_bytes {
                return Err(SilverTurnError::InvalidDimensions {
                    width,
                    height,
                    reason: format!(
                        "expected {} bytes ({}x{}x3x2), got {}",
                        expected_bytes, width, height, data_size
                    ),
                });
            }

            let data_ptr = (*img).data.as_ptr() as *const u16;
            let pixel_count = width as usize * height as usize * 3;
            let u16_data = std::slice::from_raw_parts(data_ptr, pixel_count);

            let mut buf = ImageBuffer::from_u16(u16_data, width, height);
            buf.color_space = ColorSpace::LinearRgb;
            buf.metadata = ImageMetadata {
                source_path: Some(path.to_path_buf()),
                bit_depth: Some(16),
                decoder_mode: Some(if is_fff_path(path) {
                    DECODER_MODE_FFF_LIBRAW_CAMERA.to_string()
                } else {
                    decoder_mode(detect_sensor_kind(&(*lr).idata), false).into()
                }),
            };

            Ok(buf)
        },
    )
}

fn decode_raw_sensor_proxy(
    path: &Path,
    preview_spec: &PreviewSpec,
    gpu_config: Option<&GpuSelectionConfig>,
) -> Result<ImageBuffer, SilverTurnError> {
    with_libraw(
        path,
        |_| {},
        |lr| unsafe {
            check_libraw(rsraw_sys::libraw_unpack(lr), "libraw_unpack")?;
            let _ = rsraw_sys::libraw_adjust_sizes_info_only(lr);

            let sizes = (*lr).sizes;
            let iparams = &(*lr).idata;
            let sensor_kind = detect_sensor_kind(iparams);
            if sensor_kind != RawSensorKind::Bayer {
                return Err(SilverTurnError::RawDecode(
                    "fast sensor proxy supports Bayer RAW only".into(),
                ));
            }
            if (*lr).rawdata.raw_image.is_null() {
                return Err(SilverTurnError::RawDecode(
                    "LibRaw did not expose a Bayer mosaic buffer".into(),
                ));
            }

            let raw_width = sizes.raw_width as u32;
            let raw_height = sizes.raw_height as u32;
            let expected_len = raw_width as usize * raw_height as usize;
            let mosaic = std::slice::from_raw_parts((*lr).rawdata.raw_image, expected_len);
            let active_area = active_area(&sizes, raw_width, raw_height);
            let black = black_levels(&(*lr).color);
            let white = white_level(lr);
            let cdesc = cdesc_bytes(iparams);
            let filters = iparams.filters;

            let mut proxy = if let Some(config) = gpu_config {
                match run_gpu_bayer_sensor_proxy(
                    config,
                    mosaic,
                    raw_width,
                    raw_height,
                    active_area,
                    filters,
                    cdesc,
                    black,
                    white,
                ) {
                    Ok(output) => {
                        let mut proxy = output.proxy;
                        proxy.metadata.decoder_mode =
                            Some(DECODER_MODE_BAYER_SENSOR_PROXY_GPU.to_string());
                        proxy
                    }
                    Err(error) => {
                        log_gpu_fallback(
                            "decode_raw_sensor_proxy",
                            config.processing_backend,
                            config.selected_d3d12_identity.as_ref(),
                            None,
                            &error,
                        );
                        if gpu_require_enabled() {
                            return Err(SilverTurnError::RawDecode(format!(
                                "SILVERTURN_GPU_REQUIRE=1: D3D12 Bayer sensor proxy failed: {error}"
                            )));
                        }
                        cpu_bayer_sensor_proxy(
                            mosaic,
                            raw_width,
                            raw_height,
                            active_area,
                            filters,
                            cdesc,
                            black,
                            white,
                        )?
                    }
                }
            } else {
                cpu_bayer_sensor_proxy(
                    mosaic,
                    raw_width,
                    raw_height,
                    active_area,
                    filters,
                    cdesc,
                    black,
                    white,
                )?
            };

            proxy.metadata.source_path = Some(path.to_path_buf());
            proxy.metadata.bit_depth = Some(16);
            let decoder_mode = proxy
                .metadata
                .decoder_mode
                .get_or_insert_with(|| DECODER_MODE_BAYER_SENSOR_PROXY_CPU.to_string())
                .clone();
            let mut proxy = proxy.downsample_to_max(preview_spec.max_proxy_dim);
            proxy.metadata.source_path = Some(path.to_path_buf());
            proxy.metadata.bit_depth = Some(16);
            proxy.metadata.decoder_mode = Some(decoder_mode);
            Ok(proxy)
        },
    )
}

#[derive(Debug, Clone)]
struct FffTiffImageInfo {
    index: usize,
    width: u32,
    height: u32,
    color_type: String,
    bits_per_sample: Vec<u16>,
    samples_per_pixel: Option<u16>,
    sample_format: Option<Vec<u16>>,
    photometric: Option<u16>,
    planar_config: Option<u16>,
    compression: Option<u16>,
    orientation: Option<u16>,
    extra_samples: Option<Vec<u16>>,
    has_icc_profile: bool,
    make: Option<String>,
    model: Option<String>,
    software: Option<String>,
}

fn inspect_fff_tiff_source(path: &Path) -> Result<SourceAsset, SilverTurnError> {
    let selected = inspect_fff_tiff_images(path)?;
    log_fff_event(
        path,
        "fffInspect",
        &format!(
            "detected_format=FFF detected_subtype={} decoder_used=tiff_ifd image_count={} selected_image_index={} selected_image_reason=largest_body_image width={} height={} channels={} samplesPerPixel={:?} bitsPerSample={:?} sampleFormat={:?} photometric={:?} planarConfiguration={:?} compression={:?} byte_order={} orientation={:?} embedded_icc={} extraSamples={:?}",
            fff_subtype_label(&selected),
            fff_ifd_count(path).unwrap_or(1),
            selected.index,
            selected.width,
            selected.height,
            color_type_channels(&selected.color_type),
            selected.samples_per_pixel,
            selected.bits_per_sample,
            selected.sample_format,
            selected.photometric,
            selected.planar_config,
            selected.compression,
            tiff_byte_order_label(path),
            selected.orientation,
            selected.has_icc_profile,
            selected.extra_samples
        ),
    );

    Ok(SourceAsset {
        path: path.to_path_buf(),
        format: SourceFormat::Raw,
        width: selected.width,
        height: selected.height,
        revision_key: super::loader::revision_key_for(path)?,
        raw_meta: Some(RawMeta {
            sensor_kind: RawSensorKind::Unknown,
            decoder_mode: DECODER_MODE_FFF_TIFF_RGB.to_string(),
            ..RawMeta::default()
        }),
    })
}

fn decode_fff_tiff_source(path: &Path) -> Result<ImageBuffer, SilverTurnError> {
    let infos = inspect_fff_tiff_all_images(path)?;
    let selected =
        select_fff_body_image(&infos).ok_or_else(|| SilverTurnError::UnsupportedFormat {
            reason: "FFF TIFF structure did not contain a supported body RGB/gray image".into(),
        })?;
    let selected_index = selected.index;

    let file = File::open(path).map_err(SilverTurnError::Io)?;
    let reader = BufReader::new(file);
    let mut decoder = Decoder::new(reader).map_err(SilverTurnError::TiffDecode)?;
    for _ in 0..selected_index {
        decoder.next_image().map_err(SilverTurnError::TiffDecode)?;
    }
    decoder = decoder.with_limits(tiff_decode_limits(
        selected.width,
        selected.height,
        &selected,
    )?);
    let mut image = if is_planar_rgb_image(&selected) {
        decode_fff_planar_rgb_image(path, &mut decoder, &selected)?
    } else {
        let result = decoder.read_image().map_err(SilverTurnError::TiffDecode)?;
        image_from_fff_decoding_result(path, &selected, result)?
    };
    image.color_space = ColorSpace::LinearRgb;
    image.metadata = ImageMetadata {
        source_path: Some(path.to_path_buf()),
        bit_depth: selected.bits_per_sample.iter().copied().max(),
        decoder_mode: Some(DECODER_MODE_FFF_TIFF_RGB.to_string()),
    };
    log_fff_image_samples(path, &selected, &image);
    Ok(image)
}

fn inspect_fff_tiff_images(path: &Path) -> Result<FffTiffImageInfo, SilverTurnError> {
    let infos = inspect_fff_tiff_all_images(path)?;
    select_fff_body_image(&infos).ok_or_else(|| SilverTurnError::UnsupportedFormat {
        reason: "FFF TIFF structure did not contain a supported body RGB/gray image".into(),
    })
}

fn inspect_fff_tiff_all_images(path: &Path) -> Result<Vec<FffTiffImageInfo>, SilverTurnError> {
    if !is_tiff_like_file(path) {
        return Err(SilverTurnError::UnsupportedFormat {
            reason: "FFF is not TIFF/3F-like; trying LibRaw camera RAW path".into(),
        });
    }
    let file = File::open(path).map_err(SilverTurnError::Io)?;
    let reader = BufReader::new(file);
    let mut decoder = Decoder::new(reader).map_err(SilverTurnError::TiffDecode)?;
    let mut images = Vec::new();
    let mut index = 0usize;
    loop {
        let (width, height) = decoder.dimensions().map_err(SilverTurnError::TiffDecode)?;
        let color_type = decoder
            .colortype()
            .map(|value| format!("{value:?}"))
            .unwrap_or_else(|_| "unknown".to_string());
        images.push(FffTiffImageInfo {
            index,
            width,
            height,
            color_type,
            bits_per_sample: decoder
                .get_tag_u16_vec(Tag::BitsPerSample)
                .unwrap_or_default(),
            samples_per_pixel: decoder.get_tag_unsigned::<u16>(Tag::SamplesPerPixel).ok(),
            sample_format: decoder.get_tag_u16_vec(Tag::SampleFormat).ok(),
            photometric: decoder
                .get_tag_unsigned::<u16>(Tag::PhotometricInterpretation)
                .ok(),
            planar_config: decoder
                .get_tag_unsigned::<u16>(Tag::PlanarConfiguration)
                .ok(),
            compression: decoder.get_tag_unsigned::<u16>(Tag::Compression).ok(),
            orientation: decoder.get_tag_unsigned::<u16>(Tag::Orientation).ok(),
            extra_samples: decoder.get_tag_u16_vec(Tag::ExtraSamples).ok(),
            has_icc_profile: decoder.get_tag(Tag::Unknown(34675)).is_ok(),
            make: decoder.get_tag_ascii_string(Tag::Make).ok(),
            model: decoder.get_tag_ascii_string(Tag::Model).ok(),
            software: decoder.get_tag_ascii_string(Tag::Software).ok(),
        });
        if !decoder.more_images() {
            break;
        }
        decoder.next_image().map_err(SilverTurnError::TiffDecode)?;
        index += 1;
    }
    Ok(images)
}

fn select_fff_body_image(images: &[FffTiffImageInfo]) -> Option<FffTiffImageInfo> {
    images
        .iter()
        .filter(|info| is_supported_fff_color_type(&info.color_type))
        .max_by_key(|info| u64::from(info.width) * u64::from(info.height))
        .cloned()
}

fn is_supported_fff_color_type(color_type: &str) -> bool {
    color_type.starts_with("RGB(")
        || color_type.starts_with("RGBA(")
        || color_type.starts_with("Gray(")
        || color_type.starts_with("GrayA(")
}

fn is_planar_rgb_image(info: &FffTiffImageInfo) -> bool {
    info.planar_config == Some(2)
        && (info.color_type.starts_with("RGB(") || info.color_type.starts_with("RGBA("))
}

fn decode_fff_planar_rgb_image<R: Read + Seek>(
    path: &Path,
    decoder: &mut Decoder<R>,
    info: &FffTiffImageInfo,
) -> Result<ImageBuffer, SilverTurnError> {
    let samples = info
        .samples_per_pixel
        .map(usize::from)
        .unwrap_or_else(|| color_type_channels(&info.color_type));
    if samples < 3 {
        return Err(SilverTurnError::UnsupportedFormat {
            reason: format!(
                "FFF planar RGB body requires at least 3 samples per pixel, got {samples}"
            ),
        });
    }
    let total_chunks =
        decoder
            .strip_count()
            .map_err(|error| SilverTurnError::UnsupportedFormat {
                reason: format!("FFF planar RGB body requires strip-based band chunks; {error}"),
            })? as usize;
    if total_chunks == 0 || total_chunks % samples != 0 {
        return Err(SilverTurnError::InvalidDimensions {
            width: info.width,
            height: info.height,
            reason: format!(
                "FFF planar RGB chunk count {} is not divisible by samples per pixel {}",
                total_chunks, samples
            ),
        });
    }

    log_fff_event(
        path,
        "fffPlanarDecode",
        &format!(
            "decoder_used=tiff_ifd planarConfiguration=2 samplesPerPixel={} strip_count={} strips_per_plane={}",
            samples,
            total_chunks,
            total_chunks / samples
        ),
    );

    let chunks_per_plane = total_chunks / samples;
    let mut image = ImageBuffer::new(info.width, info.height);
    for channel in 0..3 {
        let mut y_cursor = 0usize;
        for chunk_in_plane in 0..chunks_per_plane {
            let chunk_index = (channel * chunks_per_plane + chunk_in_plane) as u32;
            let (chunk_width, chunk_height) = decoder.chunk_data_dimensions(chunk_index);
            if chunk_width != info.width {
                return Err(SilverTurnError::InvalidDimensions {
                    width: info.width,
                    height: info.height,
                    reason: format!(
                        "FFF planar RGB strip width {} does not match image width {}",
                        chunk_width, info.width
                    ),
                });
            }
            let expected = chunk_width as usize * chunk_height as usize;
            match decoder
                .read_chunk(chunk_index)
                .map_err(SilverTurnError::TiffDecode)?
            {
                DecodingResult::U16(data) => copy_planar_chunk(
                    &mut image,
                    channel,
                    y_cursor,
                    chunk_width as usize,
                    chunk_height as usize,
                    data.len(),
                    |index| data[index] as f32 / 65535.0,
                )?,
                DecodingResult::U8(data) => copy_planar_chunk(
                    &mut image,
                    channel,
                    y_cursor,
                    chunk_width as usize,
                    chunk_height as usize,
                    data.len(),
                    |index| data[index] as f32 / 255.0,
                )?,
                DecodingResult::F32(data) => copy_planar_chunk(
                    &mut image,
                    channel,
                    y_cursor,
                    chunk_width as usize,
                    chunk_height as usize,
                    data.len(),
                    |index| data[index],
                )?,
                other => {
                    return Err(SilverTurnError::UnsupportedFormat {
                        reason: format!(
                            "FFF planar RGB chunk decoded to unsupported sample type {:?}",
                            other
                        ),
                    });
                }
            }
            if expected == 0 {
                return Err(SilverTurnError::InvalidDimensions {
                    width: info.width,
                    height: info.height,
                    reason: "FFF planar RGB chunk has zero samples".into(),
                });
            }
            y_cursor += chunk_height as usize;
        }
        if y_cursor != info.height as usize {
            return Err(SilverTurnError::InvalidDimensions {
                width: info.width,
                height: info.height,
                reason: format!(
                    "FFF planar RGB channel {} covered {} rows, expected {}",
                    channel, y_cursor, info.height
                ),
            });
        }
    }
    Ok(image)
}

fn copy_planar_chunk(
    image: &mut ImageBuffer,
    channel: usize,
    start_y: usize,
    chunk_width: usize,
    chunk_height: usize,
    sample_count: usize,
    mut sample_at: impl FnMut(usize) -> f32,
) -> Result<(), SilverTurnError> {
    let expected = chunk_width * chunk_height;
    if sample_count != expected {
        return Err(SilverTurnError::InvalidDimensions {
            width: image.width(),
            height: image.height(),
            reason: format!(
                "FFF planar RGB strip expected {} samples, got {}",
                expected, sample_count
            ),
        });
    }
    let image_width = image.width() as usize;
    let image_height = image.height() as usize;
    if start_y + chunk_height > image_height || chunk_width > image_width {
        return Err(SilverTurnError::InvalidDimensions {
            width: image.width(),
            height: image.height(),
            reason: "FFF planar RGB strip exceeds image bounds".into(),
        });
    }
    for row in 0..chunk_height {
        for x in 0..chunk_width {
            let source_index = row * chunk_width + x;
            let target_index = ((start_y + row) * image_width + x) * 3 + channel;
            image.data_mut()[target_index] = sample_at(source_index);
        }
    }
    Ok(())
}

fn image_from_fff_decoding_result(
    path: &Path,
    info: &FffTiffImageInfo,
    result: DecodingResult,
) -> Result<ImageBuffer, SilverTurnError> {
    let width = info.width;
    let height = info.height;
    match result {
        DecodingResult::U16(data) => image_from_samples_u16(path, info, &data),
        DecodingResult::U8(data) => image_from_samples_u8(path, info, &data),
        DecodingResult::F32(data) => image_from_samples_f32(path, info, &data),
        other => Err(SilverTurnError::UnsupportedFormat {
            reason: format!(
                "FFF body image {}x{} decoded to unsupported sample type {:?}",
                width, height, other
            ),
        }),
    }
}

fn image_from_samples_u16(
    _path: &Path,
    info: &FffTiffImageInfo,
    samples: &[u16],
) -> Result<ImageBuffer, SilverTurnError> {
    let pixel_count = info.width as usize * info.height as usize;
    if info.color_type.starts_with("RGB(") {
        if samples.len() != pixel_count * 3 {
            return invalid_fff_sample_len(info, samples.len(), pixel_count * 3);
        }
        Ok(ImageBuffer::from_u16(samples, info.width, info.height))
    } else if info.color_type.starts_with("RGBA(") || info.color_type.starts_with("GrayA(") {
        let channels = if info.color_type.starts_with("RGBA(") {
            4
        } else {
            2
        };
        if samples.len() != pixel_count * channels {
            return invalid_fff_sample_len(info, samples.len(), pixel_count * channels);
        }
        let mut rgb = Vec::with_capacity(pixel_count * 3);
        for pixel in samples.chunks_exact(channels) {
            if channels == 4 {
                rgb.extend_from_slice(&pixel[..3]);
            } else {
                rgb.extend_from_slice(&[pixel[0], pixel[0], pixel[0]]);
            }
        }
        Ok(ImageBuffer::from_u16(&rgb, info.width, info.height))
    } else if info.color_type.starts_with("Gray(") {
        if samples.len() != pixel_count {
            return invalid_fff_sample_len(info, samples.len(), pixel_count);
        }
        let mut rgb = Vec::with_capacity(pixel_count * 3);
        for value in samples {
            rgb.extend_from_slice(&[*value, *value, *value]);
        }
        Ok(ImageBuffer::from_u16(&rgb, info.width, info.height))
    } else {
        Err(SilverTurnError::UnsupportedFormat {
            reason: format!("unsupported FFF color type {}", info.color_type),
        })
    }
}

fn image_from_samples_u8(
    _path: &Path,
    info: &FffTiffImageInfo,
    samples: &[u8],
) -> Result<ImageBuffer, SilverTurnError> {
    let pixel_count = info.width as usize * info.height as usize;
    if info.color_type.starts_with("RGB(") {
        if samples.len() != pixel_count * 3 {
            return invalid_fff_sample_len(info, samples.len(), pixel_count * 3);
        }
        Ok(ImageBuffer::from_u8(samples, info.width, info.height))
    } else if info.color_type.starts_with("RGBA(") || info.color_type.starts_with("GrayA(") {
        let channels = if info.color_type.starts_with("RGBA(") {
            4
        } else {
            2
        };
        if samples.len() != pixel_count * channels {
            return invalid_fff_sample_len(info, samples.len(), pixel_count * channels);
        }
        let mut rgb = Vec::with_capacity(pixel_count * 3);
        for pixel in samples.chunks_exact(channels) {
            if channels == 4 {
                rgb.extend_from_slice(&pixel[..3]);
            } else {
                rgb.extend_from_slice(&[pixel[0], pixel[0], pixel[0]]);
            }
        }
        Ok(ImageBuffer::from_u8(&rgb, info.width, info.height))
    } else if info.color_type.starts_with("Gray(") {
        if samples.len() != pixel_count {
            return invalid_fff_sample_len(info, samples.len(), pixel_count);
        }
        let mut rgb = Vec::with_capacity(pixel_count * 3);
        for value in samples {
            rgb.extend_from_slice(&[*value, *value, *value]);
        }
        Ok(ImageBuffer::from_u8(&rgb, info.width, info.height))
    } else {
        Err(SilverTurnError::UnsupportedFormat {
            reason: format!("unsupported FFF color type {}", info.color_type),
        })
    }
}

fn image_from_samples_f32(
    _path: &Path,
    info: &FffTiffImageInfo,
    samples: &[f32],
) -> Result<ImageBuffer, SilverTurnError> {
    let pixel_count = info.width as usize * info.height as usize;
    let mut image = ImageBuffer::new(info.width, info.height);
    if info.color_type.starts_with("RGB(") {
        if samples.len() != pixel_count * 3 {
            return invalid_fff_sample_len(info, samples.len(), pixel_count * 3);
        }
        image.data_mut().copy_from_slice(samples);
    } else if info.color_type.starts_with("RGBA(") || info.color_type.starts_with("GrayA(") {
        let channels = if info.color_type.starts_with("RGBA(") {
            4
        } else {
            2
        };
        if samples.len() != pixel_count * channels {
            return invalid_fff_sample_len(info, samples.len(), pixel_count * channels);
        }
        for (source, target) in samples
            .chunks_exact(channels)
            .zip(image.data_mut().chunks_exact_mut(3))
        {
            if channels == 4 {
                target.copy_from_slice(&source[..3]);
            } else {
                target.copy_from_slice(&[source[0], source[0], source[0]]);
            }
        }
    } else if info.color_type.starts_with("Gray(") {
        if samples.len() != pixel_count {
            return invalid_fff_sample_len(info, samples.len(), pixel_count);
        }
        for (source, target) in samples.iter().zip(image.data_mut().chunks_exact_mut(3)) {
            target.copy_from_slice(&[*source, *source, *source]);
        }
    } else {
        return Err(SilverTurnError::UnsupportedFormat {
            reason: format!("unsupported FFF color type {}", info.color_type),
        });
    }
    Ok(image)
}

fn invalid_fff_sample_len<T>(
    info: &FffTiffImageInfo,
    actual: usize,
    expected: usize,
) -> Result<T, SilverTurnError> {
    Err(SilverTurnError::InvalidDimensions {
        width: info.width,
        height: info.height,
        reason: format!(
            "FFF body image expected {} samples for {}, got {}",
            expected, info.color_type, actual
        ),
    })
}

fn tiff_decode_limits(
    width: u32,
    height: u32,
    info: &FffTiffImageInfo,
) -> Result<Limits, SilverTurnError> {
    let channels = color_type_channels(&info.color_type).max(1) as u64;
    let bytes_per_sample = info
        .bits_per_sample
        .iter()
        .copied()
        .max()
        .unwrap_or(16)
        .max(8) as u64
        / 8;
    let decoded_bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(channels))
        .and_then(|samples| samples.checked_mul(bytes_per_sample.max(1)))
        .ok_or_else(|| SilverTurnError::InvalidDimensions {
            width,
            height,
            reason: "decoded FFF/TIFF size overflow".into(),
        })?;
    let decoded_bytes: usize =
        usize::try_from(decoded_bytes).map_err(|_| SilverTurnError::InvalidDimensions {
            width,
            height,
            reason: "decoded FFF/TIFF size exceeds platform limits".into(),
        })?;
    let mut limits = Limits::default();
    limits.decoding_buffer_size = limits.decoding_buffer_size.max(decoded_bytes);
    limits.intermediate_buffer_size = limits.intermediate_buffer_size.max(decoded_bytes);
    Ok(limits)
}

fn is_fff_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("fff"))
        .unwrap_or(false)
}

fn is_tiff_like_file(path: &Path) -> bool {
    let mut header = [0u8; 4];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && matches!(
            header,
            [b'I', b'I', 42, 0] | [b'M', b'M', 0, 42] | [b'I', b'I', 43, 0] | [b'M', b'M', 0, 43]
        )
}

fn tiff_byte_order_label(path: &Path) -> &'static str {
    let mut header = [0u8; 4];
    if File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_err()
    {
        return "unknown";
    }
    match header {
        [b'I', b'I', ..] => "little_endian",
        [b'M', b'M', ..] => "big_endian",
        _ => "unknown",
    }
}

fn fff_ifd_count(path: &Path) -> Option<usize> {
    inspect_fff_tiff_all_images(path)
        .ok()
        .map(|images| images.len())
}

fn fff_subtype_label(info: &FffTiffImageInfo) -> &'static str {
    let text = format!(
        "{} {} {}",
        info.make.as_deref().unwrap_or_default(),
        info.model.as_deref().unwrap_or_default(),
        info.software.as_deref().unwrap_or_default()
    )
    .to_ascii_lowercase();
    if text.contains("flextight") || text.contains("flexcolor") || text.contains("3f") {
        "Flextight 3F scanner FFF"
    } else if text.contains("hasselblad") || text.contains("phocus") {
        "Hasselblad camera FFF"
    } else {
        "unknown"
    }
}

fn color_type_channels(color_type: &str) -> usize {
    if color_type.starts_with("RGBA(") || color_type.starts_with("CMYK(") {
        4
    } else if color_type.starts_with("RGB(") || color_type.starts_with("YCbCr(") {
        3
    } else if color_type.starts_with("GrayA(") {
        2
    } else {
        1
    }
}

fn log_fff_image_samples(path: &Path, info: &FffTiffImageInfo, image: &ImageBuffer) {
    let (min_rgb, max_rgb) = image_channel_ranges(image);
    log_fff_event(
        path,
        "fffDecode",
        &format!(
            "decoder_used=tiff_ifd selected_image_index={} selected_image_reason=largest_body_image width={} height={} channels=3 bitsPerSample={:?} min_per_channel={:?} max_per_channel={:?} top_left_rgba={:?} center_rgba={:?} bottom_right_rgba={:?}",
            info.index,
            image.width(),
            image.height(),
            info.bits_per_sample,
            min_rgb,
            max_rgb,
            sample_image_rgba(image, 0, 0),
            sample_image_rgba(image, image.width() / 2, image.height() / 2),
            sample_image_rgba(
                image,
                image.width().saturating_sub(1),
                image.height().saturating_sub(1)
            )
        ),
    );
}

fn image_channel_ranges(image: &ImageBuffer) -> ([f32; 3], [f32; 3]) {
    let mut min_rgb = [f32::INFINITY; 3];
    let mut max_rgb = [f32::NEG_INFINITY; 3];
    for pixel in image.data().chunks_exact(3) {
        for channel in 0..3 {
            min_rgb[channel] = min_rgb[channel].min(pixel[channel]);
            max_rgb[channel] = max_rgb[channel].max(pixel[channel]);
        }
    }
    for channel in 0..3 {
        if !min_rgb[channel].is_finite() {
            min_rgb[channel] = 0.0;
        }
        if !max_rgb[channel].is_finite() {
            max_rgb[channel] = 0.0;
        }
    }
    (min_rgb, max_rgb)
}

fn sample_image_rgba(image: &ImageBuffer, x: u32, y: u32) -> [f32; 4] {
    if image.width() == 0 || image.height() == 0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let pixel = image.pixel(x.min(image.width() - 1), y.min(image.height() - 1));
    [pixel[0], pixel[1], pixel[2], 1.0]
}

fn log_fff_event(path: &Path, event: &str, detail: &str) {
    if !raw_trace_enabled() {
        return;
    }
    let file_size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    eprintln!(
        "silverturn::fff event={} file_path=\"{}\" file_size={} {}",
        event,
        path.display(),
        file_size,
        detail
    );
}

fn log_libraw_metadata(
    lr: *mut rsraw_sys::libraw_data_t,
    path: &Path,
    dcraw_process_called: bool,
    postprocess: Option<(bool, i32)>,
) {
    if !raw_trace_enabled() {
        return;
    }
    unsafe {
        let sizes = (*lr).sizes;
        let iparams = &(*lr).idata;
        let color = &(*lr).color;
        let version = cstr_ptr_to_string(rsraw_sys::libraw_version());
        let make = cchar_array_to_string(&iparams.make);
        let model = cchar_array_to_string(&iparams.model);
        let cdesc = cdesc_string(iparams).unwrap_or_else(|| "-".to_string());
        let has_icc = !color.profile.is_null() && color.profile_length > 0;
        let postprocess_detail = postprocess
            .map(|(half_size, user_qual)| {
                format!(
                    "half_size={} user_qual={} output_bps={} no_auto_bright={} output_color={} use_camera_wb={} use_camera_matrix={} gamma=({}, {})",
                    half_size,
                    user_qual,
                    (*lr).params.output_bps,
                    (*lr).params.no_auto_bright,
                    (*lr).params.output_color,
                    (*lr).params.use_camera_wb,
                    (*lr).params.use_camera_matrix,
                    (*lr).params.gamm[0],
                    (*lr).params.gamm[1]
                )
            })
            .unwrap_or_else(|| "postprocess_params=inspect_only".to_string());
        eprintln!(
            "silverturn::raw event=librawMetadata file_path=\"{}\" libraw_version=\"{}\" camera_make=\"{}\" camera_model=\"{}\" raw_width={} raw_height={} visible_width={} visible_height={} filters={} color_pattern=\"{}\" color_desc=\"{}\" black_level={} per_channel_black={:?} white_level={} cam_mul={:?} pre_mul={:?} rgb_cam={:?} icc_profile={} dcraw_process_called={} {}",
            path.display(),
            version,
            make,
            model,
            sizes.raw_width,
            sizes.raw_height,
            sizes.iwidth.max(sizes.width),
            sizes.iheight.max(sizes.height),
            iparams.filters,
            cdesc,
            cdesc,
            color.black,
            &color.cblack[..4],
            white_level(lr),
            color.cam_mul,
            color.pre_mul,
            color.rgb_cam,
            has_icc,
            dcraw_process_called,
            postprocess_detail
        );
    }
}

fn cstr_ptr_to_string(ptr: *const std::ffi::c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { std::ffi::CStr::from_ptr(ptr) }
        .to_string_lossy()
        .trim_end_matches('\0')
        .to_string()
}

fn cchar_array_to_string<const N: usize>(value: &[std::ffi::c_char; N]) -> String {
    let bytes: Vec<u8> = value
        .iter()
        .copied()
        .take_while(|byte| *byte != 0)
        .map(|byte| byte as u8)
        .collect();
    String::from_utf8_lossy(&bytes).to_string()
}

#[allow(clippy::too_many_arguments)]
fn cpu_bayer_sensor_proxy(
    mosaic: &[u16],
    raw_width: u32,
    raw_height: u32,
    active_area: Option<[u32; 4]>,
    cfa_filters: u32,
    cdesc: Option<[u8; 4]>,
    black_level: [f32; 4],
    white_level: f32,
) -> Result<ImageBuffer, SilverTurnError> {
    let spec = BayerSensorProxySpec {
        sensor_kind: RawSensorKind::Bayer,
        mosaic,
        raw_width,
        raw_height,
        active_area,
        cfa_filters: Some(cfa_filters),
        cdesc,
        black_level,
        white_level,
    };
    match build_bayer_sensor_proxy(&spec) {
        SensorProxyResult::Generated(mut image) => {
            image.metadata.decoder_mode = Some(DECODER_MODE_BAYER_SENSOR_PROXY_CPU.to_string());
            Ok(image)
        }
        SensorProxyResult::Fallback(reason) => Err(SilverTurnError::RawDecode(format!(
            "Bayer sensor proxy fallback: {reason:?}"
        ))),
    }
}

fn detect_sensor_kind(iparams: &rsraw_sys::libraw_iparams_t) -> RawSensorKind {
    if iparams.is_foveon != 0 {
        RawSensorKind::Unknown
    } else if iparams.colors <= 1 {
        RawSensorKind::Monochrome
    } else if iparams.filters == rsraw_sys::LIBRAW_XTRANS {
        RawSensorKind::XTrans
    } else if iparams.filters != 0 {
        RawSensorKind::Bayer
    } else {
        RawSensorKind::Unknown
    }
}

fn decoder_mode(sensor_kind: RawSensorKind, _has_raw_mosaic: bool) -> &'static str {
    match sensor_kind {
        RawSensorKind::Bayer => DECODER_MODE_BAYER_PROCESSED_RGB,
        RawSensorKind::XTrans => DECODER_MODE_XTRANS_FALLBACK,
        RawSensorKind::Monochrome => DECODER_MODE_MONO_FALLBACK,
        _ => DECODER_MODE_UNKNOWN_FALLBACK,
    }
}

fn black_levels(color: &rsraw_sys::libraw_colordata_t) -> [f32; 4] {
    let mut black = [color.black as f32; 4];
    for (index, value) in black.iter_mut().enumerate() {
        let channel = color.cblack[index] as f32;
        if channel > 0.0 {
            *value = channel;
        }
    }
    black
}

fn white_level(lr: *mut rsraw_sys::libraw_data_t) -> f32 {
    let maximum = unsafe { (*lr).color.maximum as f32 };
    if maximum > 0.0 {
        maximum
    } else {
        let maximum = unsafe { rsraw_sys::libraw_get_color_maximum(lr) as f32 };
        if maximum > 0.0 {
            maximum
        } else {
            65535.0
        }
    }
}

fn capture_wb(lr: *mut rsraw_sys::libraw_data_t) -> [f32; 3] {
    [
        unsafe { rsraw_sys::libraw_get_cam_mul(lr, 0) },
        unsafe { rsraw_sys::libraw_get_cam_mul(lr, 1) },
        unsafe { rsraw_sys::libraw_get_cam_mul(lr, 2) },
    ]
}

fn active_area(
    sizes: &rsraw_sys::libraw_image_sizes_t,
    raw_width: u32,
    raw_height: u32,
) -> Option<[u32; 4]> {
    let width = u32::from(sizes.iwidth.max(sizes.width));
    let height = u32::from(sizes.iheight.max(sizes.height));
    if width == 0 || height == 0 {
        None
    } else {
        Some([
            u32::from(sizes.left_margin).min(raw_width),
            u32::from(sizes.top_margin).min(raw_height),
            width.min(raw_width),
            height.min(raw_height),
        ])
    }
}

fn camera_to_rgb(color: &rsraw_sys::libraw_colordata_t) -> Option<[[f32; 3]; 3]> {
    collapse_rgb_cam_columns([
        [
            color.rgb_cam[0][0],
            color.rgb_cam[0][1],
            color.rgb_cam[0][2],
            color.rgb_cam[0][3],
        ],
        [
            color.rgb_cam[1][0],
            color.rgb_cam[1][1],
            color.rgb_cam[1][2],
            color.rgb_cam[1][3],
        ],
        [
            color.rgb_cam[2][0],
            color.rgb_cam[2][1],
            color.rgb_cam[2][2],
            color.rgb_cam[2][3],
        ],
    ])
}

fn collapse_rgb_cam_columns(matrix: [[f32; 4]; 3]) -> Option<[[f32; 3]; 3]> {
    let matrix = [
        [matrix[0][0], matrix[0][1] + matrix[0][3], matrix[0][2]],
        [matrix[1][0], matrix[1][1] + matrix[1][3], matrix[1][2]],
        [matrix[2][0], matrix[2][1] + matrix[2][3], matrix[2][2]],
    ];
    if matrix
        .iter()
        .flat_map(|row| row.iter())
        .any(|value| value.is_finite() && *value != 0.0)
    {
        Some(matrix)
    } else {
        None
    }
}

fn cdesc_string(iparams: &rsraw_sys::libraw_iparams_t) -> Option<String> {
    cdesc_bytes(iparams).map(|bytes| {
        bytes
            .iter()
            .copied()
            .filter(|value| *value != 0)
            .map(char::from)
            .collect()
    })
}

fn cdesc_bytes(iparams: &rsraw_sys::libraw_iparams_t) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut non_zero = false;
    for (index, value) in out.iter_mut().enumerate() {
        let byte = iparams.cdesc[index] as u8;
        if byte != 0 {
            non_zero = true;
        }
        *value = byte;
    }
    non_zero.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tiff::encoder::{colortype, TiffEncoder};

    #[test]
    fn collapse_rgb_cam_columns_folds_second_green_column() {
        let collapsed = collapse_rgb_cam_columns([
            [1.0, 0.4, 0.0, 0.6],
            [0.0, 0.25, 0.0, 0.75],
            [0.0, 0.2, 1.0, 0.3],
        ])
        .expect("matrix");

        assert_eq!(collapsed[0], [1.0, 1.0, 0.0]);
        assert_eq!(collapsed[1], [0.0, 1.0, 0.0]);
        assert_eq!(collapsed[2], [0.0, 0.5, 1.0]);
    }

    #[test]
    fn collapse_rgb_cam_columns_returns_none_for_empty_matrix() {
        assert!(collapse_rgb_cam_columns([[0.0; 4]; 3]).is_none());
    }

    #[test]
    fn decoder_mode_uses_processed_rgb_path_for_bayer_preview() {
        assert_eq!(
            decoder_mode(RawSensorKind::Bayer, true),
            DECODER_MODE_BAYER_PROCESSED_RGB
        );
        assert_eq!(
            decoder_mode(RawSensorKind::Bayer, false),
            DECODER_MODE_BAYER_PROCESSED_RGB
        );
    }

    #[test]
    fn fff_tiff_decode_path_selects_largest_body_and_keeps_16bit() {
        let path = temp_fff_path("silverturn_fff_body");
        {
            let file = File::create(&path).expect("create fixture");
            let mut encoder = TiffEncoder::new(file).expect("tiff encoder");
            let thumbnail: Vec<u8> = vec![230, 120, 80];
            encoder
                .write_image::<colortype::RGB8>(1, 1, &thumbnail)
                .expect("thumbnail ifd");
            let body: Vec<u16> = vec![65535, 0, 0, 0, 65535, 0, 0, 0, 65535, 65535, 65535, 65535];
            encoder
                .write_image::<colortype::RGB16>(2, 2, &body)
                .expect("body ifd");
        }

        let asset = inspect_raw_source(&path).expect("inspect FFF");
        assert_eq!(asset.width, 2);
        assert_eq!(asset.height, 2);
        assert_eq!(
            asset
                .raw_meta
                .as_ref()
                .map(|meta| meta.decoder_mode.as_str()),
            Some(DECODER_MODE_FFF_TIFF_RGB)
        );

        let image = read_raw_to_linear_rgb(&path).expect("decode FFF");
        assert_eq!(image.width(), 2);
        assert_eq!(image.height(), 2);
        assert_eq!(image.metadata.bit_depth, Some(16));
        assert_eq!(
            image.metadata.decoder_mode.as_deref(),
            Some(DECODER_MODE_FFF_TIFF_RGB)
        );
        assert_eq!(
            image.to_u16(),
            vec![65535, 0, 0, 0, 65535, 0, 0, 0, 65535, 65535, 65535, 65535]
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn fff_tiff_path_rejects_non_tiff_source_instead_of_succeeding_as_preview() {
        let path = temp_fff_path("silverturn_fff_unknown");
        std::fs::write(&path, b"not a tiff or 3f body").expect("write fixture");

        let error = inspect_fff_tiff_source(&path).expect_err("non-TIFF FFF should fail");
        let message = error.to_string();
        assert!(
            message.contains("not TIFF/3F-like") || message.contains("TIFF"),
            "{message}"
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn planar_chunk_copy_reconstructs_rgb_channels() {
        let mut image = ImageBuffer::new(2, 2);
        copy_planar_chunk(&mut image, 0, 0, 2, 2, 4, |index| {
            [1.0, 0.5, 0.25, 0.0][index]
        })
        .expect("red plane");
        copy_planar_chunk(&mut image, 1, 0, 2, 2, 4, |index| {
            [0.0, 0.25, 0.5, 1.0][index]
        })
        .expect("green plane");
        copy_planar_chunk(&mut image, 2, 0, 2, 2, 4, |index| {
            [0.25, 0.5, 0.75, 1.0][index]
        })
        .expect("blue plane");

        assert_eq!(
            image.to_u8(),
            vec![255, 0, 64, 128, 64, 128, 64, 128, 191, 0, 255, 255]
        );
    }

    fn temp_fff_path(prefix: &str) -> std::path::PathBuf {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("{prefix}_{}_{}.fff", std::process::id(), now))
    }
}
