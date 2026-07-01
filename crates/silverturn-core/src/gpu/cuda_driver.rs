use std::cell::RefCell;
use std::ffi::CStr;
use std::mem;
use std::os::raw::{c_char, c_int, c_uint, c_void};
use std::ptr;

use windows::core::PCSTR;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

use super::{
    classify_device, looks_like_high_performance_gpu, CudaAdapterIdentity, CudaStressTestResult,
    DensityMappingParams, GpuApiBackend, GpuDeviceInfo, GpuDeviceType, GpuSelectionConfig,
    GpuStressTestOptions, NeutralDensityParams, NoiseReductionParams, NormalizeBaseLogParams,
    RenderSrgbParams,
};

type CuResult = i32;
type CuDevice = i32;
type CuDevicePtr = u64;
type CuContext = *mut c_void;
type CuModule = *mut c_void;
type CuFunction = *mut c_void;
type CuStream = *mut c_void;
type CuEvent = *mut c_void;
type CuInit = unsafe extern "system" fn(c_uint) -> CuResult;
type CuDeviceGetCount = unsafe extern "system" fn(*mut c_int) -> CuResult;
type CuDeviceGet = unsafe extern "system" fn(*mut CuDevice, c_int) -> CuResult;
type CuDeviceGetName = unsafe extern "system" fn(*mut c_char, c_int, CuDevice) -> CuResult;
type CuDeviceTotalMemV2 = unsafe extern "system" fn(*mut usize, CuDevice) -> CuResult;
type CuCtxCreateV2 = unsafe extern "system" fn(*mut CuContext, c_uint, CuDevice) -> CuResult;
type CuCtxDestroyV2 = unsafe extern "system" fn(CuContext) -> CuResult;
type CuCtxSynchronize = unsafe extern "system" fn() -> CuResult;
type CuModuleLoadData = unsafe extern "system" fn(*mut CuModule, *const c_void) -> CuResult;
type CuModuleUnload = unsafe extern "system" fn(CuModule) -> CuResult;
type CuModuleGetFunction =
    unsafe extern "system" fn(*mut CuFunction, CuModule, *const c_char) -> CuResult;
type CuMemAllocV2 = unsafe extern "system" fn(*mut CuDevicePtr, usize) -> CuResult;
type CuMemFreeV2 = unsafe extern "system" fn(CuDevicePtr) -> CuResult;
type CuMemGetInfoV2 = unsafe extern "system" fn(*mut usize, *mut usize) -> CuResult;
type CuMemcpyHtoDV2 = unsafe extern "system" fn(CuDevicePtr, *const c_void, usize) -> CuResult;
type CuMemcpyDtoHV2 = unsafe extern "system" fn(*mut c_void, CuDevicePtr, usize) -> CuResult;
type CuDeviceGetUuid = unsafe extern "system" fn(*mut CudaUuid, CuDevice) -> CuResult;
type CuDeviceGetLuid = unsafe extern "system" fn(*mut c_char, *mut c_uint, CuDevice) -> CuResult;
type CuEventCreate = unsafe extern "system" fn(*mut CuEvent, c_uint) -> CuResult;
type CuEventDestroyV2 = unsafe extern "system" fn(CuEvent) -> CuResult;
type CuEventRecord = unsafe extern "system" fn(CuEvent, CuStream) -> CuResult;
type CuEventSynchronize = unsafe extern "system" fn(CuEvent) -> CuResult;
type CuEventElapsedTime = unsafe extern "system" fn(*mut f32, CuEvent, CuEvent) -> CuResult;
type CuLaunchKernel = unsafe extern "system" fn(
    CuFunction,
    c_uint,
    c_uint,
    c_uint,
    c_uint,
    c_uint,
    c_uint,
    c_uint,
    CuStream,
    *mut *mut c_void,
    *mut *mut c_void,
) -> CuResult;

const CUDA_SUCCESS: CuResult = 0;
const THREADS_PER_BLOCK: usize = 128;

#[repr(C)]
#[derive(Clone, Copy)]
struct CudaUuid {
    bytes: [u8; 16],
}

const IDENTITY_PTX: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry identity_rgba32f(
    .param .u64 input,
    .param .u64 output,
    .param .u32 len
)
{
    .reg .pred %p<2>;
    .reg .b32 %r<7>;
    .reg .b64 %rd<6>;
    .reg .f32 %f<5>;

    ld.param.u64 %rd1, [input];
    ld.param.u64 %rd2, [output];
    ld.param.u32 %r1, [len];
    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;

    mul.wide.u32 %rd3, %r5, 16;
    add.u64 %rd4, %rd1, %rd3;
    add.u64 %rd5, %rd2, %rd3;

    ld.global.f32 %f1, [%rd4+0];
    ld.global.f32 %f2, [%rd4+4];
    ld.global.f32 %f3, [%rd4+8];

    st.global.f32 [%rd5+0], %f1;
    st.global.f32 [%rd5+4], %f2;
    st.global.f32 [%rd5+8], %f3;
    mov.f32 %f4, 1.0;
    st.global.f32 [%rd5+12], %f4;

DONE:
    ret;
}
";

const NORMALIZE_BASE_LOG_PTX: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry normalize_base_log(
    .param .u64 input,
    .param .u64 output,
    .param .u32 len,
    .param .f32 black0,
    .param .f32 black1,
    .param .f32 black2,
    .param .f32 base0,
    .param .f32 base1,
    .param .f32 base2,
    .param .f32 gain0,
    .param .f32 gain1,
    .param .f32 gain2,
    .param .f32 chroma_gain,
    .param .f32 epsilon
)
{
    .reg .pred %p<2>;
    .reg .b32 %r<7>;
    .reg .b64 %rd<6>;
    .reg .f32 %f<38>;

    ld.param.u64 %rd1, [input];
    ld.param.u64 %rd2, [output];
    ld.param.u32 %r1, [len];
    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;

    mul.wide.u32 %rd3, %r5, 16;
    add.u64 %rd4, %rd1, %rd3;
    add.u64 %rd5, %rd2, %rd3;

    ld.global.f32 %f1, [%rd4+0];
    ld.global.f32 %f2, [%rd4+4];
    ld.global.f32 %f3, [%rd4+8];

    ld.param.f32 %f4, [black0];
    ld.param.f32 %f5, [black1];
    ld.param.f32 %f6, [black2];
    ld.param.f32 %f7, [base0];
    ld.param.f32 %f8, [base1];
    ld.param.f32 %f9, [base2];
    ld.param.f32 %f10, [gain0];
    ld.param.f32 %f11, [gain1];
    ld.param.f32 %f12, [gain2];
    ld.param.f32 %f13, [chroma_gain];
    ld.param.f32 %f14, [epsilon];

    sub.rn.f32 %f15, %f1, %f4;
    sub.rn.f32 %f16, %f2, %f5;
    sub.rn.f32 %f17, %f3, %f6;
    max.ftz.f32 %f15, %f15, %f14;
    max.ftz.f32 %f16, %f16, %f14;
    max.ftz.f32 %f17, %f17, %f14;
    max.ftz.f32 %f7, %f7, %f14;
    max.ftz.f32 %f8, %f8, %f14;
    max.ftz.f32 %f9, %f9, %f14;

    div.rn.f32 %f18, %f15, %f7;
    div.rn.f32 %f19, %f16, %f8;
    div.rn.f32 %f20, %f17, %f9;
    max.ftz.f32 %f18, %f18, %f14;
    max.ftz.f32 %f19, %f19, %f14;
    max.ftz.f32 %f20, %f20, %f14;

    lg2.approx.ftz.f32 %f21, %f18;
    lg2.approx.ftz.f32 %f22, %f19;
    lg2.approx.ftz.f32 %f23, %f20;
    mul.rn.f32 %f21, %f21, -0.30102999566;
    mul.rn.f32 %f22, %f22, -0.30102999566;
    mul.rn.f32 %f23, %f23, -0.30102999566;
    mul.rn.f32 %f21, %f21, %f10;
    mul.rn.f32 %f22, %f22, %f11;
    mul.rn.f32 %f23, %f23, %f12;

    mul.rn.f32 %f24, %f21, 0.2126;
    fma.rn.f32 %f24, %f22, 0.7152, %f24;
    fma.rn.f32 %f24, %f23, 0.0722, %f24;
    sub.rn.f32 %f25, %f21, %f24;
    sub.rn.f32 %f26, %f22, %f24;
    sub.rn.f32 %f27, %f23, %f24;
    fma.rn.f32 %f28, %f13, %f25, %f24;
    fma.rn.f32 %f29, %f13, %f26, %f24;
    fma.rn.f32 %f30, %f13, %f27, %f24;

    st.global.f32 [%rd5+0], %f28;
    st.global.f32 [%rd5+4], %f29;
    st.global.f32 [%rd5+8], %f30;
    mov.f32 %f31, 1.0;
    st.global.f32 [%rd5+12], %f31;

DONE:
    ret;
}
";

const DENSITY_MAPPING_PTX: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry density_mapping(
    .param .u64 input,
    .param .u64 output,
    .param .u32 len,
    .param .f32 black0,
    .param .f32 black1,
    .param .f32 black2,
    .param .f32 white0,
    .param .f32 white1,
    .param .f32 white2,
    .param .f32 epsilon
)
{
    .reg .pred %p<2>;
    .reg .b32 %r<7>;
    .reg .b64 %rd<6>;
    .reg .f32 %f<34>;

    ld.param.u64 %rd1, [input];
    ld.param.u64 %rd2, [output];
    ld.param.u32 %r1, [len];
    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;

    mul.wide.u32 %rd3, %r5, 16;
    add.u64 %rd4, %rd1, %rd3;
    add.u64 %rd5, %rd2, %rd3;

    ld.global.f32 %f1, [%rd4+0];
    ld.global.f32 %f2, [%rd4+4];
    ld.global.f32 %f3, [%rd4+8];

    ld.param.f32 %f4, [black0];
    ld.param.f32 %f5, [black1];
    ld.param.f32 %f6, [black2];
    ld.param.f32 %f7, [white0];
    ld.param.f32 %f8, [white1];
    ld.param.f32 %f9, [white2];
    ld.param.f32 %f10, [epsilon];

    sub.rn.f32 %f11, %f7, %f4;
    sub.rn.f32 %f12, %f8, %f5;
    sub.rn.f32 %f13, %f9, %f6;
    max.ftz.f32 %f11, %f11, %f10;
    max.ftz.f32 %f12, %f12, %f10;
    max.ftz.f32 %f13, %f13, %f10;

    sub.rn.f32 %f14, %f1, %f4;
    sub.rn.f32 %f15, %f2, %f5;
    sub.rn.f32 %f16, %f3, %f6;
    div.rn.f32 %f17, %f14, %f11;
    div.rn.f32 %f18, %f15, %f12;
    div.rn.f32 %f19, %f16, %f13;

    max.ftz.f32 %f17, %f17, 0.0;
    max.ftz.f32 %f18, %f18, 0.0;
    max.ftz.f32 %f19, %f19, 0.0;
    min.ftz.f32 %f17, %f17, 1.0;
    min.ftz.f32 %f18, %f18, 1.0;
    min.ftz.f32 %f19, %f19, 1.0;

    st.global.f32 [%rd5+0], %f17;
    st.global.f32 [%rd5+4], %f18;
    st.global.f32 [%rd5+8], %f19;
    mov.f32 %f20, 1.0;
    st.global.f32 [%rd5+12], %f20;

DONE:
    ret;
}
";

#[allow(dead_code)]
const RENDER_SRGB_PTX_LEGACY_UNUSED: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry render_srgb(
    .param .u64 input,
    .param .u64 output_linear,
    .param .u64 output_srgb,
    .param .u32 len,
    .param .u32 tone_curve_mode,
    .param .u32 gamut_mode,
    .param .f32 render_contrast,
    .param .f32 render_saturation,
    .param .f32 epsilon
)
{
    .reg .pred %p<12>;
    .reg .b32 %r<10>;
    .reg .b64 %rd<8>;
    .reg .f32 %f<90>;

    ld.param.u64 %rd1, [input];
    ld.param.u64 %rd2, [output_linear];
    ld.param.u64 %rd3, [output_srgb];
    ld.param.u32 %r1, [len];
    ld.param.u32 %r6, [tone_curve_mode];
    ld.param.u32 %r7, [gamut_mode];
    ld.param.f32 %f10, [render_contrast];
    ld.param.f32 %f11, [render_saturation];
    ld.param.f32 %f12, [epsilon];
    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;

    mul.wide.u32 %rd3, %r5, 16;
    add.u64 %rd4, %rd1, %rd3;
    add.u64 %rd5, %rd2, %rd3;
    add.u64 %rd6, %rd3, 0;
    add.u64 %rd6, %rd6, %rd3;
    add.u64 %rd6, %rd3, %rd3;
    add.u64 %rd6, %rd3, 0;
    add.u64 %rd6, %rd3, %rd3;
    add.u64 %rd6, %rd3, %rd3;
    add.u64 %rd6, %rd3, 0;
    add.u64 %rd6, %rd3, %rd3;
    add.u64 %rd6, %rd3, 0;
    add.u64 %rd6, %rd3, %rd3;
    add.u64 %rd6, %rd3, 0;
    add.u64 %rd6, %rd3, %rd3;
    add.u64 %rd6, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd6, %rd2, %rd3;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;
    add.u64 %rd7, %rd3, %rd3;
    add.u64 %rd7, %rd3, 0;

    ld.global.f32 %f1, [%rd4+0];
    ld.global.f32 %f2, [%rd4+4];
    ld.global.f32 %f3, [%rd4+8];

    max.ftz.f32 %f1, %f1, 0.0;
    max.ftz.f32 %f2, %f2, 0.0;
    max.ftz.f32 %f3, %f3, 0.0;
    min.ftz.f32 %f1, %f1, 1.0;
    min.ftz.f32 %f2, %f2, 1.0;
    min.ftz.f32 %f3, %f3, 1.0;

    setp.le.f32 %p2, %f1, 0.0031308;
    @%p2 bra R_LINEAR;
    lg2.approx.ftz.f32 %f11, %f1;
    mul.rn.f32 %f11, %f11, 0.4166666667;
    ex2.approx.ftz.f32 %f11, %f11;
    fma.rn.f32 %f21, %f11, 1.055, -0.055;
    bra R_DONE;
R_LINEAR:
    mul.rn.f32 %f21, %f1, 12.92;
R_DONE:

    setp.le.f32 %p3, %f2, 0.0031308;
    @%p3 bra G_LINEAR;
    lg2.approx.ftz.f32 %f12, %f2;
    mul.rn.f32 %f12, %f12, 0.4166666667;
    ex2.approx.ftz.f32 %f12, %f12;
    fma.rn.f32 %f22, %f12, 1.055, -0.055;
    bra G_DONE;
G_LINEAR:
    mul.rn.f32 %f22, %f2, 12.92;
G_DONE:

    setp.le.f32 %p4, %f3, 0.0031308;
    @%p4 bra B_LINEAR;
    lg2.approx.ftz.f32 %f13, %f3;
    mul.rn.f32 %f13, %f13, 0.4166666667;
    ex2.approx.ftz.f32 %f13, %f13;
    fma.rn.f32 %f23, %f13, 1.055, -0.055;
    bra B_DONE;
B_LINEAR:
    mul.rn.f32 %f23, %f3, 12.92;
B_DONE:

    max.ftz.f32 %f21, %f21, 0.0;
    max.ftz.f32 %f22, %f22, 0.0;
    max.ftz.f32 %f23, %f23, 0.0;
    min.ftz.f32 %f21, %f21, 1.0;
    min.ftz.f32 %f22, %f22, 1.0;
    min.ftz.f32 %f23, %f23, 1.0;

    st.global.f32 [%rd5+0], %f21;
    st.global.f32 [%rd5+4], %f22;
    st.global.f32 [%rd5+8], %f23;
    mov.f32 %f24, 1.0;
    st.global.f32 [%rd5+12], %f24;

DONE:
    ret;
}
";

const RENDER_SRGB_PTX: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry render_srgb(
    .param .u64 input,
    .param .u64 output_linear,
    .param .u64 output_srgb,
    .param .u32 len,
    .param .u32 tone_curve_mode,
    .param .u32 gamut_mode,
    .param .f32 render_contrast,
    .param .f32 render_saturation,
    .param .f32 epsilon
)
{
    .reg .pred %p<12>;
    .reg .b32 %r<10>;
    .reg .b64 %rd<8>;
    .reg .f32 %f<90>;

    ld.param.u64 %rd1, [input];
    ld.param.u64 %rd2, [output_linear];
    ld.param.u64 %rd3, [output_srgb];
    ld.param.u32 %r1, [len];
    ld.param.u32 %r6, [tone_curve_mode];
    ld.param.u32 %r7, [gamut_mode];
    ld.param.f32 %f10, [render_contrast];
    ld.param.f32 %f11, [render_saturation];
    ld.param.f32 %f12, [epsilon];

    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;

    mul.wide.u32 %rd4, %r5, 16;
    add.u64 %rd5, %rd1, %rd4;
    add.u64 %rd6, %rd2, %rd4;
    add.u64 %rd7, %rd3, %rd4;

    ld.global.f32 %f1, [%rd5+0];
    ld.global.f32 %f2, [%rd5+4];
    ld.global.f32 %f3, [%rd5+8];

    max.ftz.f32 %f12, %f12, 0.0000001;
    max.ftz.f32 %f11, %f11, 0.0;
    min.ftz.f32 %f11, %f11, 4.0;

    mul.rn.f32 %f4, %f1, 0.2126;
    fma.rn.f32 %f4, %f2, 0.7152, %f4;
    fma.rn.f32 %f4, %f3, 0.0722, %f4;
    max.ftz.f32 %f5, %f4, 0.0;
    min.ftz.f32 %f5, %f5, 1.0;
    mov.f32 %f20, %f5;

    setp.eq.u32 %p2, %r6, 1;
    @%p2 bra TONE_LINEAR;
    setp.eq.u32 %p3, %r6, 2;
    @%p3 bra TONE_LOGIT;
    bra TONE_DONE;

TONE_LINEAR:
    sub.rn.f32 %f21, %f5, 0.5;
    fma.rn.f32 %f20, %f10, %f21, 0.5;
    max.ftz.f32 %f20, %f20, 0.0;
    min.ftz.f32 %f20, %f20, 1.0;
    bra TONE_DONE;

TONE_LOGIT:
    sub.rn.f32 %f22, 1.0, %f12;
    min.ftz.f32 %f23, %f5, %f22;
    max.ftz.f32 %f23, %f23, %f12;
    sub.rn.f32 %f24, 1.0, %f23;
    div.rn.f32 %f25, %f24, %f23;
    max.ftz.f32 %f25, %f25, %f12;
    lg2.approx.ftz.f32 %f26, %f25;
    mul.rn.f32 %f26, %f26, %f10;
    ex2.approx.ftz.f32 %f27, %f26;
    add.rn.f32 %f27, %f27, 1.0;
    div.rn.f32 %f20, 1.0, %f27;

TONE_DONE:
    mov.f32 %f30, 0.0;
    setp.gt.f32 %p4, %f4, %f12;
    @%p4 div.rn.f32 %f30, %f20, %f4;
    mul.rn.f32 %f31, %f1, %f30;
    mul.rn.f32 %f32, %f2, %f30;
    mul.rn.f32 %f33, %f3, %f30;

    mul.rn.f32 %f34, %f31, 0.2126;
    fma.rn.f32 %f34, %f32, 0.7152, %f34;
    fma.rn.f32 %f34, %f33, 0.0722, %f34;
    sub.rn.f32 %f35, %f31, %f34;
    sub.rn.f32 %f36, %f32, %f34;
    sub.rn.f32 %f37, %f33, %f34;
    fma.rn.f32 %f40, %f11, %f35, %f34;
    fma.rn.f32 %f41, %f11, %f36, %f34;
    fma.rn.f32 %f42, %f11, %f37, %f34;

    setp.eq.u32 %p5, %r7, 0;
    @%p5 bra MAP_CLIP;
    setp.lt.f32 %p5, %f40, 0.0;
    @%p5 bra MAP_DESAT;
    setp.gt.f32 %p5, %f40, 1.0;
    @%p5 bra MAP_DESAT;
    setp.lt.f32 %p5, %f41, 0.0;
    @%p5 bra MAP_DESAT;
    setp.gt.f32 %p5, %f41, 1.0;
    @%p5 bra MAP_DESAT;
    setp.lt.f32 %p5, %f42, 0.0;
    @%p5 bra MAP_DESAT;
    setp.gt.f32 %p5, %f42, 1.0;
    @%p5 bra MAP_DESAT;
    mov.f32 %f70, %f40;
    mov.f32 %f71, %f41;
    mov.f32 %f72, %f42;
    bra MAP_DONE;

MAP_CLIP:
    max.ftz.f32 %f70, %f40, 0.0;
    max.ftz.f32 %f71, %f41, 0.0;
    max.ftz.f32 %f72, %f42, 0.0;
    min.ftz.f32 %f70, %f70, 1.0;
    min.ftz.f32 %f71, %f71, 1.0;
    min.ftz.f32 %f72, %f72, 1.0;
    bra MAP_DONE;

MAP_DESAT:
    mul.rn.f32 %f50, %f40, 0.2126;
    fma.rn.f32 %f50, %f41, 0.7152, %f50;
    fma.rn.f32 %f50, %f42, 0.0722, %f50;
    max.ftz.f32 %f50, %f50, 0.0;
    min.ftz.f32 %f50, %f50, 1.0;
    sub.rn.f32 %f51, %f40, %f50;
    sub.rn.f32 %f52, %f41, %f50;
    sub.rn.f32 %f53, %f42, %f50;
    mov.f32 %f54, 1.0;
    neg.f32 %f55, %f12;

    setp.gt.f32 %p6, %f51, %f12;
    @%p6 bra CH0_POS;
    setp.lt.f32 %p7, %f51, %f55;
    @%p7 bra CH0_NEG;
    bra CH1;
CH0_POS:
    sub.rn.f32 %f60, 1.0, %f50;
    div.rn.f32 %f61, %f60, %f51;
    min.ftz.f32 %f54, %f54, %f61;
    bra CH1;
CH0_NEG:
    neg.f32 %f60, %f50;
    div.rn.f32 %f61, %f60, %f51;
    min.ftz.f32 %f54, %f54, %f61;

CH1:
    setp.gt.f32 %p6, %f52, %f12;
    @%p6 bra CH1_POS;
    setp.lt.f32 %p7, %f52, %f55;
    @%p7 bra CH1_NEG;
    bra CH2;
CH1_POS:
    sub.rn.f32 %f60, 1.0, %f50;
    div.rn.f32 %f61, %f60, %f52;
    min.ftz.f32 %f54, %f54, %f61;
    bra CH2;
CH1_NEG:
    neg.f32 %f60, %f50;
    div.rn.f32 %f61, %f60, %f52;
    min.ftz.f32 %f54, %f54, %f61;

CH2:
    setp.gt.f32 %p6, %f53, %f12;
    @%p6 bra CH2_POS;
    setp.lt.f32 %p7, %f53, %f55;
    @%p7 bra CH2_NEG;
    bra DESAT_APPLY;
CH2_POS:
    sub.rn.f32 %f60, 1.0, %f50;
    div.rn.f32 %f61, %f60, %f53;
    min.ftz.f32 %f54, %f54, %f61;
    bra DESAT_APPLY;
CH2_NEG:
    neg.f32 %f60, %f50;
    div.rn.f32 %f61, %f60, %f53;
    min.ftz.f32 %f54, %f54, %f61;

DESAT_APPLY:
    max.ftz.f32 %f54, %f54, 0.0;
    min.ftz.f32 %f54, %f54, 1.0;
    fma.rn.f32 %f70, %f54, %f51, %f50;
    fma.rn.f32 %f71, %f54, %f52, %f50;
    fma.rn.f32 %f72, %f54, %f53, %f50;
    max.ftz.f32 %f70, %f70, 0.0;
    max.ftz.f32 %f71, %f71, 0.0;
    max.ftz.f32 %f72, %f72, 0.0;
    min.ftz.f32 %f70, %f70, 1.0;
    min.ftz.f32 %f71, %f71, 1.0;
    min.ftz.f32 %f72, %f72, 1.0;

MAP_DONE:
    st.global.f32 [%rd6+0], %f70;
    st.global.f32 [%rd6+4], %f71;
    st.global.f32 [%rd6+8], %f72;
    mov.f32 %f73, 1.0;
    st.global.f32 [%rd6+12], %f73;

    setp.le.f32 %p8, %f70, 0.0031308;
    @%p8 bra R_LINEAR;
    lg2.approx.ftz.f32 %f80, %f70;
    mul.rn.f32 %f80, %f80, 0.4166666667;
    ex2.approx.ftz.f32 %f80, %f80;
    fma.rn.f32 %f80, %f80, 1.055, -0.055;
    bra R_DONE;
R_LINEAR:
    mul.rn.f32 %f80, %f70, 12.92;
R_DONE:

    setp.le.f32 %p9, %f71, 0.0031308;
    @%p9 bra G_LINEAR;
    lg2.approx.ftz.f32 %f81, %f71;
    mul.rn.f32 %f81, %f81, 0.4166666667;
    ex2.approx.ftz.f32 %f81, %f81;
    fma.rn.f32 %f81, %f81, 1.055, -0.055;
    bra G_DONE;
G_LINEAR:
    mul.rn.f32 %f81, %f71, 12.92;
G_DONE:

    setp.le.f32 %p10, %f72, 0.0031308;
    @%p10 bra B_LINEAR;
    lg2.approx.ftz.f32 %f82, %f72;
    mul.rn.f32 %f82, %f82, 0.4166666667;
    ex2.approx.ftz.f32 %f82, %f82;
    fma.rn.f32 %f82, %f82, 1.055, -0.055;
    bra B_DONE;
B_LINEAR:
    mul.rn.f32 %f82, %f72, 12.92;
B_DONE:

    max.ftz.f32 %f80, %f80, 0.0;
    max.ftz.f32 %f81, %f81, 0.0;
    max.ftz.f32 %f82, %f82, 0.0;
    min.ftz.f32 %f80, %f80, 1.0;
    min.ftz.f32 %f81, %f81, 1.0;
    min.ftz.f32 %f82, %f82, 1.0;
    st.global.f32 [%rd7+0], %f80;
    st.global.f32 [%rd7+4], %f81;
    st.global.f32 [%rd7+8], %f82;
    st.global.f32 [%rd7+12], %f73;

DONE:
    ret;
}
";

const DISPLAY_SRGB_PTX: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry display_srgb(
    .param .u64 input,
    .param .u64 output,
    .param .u32 len,
    .param .u32 input_color_space
)
{
    .reg .pred %p<10>;
    .reg .b32 %r<8>;
    .reg .b64 %rd<6>;
    .reg .f32 %f<40>;

    ld.param.u64 %rd1, [input];
    ld.param.u64 %rd2, [output];
    ld.param.u32 %r1, [len];
    ld.param.u32 %r6, [input_color_space];

    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;

    mul.wide.u32 %rd3, %r5, 16;
    add.u64 %rd4, %rd1, %rd3;
    add.u64 %rd5, %rd2, %rd3;

    ld.global.f32 %f1, [%rd4+0];
    ld.global.f32 %f2, [%rd4+4];
    ld.global.f32 %f3, [%rd4+8];

    setp.eq.u32 %p2, %r6, 1;
    @%p2 bra REC2020_TO_SRGB;

    mov.f32 %f10, %f1;
    mov.f32 %f11, %f2;
    mov.f32 %f12, %f3;
    bra MATRIX_DONE;

REC2020_TO_SRGB:
    mul.rn.f32 %f10, %f1, 1.660491;
    fma.rn.f32 %f10, %f2, -0.5876411, %f10;
    fma.rn.f32 %f10, %f3, -0.07284987, %f10;
    mul.rn.f32 %f11, %f1, -0.12455047;
    fma.rn.f32 %f11, %f2, 1.1328999, %f11;
    fma.rn.f32 %f11, %f3, -0.008349423, %f11;
    mul.rn.f32 %f12, %f1, -0.018150762;
    fma.rn.f32 %f12, %f2, -0.1005789, %f12;
    fma.rn.f32 %f12, %f3, 1.1187297, %f12;

MATRIX_DONE:
    setp.le.f32 %p3, %f10, 0.0031308;
    @%p3 bra R_LINEAR;
    lg2.approx.ftz.f32 %f20, %f10;
    mul.rn.f32 %f20, %f20, 0.4166666667;
    ex2.approx.ftz.f32 %f20, %f20;
    fma.rn.f32 %f20, %f20, 1.055, -0.055;
    bra R_DONE;
R_LINEAR:
    mul.rn.f32 %f20, %f10, 12.92;
R_DONE:

    setp.le.f32 %p4, %f11, 0.0031308;
    @%p4 bra G_LINEAR;
    lg2.approx.ftz.f32 %f21, %f11;
    mul.rn.f32 %f21, %f21, 0.4166666667;
    ex2.approx.ftz.f32 %f21, %f21;
    fma.rn.f32 %f21, %f21, 1.055, -0.055;
    bra G_DONE;
G_LINEAR:
    mul.rn.f32 %f21, %f11, 12.92;
G_DONE:

    setp.le.f32 %p5, %f12, 0.0031308;
    @%p5 bra B_LINEAR;
    lg2.approx.ftz.f32 %f22, %f12;
    mul.rn.f32 %f22, %f22, 0.4166666667;
    ex2.approx.ftz.f32 %f22, %f22;
    fma.rn.f32 %f22, %f22, 1.055, -0.055;
    bra B_DONE;
B_LINEAR:
    mul.rn.f32 %f22, %f12, 12.92;
B_DONE:

    max.ftz.f32 %f20, %f20, 0.0;
    max.ftz.f32 %f21, %f21, 0.0;
    max.ftz.f32 %f22, %f22, 0.0;
    min.ftz.f32 %f20, %f20, 1.0;
    min.ftz.f32 %f21, %f21, 1.0;
    min.ftz.f32 %f22, %f22, 1.0;

    st.global.f32 [%rd5+0], %f20;
    st.global.f32 [%rd5+4], %f21;
    st.global.f32 [%rd5+8], %f22;
    mov.f32 %f23, 1.0;
    st.global.f32 [%rd5+12], %f23;

DONE:
    ret;
}
";

const NEUTRAL_DENSITY_PTX: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry neutral_density(
    .param .u64 input,
    .param .u64 output,
    .param .u32 len,
    .param .f32 base_r,
    .param .f32 base_g,
    .param .f32 base_b,
    .param .f32 black_r,
    .param .f32 black_g,
    .param .f32 black_b,
    .param .f32 white_r,
    .param .f32 white_g,
    .param .f32 white_b,
    .param .f32 gain_r,
    .param .f32 gain_g,
    .param .f32 gain_b,
    .param .f32 soft_shoulder,
    .param .f32 epsilon
)
{
    .reg .pred %p<40>;
    .reg .b32 %r<8>;
    .reg .b64 %rd<6>;
    .reg .f32 %f<130>;

    ld.param.u64 %rd1, [input];
    ld.param.u64 %rd2, [output];
    ld.param.u32 %r1, [len];
    ld.param.f32 %f4, [base_r];
    ld.param.f32 %f5, [base_g];
    ld.param.f32 %f6, [base_b];
    ld.param.f32 %f7, [black_r];
    ld.param.f32 %f8, [black_g];
    ld.param.f32 %f9, [black_b];
    ld.param.f32 %f10, [white_r];
    ld.param.f32 %f11, [white_g];
    ld.param.f32 %f12, [white_b];
    ld.param.f32 %f13, [gain_r];
    ld.param.f32 %f14, [gain_g];
    ld.param.f32 %f15, [gain_b];
    ld.param.f32 %f16, [soft_shoulder];
    ld.param.f32 %f17, [epsilon];

    max.ftz.f32 %f17, %f17, 0.0000001;
    max.ftz.f32 %f18, %f16, 0.0;
    min.ftz.f32 %f18, %f18, 1.0;
    max.ftz.f32 %f4, %f4, %f17;
    max.ftz.f32 %f5, %f5, %f17;
    max.ftz.f32 %f6, %f6, %f17;

    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;

    mul.wide.u32 %rd3, %r5, 16;
    add.u64 %rd4, %rd1, %rd3;
    add.u64 %rd5, %rd2, %rd3;

    ld.global.f32 %f1, [%rd4+0];
    ld.global.f32 %f2, [%rd4+4];
    ld.global.f32 %f3, [%rd4+8];

    max.ftz.f32 %f30, %f1, 0.0;
    min.ftz.f32 %f30, %f30, 1.0;
    div.rn.f32 %f31, %f30, %f4;
    max.ftz.f32 %f31, %f31, %f17;
    min.ftz.f32 %f31, %f31, 1.0;
    lg2.approx.ftz.f32 %f32, %f31;
    mul.rn.f32 %f32, %f32, -0.30102999566;
    sub.rn.f32 %f33, %f10, %f7;
    max.ftz.f32 %f33, %f33, 0.0001;
    sub.rn.f32 %f34, %f32, %f7;
    div.rn.f32 %f34, %f34, %f33;
    setp.le.f32 %p2, %f16, 0.0;
    @%p2 mov.f32 %f35, %f34;
    @%p2 bra R_SOFT_DONE;
    setp.lt.f32 %p3, %f34, 0.0;
    @%p3 bra R_SOFT_NEG;
    setp.gt.f32 %p4, %f34, 1.0;
    @%p4 bra R_SOFT_POS;
    mov.f32 %f35, %f34;
    bra R_SOFT_DONE;
R_SOFT_NEG:
    neg.f32 %f36, %f34;
    mul.rn.f32 %f36, %f36, %f16;
    mul.rn.f32 %f36, %f36, 4.0;
    add.rn.f32 %f36, %f36, 1.0;
    div.rn.f32 %f35, %f34, %f36;
    bra R_SOFT_DONE;
R_SOFT_POS:
    sub.rn.f32 %f36, %f34, 1.0;
    mul.rn.f32 %f37, %f36, %f16;
    mul.rn.f32 %f37, %f37, 4.0;
    add.rn.f32 %f37, %f37, 1.0;
    div.rn.f32 %f37, %f36, %f37;
    add.rn.f32 %f35, %f37, 1.0;
R_SOFT_DONE:
    max.ftz.f32 %f35, %f35, 0.0;
    min.ftz.f32 %f35, %f35, 1.0;
    mul.rn.f32 %f35, %f35, %f13;
    max.ftz.f32 %f35, %f35, 0.0;
    min.ftz.f32 %f35, %f35, 1.0;
    mul.rn.f32 %f36, %f35, %f35;
    neg.f32 %f37, %f35;
    fma.rn.f32 %f37, %f37, 2.0, 3.0;
    mul.rn.f32 %f36, %f36, %f37;
    mul.rn.f32 %f38, %f35, 0.72;
    fma.rn.f32 %f38, %f36, 0.28, %f38;
    setp.le.f32 %p5, %f18, 0.0;
    @%p5 bra R_TONE_DONE;
    setp.le.f32 %p6, %f38, 0.78;
    @%p6 bra R_TONE_DONE;
    sub.rn.f32 %f39, %f38, 0.78;
    div.rn.f32 %f39, %f39, 0.22;
    neg.f32 %f39, %f39;
    mul.rn.f32 %f39, %f39, 1.44269504089;
    ex2.approx.ftz.f32 %f39, %f39;
    sub.rn.f32 %f39, 1.0, %f39;
    fma.rn.f32 %f39, %f39, 0.22, 0.78;
    sub.rn.f32 %f40, 1.0, %f18;
    mul.rn.f32 %f41, %f38, %f40;
    fma.rn.f32 %f38, %f39, %f18, %f41;
R_TONE_DONE:
    max.ftz.f32 %f20, %f38, 0.0;
    min.ftz.f32 %f20, %f20, 1.0;

    max.ftz.f32 %f50, %f2, 0.0;
    min.ftz.f32 %f50, %f50, 1.0;
    div.rn.f32 %f51, %f50, %f5;
    max.ftz.f32 %f51, %f51, %f17;
    min.ftz.f32 %f51, %f51, 1.0;
    lg2.approx.ftz.f32 %f52, %f51;
    mul.rn.f32 %f52, %f52, -0.30102999566;
    sub.rn.f32 %f53, %f11, %f8;
    max.ftz.f32 %f53, %f53, 0.0001;
    sub.rn.f32 %f54, %f52, %f8;
    div.rn.f32 %f54, %f54, %f53;
    setp.le.f32 %p7, %f16, 0.0;
    @%p7 mov.f32 %f55, %f54;
    @%p7 bra G_SOFT_DONE;
    setp.lt.f32 %p8, %f54, 0.0;
    @%p8 bra G_SOFT_NEG;
    setp.gt.f32 %p9, %f54, 1.0;
    @%p9 bra G_SOFT_POS;
    mov.f32 %f55, %f54;
    bra G_SOFT_DONE;
G_SOFT_NEG:
    neg.f32 %f56, %f54;
    mul.rn.f32 %f56, %f56, %f16;
    mul.rn.f32 %f56, %f56, 4.0;
    add.rn.f32 %f56, %f56, 1.0;
    div.rn.f32 %f55, %f54, %f56;
    bra G_SOFT_DONE;
G_SOFT_POS:
    sub.rn.f32 %f56, %f54, 1.0;
    mul.rn.f32 %f57, %f56, %f16;
    mul.rn.f32 %f57, %f57, 4.0;
    add.rn.f32 %f57, %f57, 1.0;
    div.rn.f32 %f57, %f56, %f57;
    add.rn.f32 %f55, %f57, 1.0;
G_SOFT_DONE:
    max.ftz.f32 %f55, %f55, 0.0;
    min.ftz.f32 %f55, %f55, 1.0;
    mul.rn.f32 %f55, %f55, %f14;
    max.ftz.f32 %f55, %f55, 0.0;
    min.ftz.f32 %f55, %f55, 1.0;
    mul.rn.f32 %f56, %f55, %f55;
    neg.f32 %f57, %f55;
    fma.rn.f32 %f57, %f57, 2.0, 3.0;
    mul.rn.f32 %f56, %f56, %f57;
    mul.rn.f32 %f58, %f55, 0.72;
    fma.rn.f32 %f58, %f56, 0.28, %f58;
    setp.le.f32 %p10, %f18, 0.0;
    @%p10 bra G_TONE_DONE;
    setp.le.f32 %p11, %f58, 0.78;
    @%p11 bra G_TONE_DONE;
    sub.rn.f32 %f59, %f58, 0.78;
    div.rn.f32 %f59, %f59, 0.22;
    neg.f32 %f59, %f59;
    mul.rn.f32 %f59, %f59, 1.44269504089;
    ex2.approx.ftz.f32 %f59, %f59;
    sub.rn.f32 %f59, 1.0, %f59;
    fma.rn.f32 %f59, %f59, 0.22, 0.78;
    sub.rn.f32 %f60, 1.0, %f18;
    mul.rn.f32 %f61, %f58, %f60;
    fma.rn.f32 %f58, %f59, %f18, %f61;
G_TONE_DONE:
    max.ftz.f32 %f21, %f58, 0.0;
    min.ftz.f32 %f21, %f21, 1.0;

    max.ftz.f32 %f70, %f3, 0.0;
    min.ftz.f32 %f70, %f70, 1.0;
    div.rn.f32 %f71, %f70, %f6;
    max.ftz.f32 %f71, %f71, %f17;
    min.ftz.f32 %f71, %f71, 1.0;
    lg2.approx.ftz.f32 %f72, %f71;
    mul.rn.f32 %f72, %f72, -0.30102999566;
    sub.rn.f32 %f73, %f12, %f9;
    max.ftz.f32 %f73, %f73, 0.0001;
    sub.rn.f32 %f74, %f72, %f9;
    div.rn.f32 %f74, %f74, %f73;
    setp.le.f32 %p12, %f16, 0.0;
    @%p12 mov.f32 %f75, %f74;
    @%p12 bra B_SOFT_DONE;
    setp.lt.f32 %p13, %f74, 0.0;
    @%p13 bra B_SOFT_NEG;
    setp.gt.f32 %p14, %f74, 1.0;
    @%p14 bra B_SOFT_POS;
    mov.f32 %f75, %f74;
    bra B_SOFT_DONE;
B_SOFT_NEG:
    neg.f32 %f76, %f74;
    mul.rn.f32 %f76, %f76, %f16;
    mul.rn.f32 %f76, %f76, 4.0;
    add.rn.f32 %f76, %f76, 1.0;
    div.rn.f32 %f75, %f74, %f76;
    bra B_SOFT_DONE;
B_SOFT_POS:
    sub.rn.f32 %f76, %f74, 1.0;
    mul.rn.f32 %f77, %f76, %f16;
    mul.rn.f32 %f77, %f77, 4.0;
    add.rn.f32 %f77, %f77, 1.0;
    div.rn.f32 %f77, %f76, %f77;
    add.rn.f32 %f75, %f77, 1.0;
B_SOFT_DONE:
    max.ftz.f32 %f75, %f75, 0.0;
    min.ftz.f32 %f75, %f75, 1.0;
    mul.rn.f32 %f75, %f75, %f15;
    max.ftz.f32 %f75, %f75, 0.0;
    min.ftz.f32 %f75, %f75, 1.0;
    mul.rn.f32 %f76, %f75, %f75;
    neg.f32 %f77, %f75;
    fma.rn.f32 %f77, %f77, 2.0, 3.0;
    mul.rn.f32 %f76, %f76, %f77;
    mul.rn.f32 %f78, %f75, 0.72;
    fma.rn.f32 %f78, %f76, 0.28, %f78;
    setp.le.f32 %p15, %f18, 0.0;
    @%p15 bra B_TONE_DONE;
    setp.le.f32 %p16, %f78, 0.78;
    @%p16 bra B_TONE_DONE;
    sub.rn.f32 %f79, %f78, 0.78;
    div.rn.f32 %f79, %f79, 0.22;
    neg.f32 %f79, %f79;
    mul.rn.f32 %f79, %f79, 1.44269504089;
    ex2.approx.ftz.f32 %f79, %f79;
    sub.rn.f32 %f79, 1.0, %f79;
    fma.rn.f32 %f79, %f79, 0.22, 0.78;
    sub.rn.f32 %f80, 1.0, %f18;
    mul.rn.f32 %f81, %f78, %f80;
    fma.rn.f32 %f78, %f79, %f18, %f81;
B_TONE_DONE:
    max.ftz.f32 %f22, %f78, 0.0;
    min.ftz.f32 %f22, %f22, 1.0;

    mul.rn.f32 %f90, %f20, 0.2126;
    fma.rn.f32 %f90, %f21, 0.7152, %f90;
    fma.rn.f32 %f90, %f22, 0.0722, %f90;
    max.ftz.f32 %f90, %f90, 0.0;
    min.ftz.f32 %f90, %f90, 1.0;
    setp.le.f32 %p17, %f90, 0.78;
    @%p17 bra STORE;
    max.ftz.f32 %f91, %f20, %f21;
    max.ftz.f32 %f91, %f91, %f22;
    min.ftz.f32 %f92, %f20, %f21;
    min.ftz.f32 %f92, %f92, %f22;
    sub.rn.f32 %f93, %f91, %f92;
    max.ftz.f32 %f93, %f93, 0.0;
    setp.ge.f32 %p18, %f93, 0.42;
    @%p18 bra STORE;
    sub.rn.f32 %f94, %f90, 0.78;
    div.rn.f32 %f94, %f94, 0.18;
    max.ftz.f32 %f94, %f94, 0.0;
    min.ftz.f32 %f94, %f94, 1.0;
    mul.rn.f32 %f95, %f94, %f94;
    neg.f32 %f96, %f94;
    fma.rn.f32 %f96, %f96, 2.0, 3.0;
    mul.rn.f32 %f94, %f95, %f96;
    sub.rn.f32 %f97, %f93, 0.16;
    div.rn.f32 %f97, %f97, 0.26;
    max.ftz.f32 %f97, %f97, 0.0;
    min.ftz.f32 %f97, %f97, 1.0;
    mul.rn.f32 %f98, %f97, %f97;
    neg.f32 %f99, %f97;
    fma.rn.f32 %f99, %f99, 2.0, 3.0;
    mul.rn.f32 %f97, %f98, %f99;
    sub.rn.f32 %f97, 1.0, %f97;
    mul.rn.f32 %f100, %f94, %f97;
    mul.rn.f32 %f100, %f100, 0.9;
    min.ftz.f32 %f100, %f100, 0.9;
    max.ftz.f32 %f100, %f100, 0.0;
    sub.rn.f32 %f101, 1.0, %f100;
    mul.rn.f32 %f20, %f20, %f101;
    fma.rn.f32 %f20, %f90, %f100, %f20;
    mul.rn.f32 %f21, %f21, %f101;
    fma.rn.f32 %f21, %f90, %f100, %f21;
    mul.rn.f32 %f22, %f22, %f101;
    fma.rn.f32 %f22, %f90, %f100, %f22;
    max.ftz.f32 %f20, %f20, 0.0;
    max.ftz.f32 %f21, %f21, 0.0;
    max.ftz.f32 %f22, %f22, 0.0;
    min.ftz.f32 %f20, %f20, 1.0;
    min.ftz.f32 %f21, %f21, 1.0;
    min.ftz.f32 %f22, %f22, 1.0;

STORE:
    st.global.f32 [%rd5+0], %f20;
    st.global.f32 [%rd5+4], %f21;
    st.global.f32 [%rd5+8], %f22;
    mov.f32 %f23, 1.0;
    st.global.f32 [%rd5+12], %f23;

DONE:
    ret;
}
";

const BAYER_PROXY_PTX: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry bayer_proxy(
    .param .u64 mosaic,
    .param .u64 output,
    .param .u32 output_count,
    .param .u32 raw_width,
    .param .u32 raw_height,
    .param .u32 active_left,
    .param .u32 active_top,
    .param .u32 proxy_width,
    .param .u32 proxy_height,
    .param .u32 cfa_filters,
    .param .f32 black0,
    .param .f32 black1,
    .param .f32 black2,
    .param .f32 black3,
    .param .f32 white_level,
    .param .u32 cfa_to_rgb_packed
)
{
    .reg .pred %p<24>;
    .reg .b32 %r<90>;
    .reg .b64 %rd<8>;
    .reg .f32 %f<45>;

    ld.param.u64 %rd1, [mosaic];
    ld.param.u64 %rd2, [output];
    ld.param.u32 %r1, [output_count];
    ld.param.u32 %r10, [raw_width];
    ld.param.u32 %r11, [raw_height];
    ld.param.u32 %r12, [active_left];
    ld.param.u32 %r13, [active_top];
    ld.param.u32 %r14, [proxy_width];
    ld.param.u32 %r15, [proxy_height];
    ld.param.u32 %r16, [cfa_filters];
    ld.param.f32 %f20, [black0];
    ld.param.f32 %f21, [black1];
    ld.param.f32 %f22, [black2];
    ld.param.f32 %f23, [black3];
    ld.param.f32 %f24, [white_level];
    ld.param.u32 %r17, [cfa_to_rgb_packed];

    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;
    setp.eq.u32 %p2, %r14, 0;
    @%p2 bra DONE;
    setp.eq.u32 %p3, %r15, 0;
    @%p3 bra DONE;

    rem.u32 %r20, %r5, %r14;
    div.u32 %r21, %r5, %r14;
    shl.b32 %r22, %r20, 1;
    add.u32 %r22, %r22, %r12;
    shl.b32 %r23, %r21, 1;
    add.u32 %r23, %r23, %r13;

    mov.f32 %f1, 0.0;
    mov.f32 %f2, 0.0;
    mov.f32 %f3, 0.0;
    mov.f32 %f4, 0.0;
    mov.f32 %f5, 0.0;
    mov.f32 %f6, 0.0;
    mov.f32 %f7, 0.0;
    mov.f32 %f8, 0.0;

    // sample 0,0
    mov.u32 %r30, %r22;
    mov.u32 %r31, %r23;
    bra SAMPLE;
AFTER_SAMPLE0:
    // sample 1,0
    add.u32 %r30, %r22, 1;
    mov.u32 %r31, %r23;
    bra SAMPLE;
AFTER_SAMPLE1:
    // sample 0,1
    mov.u32 %r30, %r22;
    add.u32 %r31, %r23, 1;
    bra SAMPLE;
AFTER_SAMPLE2:
    // sample 1,1
    add.u32 %r30, %r22, 1;
    add.u32 %r31, %r23, 1;
    bra SAMPLE;
AFTER_SAMPLE3:
    setp.gt.f32 %p10, %f4, 0.0;
    @%p10 div.rn.f32 %f10, %f1, %f4;
    @!%p10 div.rn.f32 %f10, %f7, %f8;
    setp.gt.f32 %p11, %f5, 0.0;
    @%p11 div.rn.f32 %f11, %f2, %f5;
    @!%p11 div.rn.f32 %f11, %f7, %f8;
    setp.gt.f32 %p12, %f6, 0.0;
    @%p12 div.rn.f32 %f12, %f3, %f6;
    @!%p12 div.rn.f32 %f12, %f7, %f8;
    max.ftz.f32 %f10, %f10, 0.0;
    max.ftz.f32 %f11, %f11, 0.0;
    max.ftz.f32 %f12, %f12, 0.0;
    min.ftz.f32 %f10, %f10, 1.0;
    min.ftz.f32 %f11, %f11, 1.0;
    min.ftz.f32 %f12, %f12, 1.0;

    mul.wide.u32 %rd6, %r5, 16;
    add.u64 %rd7, %rd2, %rd6;
    st.global.f32 [%rd7+0], %f10;
    st.global.f32 [%rd7+4], %f11;
    st.global.f32 [%rd7+8], %f12;
    mov.f32 %f13, 1.0;
    st.global.f32 [%rd7+12], %f13;
    bra DONE;

SAMPLE:
    setp.ge.u32 %p13, %r30, %r10;
    @%p13 bra SAMPLE_RETURN;
    setp.ge.u32 %p14, %r31, %r11;
    @%p14 bra SAMPLE_RETURN;
    mul.lo.u32 %r32, %r31, %r10;
    add.u32 %r32, %r32, %r30;
    mul.wide.u32 %rd3, %r32, 4;
    add.u64 %rd4, %rd1, %rd3;
    ld.global.u32 %r33, [%rd4];

    shl.b32 %r34, %r31, 1;
    and.b32 %r34, %r34, 14;
    and.b32 %r35, %r30, 1;
    add.u32 %r34, %r34, %r35;
    shl.b32 %r34, %r34, 1;
    shr.u32 %r36, %r16, %r34;
    and.b32 %r36, %r36, 3;

    setp.eq.u32 %p15, %r36, 0;
    @%p15 mov.f32 %f25, %f20;
    setp.eq.u32 %p16, %r36, 1;
    @%p16 mov.f32 %f25, %f21;
    setp.eq.u32 %p17, %r36, 2;
    @%p17 mov.f32 %f25, %f22;
    setp.eq.u32 %p18, %r36, 3;
    @%p18 mov.f32 %f25, %f23;
    add.rn.f32 %f26, %f25, 1.0;
    max.ftz.f32 %f26, %f24, %f26;
    sub.rn.f32 %f26, %f26, %f25;
    cvt.rn.f32.u32 %f27, %r33;
    sub.rn.f32 %f27, %f27, %f25;
    div.rn.f32 %f27, %f27, %f26;
    max.ftz.f32 %f27, %f27, 0.0;
    min.ftz.f32 %f27, %f27, 1.0;

    add.rn.f32 %f7, %f7, %f27;
    add.rn.f32 %f8, %f8, 1.0;

    shl.b32 %r37, %r36, 3;
    shr.u32 %r38, %r17, %r37;
    and.b32 %r38, %r38, 255;
    setp.eq.u32 %p19, %r38, 0;
    @%p19 add.rn.f32 %f1, %f1, %f27;
    @%p19 add.rn.f32 %f4, %f4, 1.0;
    setp.eq.u32 %p20, %r38, 1;
    @%p20 add.rn.f32 %f2, %f2, %f27;
    @%p20 add.rn.f32 %f5, %f5, 1.0;
    setp.eq.u32 %p21, %r38, 2;
    @%p21 add.rn.f32 %f3, %f3, %f27;
    @%p21 add.rn.f32 %f6, %f6, 1.0;

SAMPLE_RETURN:
    setp.eq.u32 %p22, %r30, %r22;
    setp.eq.u32 %p23, %r31, %r23;
    and.pred %p22, %p22, %p23;
    @%p22 bra AFTER_SAMPLE0;
    add.u32 %r39, %r22, 1;
    setp.eq.u32 %p22, %r30, %r39;
    setp.eq.u32 %p23, %r31, %r23;
    and.pred %p22, %p22, %p23;
    @%p22 bra AFTER_SAMPLE1;
    add.u32 %r40, %r23, 1;
    setp.eq.u32 %p22, %r30, %r22;
    setp.eq.u32 %p23, %r31, %r40;
    and.pred %p22, %p22, %p23;
    @%p22 bra AFTER_SAMPLE2;
    bra AFTER_SAMPLE3;

DONE:
    ret;
}
";

const NOISE_REDUCTION_PTX: &CStr = c"
.version 6.4
.target sm_50
.address_size 64

.visible .entry noise_reduction(
    .param .u64 input,
    .param .u64 output,
    .param .u32 len,
    .param .u32 width,
    .param .u32 height,
    .param .u32 radius_param,
    .param .f32 luma_strength_param,
    .param .f32 chroma_strength_param,
    .param .f32 spatial_sigma_param,
    .param .f32 range_sigma_param,
    .param .f32 edge_protection_param,
    .param .f32 epsilon_param
)
{
    .reg .pred %p<20>;
    .reg .b32 %r<80>;
    .reg .b64 %rd<10>;
    .reg .f32 %f<90>;

    ld.param.u64 %rd1, [input];
    ld.param.u64 %rd2, [output];
    ld.param.u32 %r1, [len];
    ld.param.u32 %r10, [width];
    ld.param.u32 %r11, [height];
    ld.param.u32 %r12, [radius_param];

    mov.u32 %r2, %ctaid.x;
    mov.u32 %r3, %ntid.x;
    mov.u32 %r4, %tid.x;
    mad.lo.u32 %r5, %r2, %r3, %r4;
    setp.ge.u32 %p1, %r5, %r1;
    @%p1 bra DONE;

    mul.wide.u32 %rd3, %r5, 16;
    add.u64 %rd4, %rd1, %rd3;
    add.u64 %rd5, %rd2, %rd3;

    ld.global.f32 %f1, [%rd4+0];
    ld.global.f32 %f2, [%rd4+4];
    ld.global.f32 %f3, [%rd4+8];
    max.ftz.f32 %f1, %f1, 0.0;
    max.ftz.f32 %f2, %f2, 0.0;
    max.ftz.f32 %f3, %f3, 0.0;
    min.ftz.f32 %f1, %f1, 1.0;
    min.ftz.f32 %f2, %f2, 1.0;
    min.ftz.f32 %f3, %f3, 1.0;

    min.u32 %r13, %r12, 5;
    ld.param.f32 %f4, [luma_strength_param];
    ld.param.f32 %f5, [chroma_strength_param];
    ld.param.f32 %f6, [spatial_sigma_param];
    ld.param.f32 %f7, [range_sigma_param];
    ld.param.f32 %f8, [edge_protection_param];
    ld.param.f32 %f9, [epsilon_param];
    max.ftz.f32 %f4, %f4, 0.0;
    max.ftz.f32 %f5, %f5, 0.0;
    min.ftz.f32 %f4, %f4, 1.0;
    min.ftz.f32 %f5, %f5, 1.0;
    max.ftz.f32 %f6, %f6, 0.25;
    max.ftz.f32 %f7, %f7, 0.005;
    max.ftz.f32 %f8, %f8, 0.0;
    max.ftz.f32 %f9, %f9, 0.0000001;

    setp.eq.u32 %p2, %r13, 0;
    @%p2 bra PASS;
    add.rn.f32 %f10, %f4, %f5;
    setp.le.f32 %p3, %f10, 0.0;
    @%p3 bra PASS;

    rem.u32 %r14, %r5, %r10;
    div.u32 %r15, %r5, %r10;
    sub.u32 %r16, %r10, 1;
    sub.u32 %r17, %r11, 1;

    mul.rn.f32 %f11, %f1, 0.2126;
    fma.rn.f32 %f11, %f2, 0.7152, %f11;
    fma.rn.f32 %f11, %f3, 0.0722, %f11;

    // left luma
    add.s32 %r20, %r14, -1;
    max.s32 %r20, %r20, 0;
    mul.lo.u32 %r21, %r15, %r10;
    add.u32 %r21, %r21, %r20;
    mul.wide.u32 %rd6, %r21, 16;
    add.u64 %rd6, %rd1, %rd6;
    ld.global.f32 %f12, [%rd6+0];
    ld.global.f32 %f13, [%rd6+4];
    ld.global.f32 %f14, [%rd6+8];
    mul.rn.f32 %f15, %f12, 0.2126;
    fma.rn.f32 %f15, %f13, 0.7152, %f15;
    fma.rn.f32 %f15, %f14, 0.0722, %f15;

    // right luma
    add.u32 %r22, %r14, 1;
    min.u32 %r22, %r22, %r16;
    mul.lo.u32 %r23, %r15, %r10;
    add.u32 %r23, %r23, %r22;
    mul.wide.u32 %rd6, %r23, 16;
    add.u64 %rd6, %rd1, %rd6;
    ld.global.f32 %f16, [%rd6+0];
    ld.global.f32 %f17, [%rd6+4];
    ld.global.f32 %f18, [%rd6+8];
    mul.rn.f32 %f19, %f16, 0.2126;
    fma.rn.f32 %f19, %f17, 0.7152, %f19;
    fma.rn.f32 %f19, %f18, 0.0722, %f19;

    // up luma
    add.s32 %r24, %r15, -1;
    max.s32 %r24, %r24, 0;
    mul.lo.u32 %r25, %r24, %r10;
    add.u32 %r25, %r25, %r14;
    mul.wide.u32 %rd6, %r25, 16;
    add.u64 %rd6, %rd1, %rd6;
    ld.global.f32 %f20, [%rd6+0];
    ld.global.f32 %f21, [%rd6+4];
    ld.global.f32 %f22, [%rd6+8];
    mul.rn.f32 %f23, %f20, 0.2126;
    fma.rn.f32 %f23, %f21, 0.7152, %f23;
    fma.rn.f32 %f23, %f22, 0.0722, %f23;

    // down luma
    add.u32 %r26, %r15, 1;
    min.u32 %r26, %r26, %r17;
    mul.lo.u32 %r27, %r26, %r10;
    add.u32 %r27, %r27, %r14;
    mul.wide.u32 %rd6, %r27, 16;
    add.u64 %rd6, %rd1, %rd6;
    ld.global.f32 %f24, [%rd6+0];
    ld.global.f32 %f25, [%rd6+4];
    ld.global.f32 %f26, [%rd6+8];
    mul.rn.f32 %f27, %f24, 0.2126;
    fma.rn.f32 %f27, %f25, 0.7152, %f27;
    fma.rn.f32 %f27, %f26, 0.0722, %f27;

    sub.rn.f32 %f28, %f19, %f15;
    sub.rn.f32 %f29, %f27, %f23;
    mul.rn.f32 %f30, %f28, %f28;
    fma.rn.f32 %f30, %f29, %f29, %f30;
    sqrt.rn.f32 %f30, %f30;
    mul.rn.f32 %f31, %f8, %f30;
    mul.rn.f32 %f31, %f31, 24.0;
    add.rn.f32 %f31, %f31, 1.0;
    div.rn.f32 %f31, 1.0, %f31;
    max.ftz.f32 %f31, %f31, 0.0;
    min.ftz.f32 %f31, %f31, 1.0;
    mul.rn.f32 %f32, %f4, %f31;
    mul.rn.f32 %f33, %f5, %f31;

    mul.rn.f32 %f34, %f6, %f6;
    mul.rn.f32 %f34, %f34, 2.0;
    div.rn.f32 %f34, 1.0, %f34;
    mul.rn.f32 %f35, %f7, %f7;
    mul.rn.f32 %f35, %f35, 2.0;
    div.rn.f32 %f35, 1.0, %f35;

    mov.f32 %f40, 0.0; // weight_sum
    mov.f32 %f41, 0.0; // y_sum
    mov.f32 %f42, 0.0; // cr_sum
    mov.f32 %f43, 0.0; // cg_sum
    mov.f32 %f44, 0.0; // cb_sum
    neg.s32 %r30, %r13;
    mov.s32 %r31, %r30;

OY_LOOP:
    setp.gt.s32 %p4, %r31, %r13;
    @%p4 bra END_LOOPS;
    mov.s32 %r32, %r30;
OX_LOOP:
    setp.gt.s32 %p5, %r32, %r13;
    @%p5 bra NEXT_OY;

    add.s32 %r33, %r14, %r32;
    max.s32 %r33, %r33, 0;
    min.u32 %r33, %r33, %r16;
    add.s32 %r34, %r15, %r31;
    max.s32 %r34, %r34, 0;
    min.u32 %r34, %r34, %r17;
    mul.lo.u32 %r35, %r34, %r10;
    add.u32 %r35, %r35, %r33;
    mul.wide.u32 %rd7, %r35, 16;
    add.u64 %rd7, %rd1, %rd7;
    ld.global.f32 %f45, [%rd7+0];
    ld.global.f32 %f46, [%rd7+4];
    ld.global.f32 %f47, [%rd7+8];
    max.ftz.f32 %f45, %f45, 0.0;
    max.ftz.f32 %f46, %f46, 0.0;
    max.ftz.f32 %f47, %f47, 0.0;
    min.ftz.f32 %f45, %f45, 1.0;
    min.ftz.f32 %f46, %f46, 1.0;
    min.ftz.f32 %f47, %f47, 1.0;
    mul.rn.f32 %f48, %f45, 0.2126;
    fma.rn.f32 %f48, %f46, 0.7152, %f48;
    fma.rn.f32 %f48, %f47, 0.0722, %f48;

    mul.lo.s32 %r36, %r32, %r32;
    mul.lo.s32 %r37, %r31, %r31;
    add.s32 %r38, %r36, %r37;
    cvt.rn.f32.s32 %f49, %r38;
    sub.rn.f32 %f50, %f11, %f48;
    mul.rn.f32 %f51, %f50, %f50;
    mul.rn.f32 %f52, %f49, %f34;
    neg.f32 %f52, %f52;
    neg.f32 %f78, %f35;
    fma.rn.f32 %f52, %f51, %f78, %f52;
    mul.rn.f32 %f52, %f52, 1.44269504089;
    ex2.approx.ftz.f32 %f53, %f52;

    add.rn.f32 %f40, %f40, %f53;
    fma.rn.f32 %f41, %f48, %f53, %f41;
    sub.rn.f32 %f54, %f45, %f48;
    sub.rn.f32 %f55, %f46, %f48;
    sub.rn.f32 %f56, %f47, %f48;
    fma.rn.f32 %f42, %f54, %f53, %f42;
    fma.rn.f32 %f43, %f55, %f53, %f43;
    fma.rn.f32 %f44, %f56, %f53, %f44;

    add.s32 %r32, %r32, 1;
    bra OX_LOOP;
NEXT_OY:
    add.s32 %r31, %r31, 1;
    bra OY_LOOP;

END_LOOPS:
    max.ftz.f32 %f40, %f40, %f9;
    div.rn.f32 %f57, 1.0, %f40;
    mul.rn.f32 %f58, %f41, %f57;
    sub.rn.f32 %f59, %f58, %f11;
    fma.rn.f32 %f60, %f32, %f59, %f11;

    sub.rn.f32 %f61, %f1, %f11;
    sub.rn.f32 %f62, %f2, %f11;
    sub.rn.f32 %f63, %f3, %f11;
    mul.rn.f32 %f64, %f42, %f57;
    mul.rn.f32 %f65, %f43, %f57;
    mul.rn.f32 %f66, %f44, %f57;
    sub.rn.f32 %f67, %f64, %f61;
    sub.rn.f32 %f68, %f65, %f62;
    sub.rn.f32 %f69, %f66, %f63;
    fma.rn.f32 %f70, %f33, %f67, %f61;
    fma.rn.f32 %f71, %f33, %f68, %f62;
    fma.rn.f32 %f72, %f33, %f69, %f63;

    add.rn.f32 %f73, %f60, %f70;
    add.rn.f32 %f74, %f60, %f71;
    add.rn.f32 %f75, %f60, %f72;
    max.ftz.f32 %f73, %f73, 0.0;
    max.ftz.f32 %f74, %f74, 0.0;
    max.ftz.f32 %f75, %f75, 0.0;
    min.ftz.f32 %f73, %f73, 1.0;
    min.ftz.f32 %f74, %f74, 1.0;
    min.ftz.f32 %f75, %f75, 1.0;

    st.global.f32 [%rd5+0], %f73;
    st.global.f32 [%rd5+4], %f74;
    st.global.f32 [%rd5+8], %f75;
    mov.f32 %f76, 1.0;
    st.global.f32 [%rd5+12], %f76;
    bra DONE;

PASS:
    st.global.f32 [%rd5+0], %f1;
    st.global.f32 [%rd5+4], %f2;
    st.global.f32 [%rd5+8], %f3;
    mov.f32 %f77, 1.0;
    st.global.f32 [%rd5+12], %f77;

DONE:
    ret;
}
";

struct CudaDevice {
    ordinal: c_int,
    info: GpuDeviceInfo,
    identity: CudaAdapterIdentity,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct CudaMemoryInfo {
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct CudaProductionTrace {
    pub identity: Option<CudaAdapterIdentity>,
    pub memory_before: CudaMemoryInfo,
    pub memory_after: CudaMemoryInfo,
    pub gpu_elapsed_ms: Option<f32>,
    pub cpu_upload_ms: Option<f64>,
    pub cpu_submit_sync_ms: Option<f64>,
    pub cpu_readback_ms: Option<f64>,
    pub upload_bytes: u64,
    pub readback_bytes: u64,
    pub device_bytes: u64,
    pub intermediate_readback_count: u32,
    pub kernel_count: u32,
    pub cache_used: bool,
    pub smoke_wrapper_used: bool,
    pub device_resident_chain_used: bool,
}

pub(super) struct CudaCachedPipelineOutput {
    pub device: GpuDeviceInfo,
    pub p_gamut_mapped: Vec<[f32; 4]>,
    pub final_srgb: Vec<[f32; 4]>,
    pub trace: CudaProductionTrace,
}

struct CudaDriver {
    module: HMODULE,
    cu_init: CuInit,
    cu_device_get_count: CuDeviceGetCount,
    cu_device_get: CuDeviceGet,
    cu_device_get_name: CuDeviceGetName,
    cu_device_total_mem: CuDeviceTotalMemV2,
    cu_ctx_create: CuCtxCreateV2,
    cu_ctx_destroy: CuCtxDestroyV2,
    cu_ctx_synchronize: CuCtxSynchronize,
    cu_module_load_data: CuModuleLoadData,
    cu_module_unload: CuModuleUnload,
    cu_module_get_function: CuModuleGetFunction,
    cu_mem_alloc: CuMemAllocV2,
    cu_mem_free: CuMemFreeV2,
    cu_mem_get_info: Option<CuMemGetInfoV2>,
    cu_memcpy_htod: CuMemcpyHtoDV2,
    cu_memcpy_dtoh: CuMemcpyDtoHV2,
    cu_device_get_uuid: Option<CuDeviceGetUuid>,
    cu_device_get_luid: Option<CuDeviceGetLuid>,
    cu_event_create: Option<CuEventCreate>,
    cu_event_destroy: Option<CuEventDestroyV2>,
    cu_event_record: Option<CuEventRecord>,
    cu_event_synchronize: Option<CuEventSynchronize>,
    cu_event_elapsed_time: Option<CuEventElapsedTime>,
    cu_launch_kernel: CuLaunchKernel,
}

impl Drop for CudaDriver {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.module) };
    }
}

impl CudaDriver {
    unsafe fn load() -> Result<Self, &'static str> {
        let module = LoadLibraryA(PCSTR(c"nvcuda.dll".as_ptr().cast()))
            .map_err(|_| "nvcuda.dll could not be loaded")?;
        Ok(Self {
            module,
            cu_init: load_symbol(module, c"cuInit").ok_or("cuInit was not found")?,
            cu_device_get_count: load_symbol(module, c"cuDeviceGetCount")
                .ok_or("cuDeviceGetCount was not found")?,
            cu_device_get: load_symbol(module, c"cuDeviceGet")
                .ok_or("cuDeviceGet was not found")?,
            cu_device_get_name: load_symbol(module, c"cuDeviceGetName")
                .ok_or("cuDeviceGetName was not found")?,
            cu_device_total_mem: load_symbol(module, c"cuDeviceTotalMem_v2")
                .ok_or("cuDeviceTotalMem_v2 was not found")?,
            cu_ctx_create: load_symbol(module, c"cuCtxCreate_v2")
                .ok_or("cuCtxCreate_v2 was not found")?,
            cu_ctx_destroy: load_symbol(module, c"cuCtxDestroy_v2")
                .ok_or("cuCtxDestroy_v2 was not found")?,
            cu_ctx_synchronize: load_symbol(module, c"cuCtxSynchronize")
                .ok_or("cuCtxSynchronize was not found")?,
            cu_module_load_data: load_symbol(module, c"cuModuleLoadData")
                .ok_or("cuModuleLoadData was not found")?,
            cu_module_unload: load_symbol(module, c"cuModuleUnload")
                .ok_or("cuModuleUnload was not found")?,
            cu_module_get_function: load_symbol(module, c"cuModuleGetFunction")
                .ok_or("cuModuleGetFunction was not found")?,
            cu_mem_alloc: load_symbol(module, c"cuMemAlloc_v2")
                .ok_or("cuMemAlloc_v2 was not found")?,
            cu_mem_free: load_symbol(module, c"cuMemFree_v2")
                .ok_or("cuMemFree_v2 was not found")?,
            cu_mem_get_info: load_symbol(module, c"cuMemGetInfo_v2"),
            cu_memcpy_htod: load_symbol(module, c"cuMemcpyHtoD_v2")
                .ok_or("cuMemcpyHtoD_v2 was not found")?,
            cu_memcpy_dtoh: load_symbol(module, c"cuMemcpyDtoH_v2")
                .ok_or("cuMemcpyDtoH_v2 was not found")?,
            cu_device_get_uuid: load_symbol(module, c"cuDeviceGetUuid"),
            cu_device_get_luid: load_symbol(module, c"cuDeviceGetLuid"),
            cu_event_create: load_symbol(module, c"cuEventCreate"),
            cu_event_destroy: load_symbol(module, c"cuEventDestroy_v2"),
            cu_event_record: load_symbol(module, c"cuEventRecord"),
            cu_event_synchronize: load_symbol(module, c"cuEventSynchronize"),
            cu_event_elapsed_time: load_symbol(module, c"cuEventElapsedTime"),
            cu_launch_kernel: load_symbol(module, c"cuLaunchKernel")
                .ok_or("cuLaunchKernel was not found")?,
        })
    }
}

thread_local! {
    static CUDA_PIPELINE_CACHE: RefCell<Option<CudaPipelineCache>> = RefCell::new(None);
}

struct CudaModuleFunction {
    module: CuModule,
    function: CuFunction,
}

struct CudaFunctionSet {
    identity: CudaModuleFunction,
    normalize_base_log: CudaModuleFunction,
    density_mapping: CudaModuleFunction,
    noise_reduction: CudaModuleFunction,
    render_srgb: CudaModuleFunction,
    display_srgb: CudaModuleFunction,
    neutral_density: CudaModuleFunction,
    bayer_proxy: CudaModuleFunction,
}

#[derive(Default)]
struct CudaBufferPool {
    buffers: Vec<CuDevicePtr>,
    capacities: Vec<usize>,
}

impl CudaBufferPool {
    unsafe fn ensure(
        &mut self,
        driver: &CudaDriver,
        index: usize,
        bytes: usize,
    ) -> Result<CuDevicePtr, String> {
        while self.buffers.len() <= index {
            self.buffers.push(0);
            self.capacities.push(0);
        }
        if self.capacities[index] >= bytes && self.buffers[index] != 0 {
            return Ok(self.buffers[index]);
        }
        if self.buffers[index] != 0 {
            check(
                (driver.cu_mem_free)(self.buffers[index]),
                "cuMemFree cached buffer",
            )?;
            self.buffers[index] = 0;
            self.capacities[index] = 0;
        }
        let mut ptr = 0;
        check(
            (driver.cu_mem_alloc)(&mut ptr, bytes),
            "cuMemAlloc cached buffer",
        )?;
        self.buffers[index] = ptr;
        self.capacities[index] = bytes;
        Ok(ptr)
    }

    fn total_capacity(&self) -> usize {
        self.capacities.iter().sum()
    }

    unsafe fn free_all(&mut self, driver: &CudaDriver) {
        for ptr in self.buffers.iter_mut() {
            if *ptr != 0 {
                let _ = (driver.cu_mem_free)(*ptr);
                *ptr = 0;
            }
        }
        self.capacities.fill(0);
    }
}

struct CudaPipelineCache {
    driver: CudaDriver,
    device_info: GpuDeviceInfo,
    identity: CudaAdapterIdentity,
    context: CuContext,
    functions: CudaFunctionSet,
    buffers: CudaBufferPool,
}

impl CudaPipelineCache {
    unsafe fn new(config: &GpuSelectionConfig) -> Result<Self, String> {
        let driver = CudaDriver::load().map_err(str::to_string)?;
        let devices = enumerate_cuda_devices(&driver);
        let device = select_cuda_device(devices, config)
            .ok_or_else(|| "No CUDA adapter matched the requested GPU settings.".to_string())?;
        let mut raw_device = 0;
        check(
            (driver.cu_device_get)(&mut raw_device, device.ordinal),
            "cuDeviceGet",
        )?;
        let mut context: CuContext = ptr::null_mut();
        check(
            (driver.cu_ctx_create)(&mut context, 0, raw_device),
            "cuCtxCreate_v2",
        )?;

        let functions = match load_cuda_function_set(&driver) {
            Ok(functions) => functions,
            Err(error) => {
                let _ = (driver.cu_ctx_destroy)(context);
                return Err(error);
            }
        };

        Ok(Self {
            driver,
            device_info: device.info,
            identity: device.identity,
            context,
            functions,
            buffers: CudaBufferPool::default(),
        })
    }

    fn matches_config(&self, config: &GpuSelectionConfig) -> bool {
        if let Some(name) = config.force_gpu_name.as_ref() {
            if !self
                .device_info
                .name
                .to_ascii_lowercase()
                .contains(&name.to_ascii_lowercase())
            {
                return false;
            }
        }
        if let Some(index) = config.gpu_index {
            if self.device_info.index != index && self.identity.ordinal as usize != index {
                return false;
            }
        }
        true
    }

    unsafe fn run_identity(
        &mut self,
        input: &[[f32; 4]],
    ) -> Result<(Vec<[f32; 4]>, CudaProductionTrace), String> {
        let byte_len = mem::size_of_val(input);
        let memory_before = query_cuda_memory(&self.driver);
        let input_device = self.buffers.ensure(&self.driver, 0, byte_len)?;
        let output_device = self.buffers.ensure(&self.driver, 1, byte_len)?;

        let upload_start = std::time::Instant::now();
        check(
            (self.driver.cu_memcpy_htod)(input_device, input.as_ptr().cast(), byte_len),
            "cuMemcpyHtoD cached identity",
        )?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        let submit_start = std::time::Instant::now();
        let mut input_arg = input_device;
        let mut output_arg = output_device;
        let mut len_arg = input.len() as u32;
        let mut args: [*mut c_void; 3] = [
            (&mut input_arg as *mut CuDevicePtr).cast(),
            (&mut output_arg as *mut CuDevicePtr).cast(),
            (&mut len_arg as *mut u32).cast(),
        ];
        let gpu_elapsed_ms = launch_sequence_timed(&self.driver, |driver, events| {
            launch_without_sync(
                driver,
                self.functions.identity.function,
                input.len(),
                &mut args,
            )?;
            if events.is_none() {
                check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;
            }
            Ok(())
        })?;
        let cpu_submit_sync_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

        let readback_start = std::time::Instant::now();
        let mut output = vec![[0.0; 4]; input.len()];
        check(
            (self.driver.cu_memcpy_dtoh)(output.as_mut_ptr().cast(), output_device, byte_len),
            "cuMemcpyDtoH cached identity",
        )?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = query_cuda_memory(&self.driver);

        Ok((
            output,
            self.trace(
                memory_before,
                memory_after,
                gpu_elapsed_ms,
                cpu_upload_ms,
                cpu_submit_sync_ms,
                cpu_readback_ms,
                byte_len,
                byte_len,
                1,
                0,
            ),
        ))
    }

    unsafe fn run_bayer_proxy(
        &mut self,
        mosaic: &[u32],
        constants: &[u32],
        output_len: usize,
    ) -> Result<(Vec<[f32; 4]>, CudaProductionTrace), String> {
        if constants.len() < 14 {
            return Err("CUDA Bayer proxy received incomplete constants.".to_string());
        }
        let input_byte_len = mem::size_of_val(mosaic);
        let output_byte_len = output_len * mem::size_of::<[f32; 4]>();
        let memory_before = query_cuda_memory(&self.driver);
        let input_device = self.buffers.ensure(&self.driver, 0, input_byte_len)?;
        let output_device = self.buffers.ensure(&self.driver, 1, output_byte_len)?;

        let upload_start = std::time::Instant::now();
        check(
            (self.driver.cu_memcpy_htod)(input_device, mosaic.as_ptr().cast(), input_byte_len),
            "cuMemcpyHtoD cached bayer_proxy",
        )?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        let submit_start = std::time::Instant::now();
        let gpu_elapsed_ms = launch_sequence_timed(&self.driver, |driver, events| {
            launch_bayer_proxy_device(
                driver,
                self.functions.bayer_proxy.function,
                input_device,
                output_device,
                output_len,
                constants,
            )?;
            if events.is_none() {
                check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;
            }
            Ok(())
        })?;
        let cpu_submit_sync_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

        let readback_start = std::time::Instant::now();
        let mut output = vec![[0.0; 4]; output_len];
        check(
            (self.driver.cu_memcpy_dtoh)(
                output.as_mut_ptr().cast(),
                output_device,
                output_byte_len,
            ),
            "cuMemcpyDtoH cached bayer_proxy",
        )?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = query_cuda_memory(&self.driver);

        Ok((
            output,
            self.trace(
                memory_before,
                memory_after,
                gpu_elapsed_ms,
                cpu_upload_ms,
                cpu_submit_sync_ms,
                cpu_readback_ms,
                input_byte_len,
                output_byte_len,
                1,
                0,
            ),
        ))
    }

    unsafe fn run_density_tail(
        &mut self,
        input: &[[f32; 4]],
        density: DensityMappingParams,
        noise: NoiseReductionParams,
        render: RenderSrgbParams,
    ) -> Result<CudaCachedPipelineOutput, String> {
        let byte_len = mem::size_of_val(input);
        let memory_before = query_cuda_memory(&self.driver);
        let input_device = self.buffers.ensure(&self.driver, 0, byte_len)?;
        let p_linear_device = self.buffers.ensure(&self.driver, 1, byte_len)?;
        let p_denoised_device = self.buffers.ensure(&self.driver, 2, byte_len)?;
        let p_gamut_mapped_device = self.buffers.ensure(&self.driver, 3, byte_len)?;
        let final_device = self.buffers.ensure(&self.driver, 4, byte_len)?;

        let upload_start = std::time::Instant::now();
        check(
            (self.driver.cu_memcpy_htod)(input_device, input.as_ptr().cast(), byte_len),
            "cuMemcpyHtoD cached density tail",
        )?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        let submit_start = std::time::Instant::now();
        let gpu_elapsed_ms = launch_sequence_timed(&self.driver, |driver, events| {
            launch_density_mapping_device(
                driver,
                self.functions.density_mapping.function,
                input_device,
                p_linear_device,
                input.len(),
                density,
            )?;
            launch_noise_reduction_device(
                driver,
                self.functions.noise_reduction.function,
                p_linear_device,
                p_denoised_device,
                input.len(),
                noise,
            )?;
            launch_render_srgb_device(
                driver,
                self.functions.render_srgb.function,
                p_denoised_device,
                p_gamut_mapped_device,
                final_device,
                input.len(),
                render,
            )?;
            if events.is_none() {
                check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;
            }
            Ok(())
        })?;
        let cpu_submit_sync_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

        let readback_start = std::time::Instant::now();
        let mut p_gamut_mapped = vec![[0.0; 4]; input.len()];
        let mut final_srgb = vec![[0.0; 4]; input.len()];
        check(
            (self.driver.cu_memcpy_dtoh)(
                p_gamut_mapped.as_mut_ptr().cast(),
                p_gamut_mapped_device,
                byte_len,
            ),
            "cuMemcpyDtoH cached p_gamut_mapped",
        )?;
        check(
            (self.driver.cu_memcpy_dtoh)(final_srgb.as_mut_ptr().cast(), final_device, byte_len),
            "cuMemcpyDtoH cached final_srgb",
        )?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = query_cuda_memory(&self.driver);
        let trace = self.trace(
            memory_before,
            memory_after,
            gpu_elapsed_ms,
            cpu_upload_ms,
            cpu_submit_sync_ms,
            cpu_readback_ms,
            byte_len,
            byte_len * 2,
            3,
            0,
        );

        Ok(CudaCachedPipelineOutput {
            device: self.device_info.clone(),
            p_gamut_mapped,
            final_srgb,
            trace,
        })
    }

    unsafe fn run_display_srgb(
        &mut self,
        input: &[[f32; 4]],
        input_color_space: u32,
    ) -> Result<(Vec<[f32; 4]>, CudaProductionTrace), String> {
        let byte_len = mem::size_of_val(input);
        let memory_before = query_cuda_memory(&self.driver);
        let input_device = self.buffers.ensure(&self.driver, 0, byte_len)?;
        let output_device = self.buffers.ensure(&self.driver, 1, byte_len)?;

        let upload_start = std::time::Instant::now();
        check(
            (self.driver.cu_memcpy_htod)(input_device, input.as_ptr().cast(), byte_len),
            "cuMemcpyHtoD cached display_srgb",
        )?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        let submit_start = std::time::Instant::now();
        let gpu_elapsed_ms = launch_sequence_timed(&self.driver, |driver, events| {
            launch_display_srgb_device(
                driver,
                self.functions.display_srgb.function,
                input_device,
                output_device,
                input.len(),
                input_color_space,
            )?;
            if events.is_none() {
                check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;
            }
            Ok(())
        })?;
        let cpu_submit_sync_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

        let readback_start = std::time::Instant::now();
        let mut output = vec![[0.0; 4]; input.len()];
        check(
            (self.driver.cu_memcpy_dtoh)(output.as_mut_ptr().cast(), output_device, byte_len),
            "cuMemcpyDtoH cached display_srgb",
        )?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = query_cuda_memory(&self.driver);

        Ok((
            output,
            self.trace(
                memory_before,
                memory_after,
                gpu_elapsed_ms,
                cpu_upload_ms,
                cpu_submit_sync_ms,
                cpu_readback_ms,
                byte_len,
                byte_len,
                1,
                0,
            ),
        ))
    }

    unsafe fn run_neutral_density(
        &mut self,
        input: &[[f32; 4]],
        params: NeutralDensityParams,
    ) -> Result<(Vec<[f32; 4]>, CudaProductionTrace), String> {
        let byte_len = mem::size_of_val(input);
        let memory_before = query_cuda_memory(&self.driver);
        let input_device = self.buffers.ensure(&self.driver, 0, byte_len)?;
        let output_device = self.buffers.ensure(&self.driver, 1, byte_len)?;

        let upload_start = std::time::Instant::now();
        check(
            (self.driver.cu_memcpy_htod)(input_device, input.as_ptr().cast(), byte_len),
            "cuMemcpyHtoD cached neutral_density",
        )?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        let submit_start = std::time::Instant::now();
        let gpu_elapsed_ms = launch_sequence_timed(&self.driver, |driver, events| {
            launch_neutral_density_device(
                driver,
                self.functions.neutral_density.function,
                input_device,
                output_device,
                input.len(),
                params,
            )?;
            if events.is_none() {
                check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;
            }
            Ok(())
        })?;
        let cpu_submit_sync_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

        let readback_start = std::time::Instant::now();
        let mut output = vec![[0.0; 4]; input.len()];
        check(
            (self.driver.cu_memcpy_dtoh)(output.as_mut_ptr().cast(), output_device, byte_len),
            "cuMemcpyDtoH cached neutral_density",
        )?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = query_cuda_memory(&self.driver);

        Ok((
            output,
            self.trace(
                memory_before,
                memory_after,
                gpu_elapsed_ms,
                cpu_upload_ms,
                cpu_submit_sync_ms,
                cpu_readback_ms,
                byte_len,
                byte_len,
                1,
                0,
            ),
        ))
    }

    unsafe fn run_full_density(
        &mut self,
        input: &[[f32; 4]],
        normalize: NormalizeBaseLogParams,
        density: DensityMappingParams,
        noise: NoiseReductionParams,
        render: RenderSrgbParams,
    ) -> Result<CudaCachedPipelineOutput, String> {
        let byte_len = mem::size_of_val(input);
        let memory_before = query_cuda_memory(&self.driver);
        let input_device = self.buffers.ensure(&self.driver, 0, byte_len)?;
        let density_device = self.buffers.ensure(&self.driver, 1, byte_len)?;
        let p_linear_device = self.buffers.ensure(&self.driver, 2, byte_len)?;
        let p_denoised_device = self.buffers.ensure(&self.driver, 3, byte_len)?;
        let p_gamut_mapped_device = self.buffers.ensure(&self.driver, 4, byte_len)?;
        let final_device = self.buffers.ensure(&self.driver, 5, byte_len)?;

        let upload_start = std::time::Instant::now();
        check(
            (self.driver.cu_memcpy_htod)(input_device, input.as_ptr().cast(), byte_len),
            "cuMemcpyHtoD cached full density",
        )?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        let submit_start = std::time::Instant::now();
        let gpu_elapsed_ms = launch_sequence_timed(&self.driver, |driver, events| {
            launch_normalize_base_log_device(
                driver,
                self.functions.normalize_base_log.function,
                input_device,
                density_device,
                input.len(),
                normalize,
            )?;
            launch_density_mapping_device(
                driver,
                self.functions.density_mapping.function,
                density_device,
                p_linear_device,
                input.len(),
                density,
            )?;
            launch_noise_reduction_device(
                driver,
                self.functions.noise_reduction.function,
                p_linear_device,
                p_denoised_device,
                input.len(),
                noise,
            )?;
            launch_render_srgb_device(
                driver,
                self.functions.render_srgb.function,
                p_denoised_device,
                p_gamut_mapped_device,
                final_device,
                input.len(),
                render,
            )?;
            if events.is_none() {
                check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;
            }
            Ok(())
        })?;
        let cpu_submit_sync_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

        let readback_start = std::time::Instant::now();
        let mut p_gamut_mapped = vec![[0.0; 4]; input.len()];
        let mut final_srgb = vec![[0.0; 4]; input.len()];
        check(
            (self.driver.cu_memcpy_dtoh)(
                p_gamut_mapped.as_mut_ptr().cast(),
                p_gamut_mapped_device,
                byte_len,
            ),
            "cuMemcpyDtoH cached p_gamut_mapped",
        )?;
        check(
            (self.driver.cu_memcpy_dtoh)(final_srgb.as_mut_ptr().cast(), final_device, byte_len),
            "cuMemcpyDtoH cached final_srgb",
        )?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after = query_cuda_memory(&self.driver);
        let trace = self.trace(
            memory_before,
            memory_after,
            gpu_elapsed_ms,
            cpu_upload_ms,
            cpu_submit_sync_ms,
            cpu_readback_ms,
            byte_len,
            byte_len * 2,
            4,
            0,
        );

        Ok(CudaCachedPipelineOutput {
            device: self.device_info.clone(),
            p_gamut_mapped,
            final_srgb,
            trace,
        })
    }

    fn trace(
        &self,
        memory_before: CudaMemoryInfo,
        memory_after: CudaMemoryInfo,
        gpu_elapsed_ms: Option<f32>,
        cpu_upload_ms: f64,
        cpu_submit_sync_ms: f64,
        cpu_readback_ms: f64,
        upload_bytes: usize,
        readback_bytes: usize,
        kernel_count: u32,
        intermediate_readback_count: u32,
    ) -> CudaProductionTrace {
        CudaProductionTrace {
            identity: Some(self.identity.clone()),
            memory_before,
            memory_after,
            gpu_elapsed_ms,
            cpu_upload_ms: Some(cpu_upload_ms),
            cpu_submit_sync_ms: Some(cpu_submit_sync_ms),
            cpu_readback_ms: Some(cpu_readback_ms),
            upload_bytes: upload_bytes as u64,
            readback_bytes: readback_bytes as u64,
            device_bytes: self.buffers.total_capacity() as u64,
            intermediate_readback_count,
            kernel_count,
            cache_used: true,
            smoke_wrapper_used: false,
            device_resident_chain_used: true,
        }
    }
}

impl Drop for CudaPipelineCache {
    fn drop(&mut self) {
        unsafe {
            self.buffers.free_all(&self.driver);
            for module in [
                self.functions.identity.module,
                self.functions.normalize_base_log.module,
                self.functions.density_mapping.module,
                self.functions.noise_reduction.module,
                self.functions.render_srgb.module,
                self.functions.display_srgb.module,
                self.functions.neutral_density.module,
                self.functions.bayer_proxy.module,
            ] {
                if !module.is_null() {
                    let _ = (self.driver.cu_module_unload)(module);
                }
            }
            if !self.context.is_null() {
                let _ = (self.driver.cu_ctx_destroy)(self.context);
                self.context = ptr::null_mut();
            }
        }
    }
}

unsafe fn load_cuda_function_set(driver: &CudaDriver) -> Result<CudaFunctionSet, String> {
    Ok(CudaFunctionSet {
        identity: load_module_function(driver, IDENTITY_PTX, c"identity_rgba32f")?,
        normalize_base_log: load_module_function(
            driver,
            NORMALIZE_BASE_LOG_PTX,
            c"normalize_base_log",
        )?,
        density_mapping: load_module_function(driver, DENSITY_MAPPING_PTX, c"density_mapping")?,
        noise_reduction: load_module_function(driver, NOISE_REDUCTION_PTX, c"noise_reduction")?,
        render_srgb: load_module_function(driver, RENDER_SRGB_PTX, c"render_srgb")?,
        display_srgb: load_module_function(driver, DISPLAY_SRGB_PTX, c"display_srgb")?,
        neutral_density: load_module_function(driver, NEUTRAL_DENSITY_PTX, c"neutral_density")?,
        bayer_proxy: load_module_function(driver, BAYER_PROXY_PTX, c"bayer_proxy")?,
    })
}

unsafe fn load_module_function(
    driver: &CudaDriver,
    ptx: &CStr,
    function_name: &CStr,
) -> Result<CudaModuleFunction, String> {
    let mut module: CuModule = ptr::null_mut();
    check(
        (driver.cu_module_load_data)(&mut module, ptx.as_ptr().cast()),
        "cuModuleLoadData",
    )?;
    let mut function: CuFunction = ptr::null_mut();
    match check(
        (driver.cu_module_get_function)(&mut function, module, function_name.as_ptr()),
        "cuModuleGetFunction",
    ) {
        Ok(()) => Ok(CudaModuleFunction { module, function }),
        Err(error) => {
            let _ = (driver.cu_module_unload)(module);
            Err(error)
        }
    }
}

fn with_cuda_pipeline_cache<R>(
    config: &GpuSelectionConfig,
    run: impl FnOnce(&mut CudaPipelineCache) -> Result<R, String>,
) -> Result<R, String> {
    CUDA_PIPELINE_CACHE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let recreate = slot
            .as_ref()
            .is_none_or(|cache| !cache.matches_config(config));
        if recreate {
            *slot = Some(unsafe { CudaPipelineCache::new(config) }?);
        }
        let cache = slot
            .as_mut()
            .ok_or_else(|| "CUDA pipeline cache could not be initialized.".to_string())?;
        run(cache)
    })
}

pub(super) fn enumerate_cuda_gpus() -> Vec<GpuDeviceInfo> {
    let Ok(driver) = (unsafe { CudaDriver::load() }) else {
        return Vec::new();
    };
    unsafe { enumerate_cuda_devices(&driver) }
        .into_iter()
        .map(|device| device.info)
        .collect()
}

pub(super) fn run_identity_cached(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>, CudaProductionTrace), String> {
    with_cuda_pipeline_cache(config, |cache| {
        let (output, trace) = unsafe { cache.run_identity(input) }?;
        Ok((cache.device_info.clone(), output, trace))
    })
}

pub(super) fn run_density_pipeline_production_cached(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    density: DensityMappingParams,
    noise: NoiseReductionParams,
    render: RenderSrgbParams,
) -> Result<CudaCachedPipelineOutput, String> {
    validate_cuda_production_params(noise, render)?;
    with_cuda_pipeline_cache(config, |cache| unsafe {
        cache.run_density_tail(input, density, noise, render)
    })
}

pub(super) fn run_full_density_pipeline_production_cached(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    normalize: NormalizeBaseLogParams,
    density: DensityMappingParams,
    noise: NoiseReductionParams,
    render: RenderSrgbParams,
) -> Result<CudaCachedPipelineOutput, String> {
    validate_cuda_production_params(noise, render)?;
    with_cuda_pipeline_cache(config, |cache| unsafe {
        cache.run_full_density(input, normalize, density, noise, render)
    })
}

pub(super) fn run_display_srgb_production_cached(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    input_color_space: u32,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>, CudaProductionTrace), String> {
    with_cuda_pipeline_cache(config, |cache| {
        let (output, trace) = unsafe { cache.run_display_srgb(input, input_color_space) }?;
        Ok((cache.device_info.clone(), output, trace))
    })
}

pub(super) fn run_neutral_density_production_cached(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: NeutralDensityParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>, CudaProductionTrace), String> {
    with_cuda_pipeline_cache(config, |cache| {
        let (output, trace) = unsafe { cache.run_neutral_density(input, params) }?;
        Ok((cache.device_info.clone(), output, trace))
    })
}

pub(super) fn run_bayer_proxy_production_cached(
    config: &GpuSelectionConfig,
    mosaic: &[u32],
    constants: &[u32],
    output_len: usize,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>, CudaProductionTrace), String> {
    with_cuda_pipeline_cache(config, |cache| {
        let (output, trace) = unsafe { cache.run_bayer_proxy(mosaic, constants, output_len) }?;
        Ok((cache.device_info.clone(), output, trace))
    })
}

fn validate_cuda_production_params(
    noise: NoiseReductionParams,
    _render: RenderSrgbParams,
) -> Result<(), String> {
    if noise.radius > 5 {
        return Err(format!(
            "CUDA noise_reduction currently supports radius 0..=5; requested radius {}. Falling back to CPU/D3D12 keeps preview/export numerically consistent.",
            noise.radius
        ));
    }
    Ok(())
}

pub(super) fn run_normalize_base_log_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: NormalizeBaseLogParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let driver = unsafe { CudaDriver::load() }.map_err(str::to_string)?;
    let devices = unsafe { enumerate_cuda_devices(&driver) };
    let device = select_cuda_device(devices, config)
        .ok_or_else(|| "No CUDA adapter matched the requested GPU settings.".to_string())?;
    let output = unsafe { run_normalize_base_log_kernel(&driver, device.ordinal, input, params) }
        .map_err(|err| {
        format!(
            "CUDA normalize_base_log smoke test failed on {}: {err}",
            device.info.name
        )
    })?;
    Ok((device.info, output))
}

pub(super) fn run_density_mapping_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: DensityMappingParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let driver = unsafe { CudaDriver::load() }.map_err(str::to_string)?;
    let devices = unsafe { enumerate_cuda_devices(&driver) };
    let device = select_cuda_device(devices, config)
        .ok_or_else(|| "No CUDA adapter matched the requested GPU settings.".to_string())?;
    let output = unsafe { run_density_mapping_kernel(&driver, device.ordinal, input, params) }
        .map_err(|err| {
            format!(
                "CUDA density_mapping smoke test failed on {}: {err}",
                device.info.name
            )
        })?;
    Ok((device.info, output))
}

pub(super) fn run_render_srgb_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: RenderSrgbParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let driver = unsafe { CudaDriver::load() }.map_err(str::to_string)?;
    let devices = unsafe { enumerate_cuda_devices(&driver) };
    let device = select_cuda_device(devices, config)
        .ok_or_else(|| "No CUDA adapter matched the requested GPU settings.".to_string())?;
    let output = unsafe { run_render_srgb_kernel(&driver, device.ordinal, input, params) }
        .map_err(|err| {
            format!(
                "CUDA render_srgb smoke test failed on {}: {err}",
                device.info.name
            )
        })?;
    Ok((device.info, output))
}

pub(super) fn run_noise_reduction_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
    params: NoiseReductionParams,
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let driver = unsafe { CudaDriver::load() }.map_err(str::to_string)?;
    let devices = unsafe { enumerate_cuda_devices(&driver) };
    let device = select_cuda_device(devices, config)
        .ok_or_else(|| "No CUDA adapter matched the requested GPU settings.".to_string())?;
    let output = unsafe { run_noise_reduction_kernel(&driver, device.ordinal, input, params) }
        .map_err(|err| {
            format!(
                "CUDA noise_reduction smoke test failed on {}: {err}",
                device.info.name
            )
        })?;
    Ok((device.info, output))
}

pub(super) fn run_identity_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>), String> {
    let driver = unsafe { CudaDriver::load() }.map_err(str::to_string)?;
    let devices = unsafe { enumerate_cuda_devices(&driver) };
    let device = select_cuda_device(devices, config)
        .ok_or_else(|| "No CUDA adapter matched the requested GPU settings.".to_string())?;
    let output = unsafe { run_identity_kernel(&driver, device.ordinal, input) }.map_err(|err| {
        format!(
            "CUDA RGBA32Float identity smoke test failed on {}: {err}",
            device.info.name
        )
    })?;
    Ok((device.info, output))
}

#[allow(dead_code)]
pub(super) fn run_identity_timed_smoke(
    config: &GpuSelectionConfig,
    input: &[[f32; 4]],
) -> Result<(GpuDeviceInfo, Vec<[f32; 4]>, CudaProductionTrace), String> {
    let driver = unsafe { CudaDriver::load() }.map_err(str::to_string)?;
    let devices = unsafe { enumerate_cuda_devices(&driver) };
    let device = select_cuda_device(devices, config)
        .ok_or_else(|| "No CUDA adapter matched the requested GPU settings.".to_string())?;
    let (output, mut trace) =
        unsafe { run_identity_kernel_with_trace(&driver, device.ordinal, input) }.map_err(
            |err| {
                format!(
                    "CUDA timed RGBA32Float identity smoke test failed on {}: {err}",
                    device.info.name
                )
            },
        )?;
    trace.identity = Some(device.identity.clone());
    Ok((device.info, output, trace))
}

unsafe fn enumerate_cuda_devices(driver: &CudaDriver) -> Vec<CudaDevice> {
    if (driver.cu_init)(0) != CUDA_SUCCESS {
        return Vec::new();
    }

    let mut count = 0;
    if (driver.cu_device_get_count)(&mut count) != CUDA_SUCCESS || count <= 0 {
        return Vec::new();
    }

    let mut devices = Vec::new();
    for ordinal in 0..count {
        let mut device = 0;
        if (driver.cu_device_get)(&mut device, ordinal) != CUDA_SUCCESS {
            continue;
        }

        let mut name_buffer = [0 as c_char; 256];
        let name = if (driver.cu_device_get_name)(
            name_buffer.as_mut_ptr(),
            name_buffer.len() as c_int,
            device,
        ) == CUDA_SUCCESS
        {
            CStr::from_ptr(name_buffer.as_ptr())
                .to_string_lossy()
                .trim()
                .to_string()
        } else {
            format!("CUDA device {ordinal}")
        };

        let mut total_mem = 0usize;
        let memory_total_mb =
            if (driver.cu_device_total_mem)(&mut total_mem, device) == CUDA_SUCCESS {
                Some((total_mem as u64) / (1024 * 1024))
            } else {
                None
            };
        let device_type = classify_device(&name, memory_total_mb.unwrap_or(0));
        let identity = cuda_identity_for_device(
            driver,
            device,
            ordinal,
            name.clone(),
            memory_total_mb.map(|mb| mb * 1024 * 1024),
        );

        devices.push(CudaDevice {
            ordinal,
            identity: identity.clone(),
            info: GpuDeviceInfo {
                index: 0,
                name,
                vendor: "NVIDIA".to_string(),
                device_type,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: device_type == GpuDeviceType::Integrated,
                is_discrete: device_type == GpuDeviceType::Discrete,
                memory_total_mb,
                memory_available_mb: None,
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: memory_total_mb.map(|mb| mb * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: Some(ordinal),
                cuda_uuid: identity.uuid.clone(),
                cuda_luid: identity.luid.clone(),
                cuda_device_node_mask: identity.device_node_mask,
            },
        });
    }
    devices
}

unsafe fn cuda_identity_for_device(
    driver: &CudaDriver,
    device: CuDevice,
    ordinal: c_int,
    name: String,
    total_memory_bytes: Option<u64>,
) -> CudaAdapterIdentity {
    let uuid = driver.cu_device_get_uuid.and_then(|cu_device_get_uuid| {
        let mut uuid = CudaUuid { bytes: [0; 16] };
        if cu_device_get_uuid(&mut uuid, device) == CUDA_SUCCESS {
            Some(format_cuda_uuid(uuid.bytes))
        } else {
            None
        }
    });
    let mut device_node_mask = None;
    let luid = driver.cu_device_get_luid.and_then(|cu_device_get_luid| {
        let mut luid = [0 as c_char; 8];
        let mut mask = 0u32;
        if cu_device_get_luid(luid.as_mut_ptr(), &mut mask, device) == CUDA_SUCCESS {
            device_node_mask = Some(mask);
            Some(format_cuda_luid(luid))
        } else {
            None
        }
    });
    CudaAdapterIdentity {
        name,
        ordinal,
        uuid,
        luid,
        device_node_mask,
        total_memory_bytes,
    }
}

fn select_cuda_device(devices: Vec<CudaDevice>, config: &GpuSelectionConfig) -> Option<CudaDevice> {
    if let Some(selected) = config.selected_cuda_identity.as_ref() {
        if let Some(index) = devices
            .iter()
            .position(|device| selected.matches_runtime_identity(&device.identity))
        {
            return devices.into_iter().nth(index);
        }
        if let Some(index) = devices
            .iter()
            .position(|device| selected.matches_stable_identity(&device.identity))
        {
            return devices.into_iter().nth(index);
        }
    }
    if let Some(name) = config.force_gpu_name.as_ref() {
        let needle = name.to_ascii_lowercase();
        if let Some(index) = devices
            .iter()
            .position(|device| device.info.name.to_ascii_lowercase().contains(&needle))
        {
            return devices.into_iter().nth(index);
        }
    }
    if let Some(index) = config.gpu_index {
        if let Some(position) = devices
            .iter()
            .position(|device| device.info.index == index || device.ordinal as usize == index)
        {
            return devices.into_iter().nth(position);
        }
    }
    if config.prefer_high_performance_gpu {
        if let Some(index) = devices.iter().position(|device| {
            device.info.is_discrete || looks_like_high_performance_gpu(&device.info.name)
        }) {
            return devices.into_iter().nth(index);
        }
    }
    devices.into_iter().next()
}

#[allow(dead_code)]
pub(super) fn query_selected_cuda_status(
    config: &GpuSelectionConfig,
) -> Result<(CudaAdapterIdentity, CudaMemoryInfo), String> {
    let driver = unsafe { CudaDriver::load() }.map_err(str::to_string)?;
    let devices = unsafe { enumerate_cuda_devices(&driver) };
    let device = select_cuda_device(devices, config)
        .ok_or_else(|| "No CUDA adapter matched the requested GPU settings.".to_string())?;
    let mut raw_device = 0;
    unsafe {
        check(
            (driver.cu_device_get)(&mut raw_device, device.ordinal),
            "cuDeviceGet",
        )?;
        let mut context: CuContext = ptr::null_mut();
        check(
            (driver.cu_ctx_create)(&mut context, 0, raw_device),
            "cuCtxCreate_v2",
        )?;
        let context_guard = ContextGuard {
            driver: &driver,
            context,
        };
        let memory = query_cuda_memory(&driver);
        drop(context_guard);
        Ok((device.identity, memory))
    }
}

pub(super) fn run_stress_test(
    options: &GpuStressTestOptions,
) -> Result<CudaStressTestResult, String> {
    let driver = unsafe { CudaDriver::load() }.map_err(str::to_string)?;
    let devices = unsafe { enumerate_cuda_devices(&driver) };
    let device = select_cuda_stress_device(devices, options)
        .ok_or_else(|| "No CUDA adapter matched the requested stress-test settings.".to_string())?;

    unsafe {
        let mut raw_device = 0;
        check(
            (driver.cu_device_get)(&mut raw_device, device.ordinal),
            "cuDeviceGet",
        )?;

        let mut context: CuContext = ptr::null_mut();
        check(
            (driver.cu_ctx_create)(&mut context, 0, raw_device),
            "cuCtxCreate_v2",
        )?;
        let context_guard = ContextGuard {
            driver: &driver,
            context,
        };

        let memory_before = query_cuda_memory(&driver);
        let total_bytes = memory_before
            .total_bytes
            .or(device.identity.total_memory_bytes)
            .unwrap_or(0);
        let free_bytes = memory_before
            .free_bytes
            .unwrap_or_else(|| total_bytes.saturating_div(2).max(256 * 1024 * 1024));
        let buffer_bytes = choose_cuda_stress_buffer_bytes(options, free_bytes)?;
        let pixel_count = (buffer_bytes / 16).max(1) as usize;
        let byte_len = pixel_count * 16;

        let mut module: CuModule = ptr::null_mut();
        check(
            (driver.cu_module_load_data)(&mut module, IDENTITY_PTX.as_ptr().cast()),
            "cuModuleLoadData",
        )?;
        let module_guard = ModuleGuard {
            driver: &driver,
            module,
        };

        let mut function: CuFunction = ptr::null_mut();
        check(
            (driver.cu_module_get_function)(
                &mut function,
                module_guard.module,
                c"identity_rgba32f".as_ptr(),
            ),
            "cuModuleGetFunction",
        )?;

        let mut input_device = 0;
        let mut output_device = 0;
        check(
            (driver.cu_mem_alloc)(&mut input_device, byte_len),
            "cuMemAlloc CUDA stress input",
        )?;
        let input_guard = DeviceAllocation {
            driver: &driver,
            ptr: input_device,
        };
        check(
            (driver.cu_mem_alloc)(&mut output_device, byte_len),
            "cuMemAlloc CUDA stress output",
        )?;
        let output_guard = DeviceAllocation {
            driver: &driver,
            ptr: output_device,
        };
        let memory_after_alloc = query_cuda_memory(&driver);

        let mut input = vec![[0.0f32, 0.0, 0.0, 1.0]; pixel_count];
        input[0] = [1.0, 0.0, 0.0, 1.0];
        if pixel_count > 1 {
            input[pixel_count - 1] = [0.230, 0.120, 0.080, 1.0];
        }

        let upload_start = std::time::Instant::now();
        check(
            (driver.cu_memcpy_htod)(input_guard.ptr, input.as_ptr().cast(), byte_len),
            "cuMemcpyHtoD CUDA stress",
        )?;
        let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

        let mut input_arg = input_guard.ptr;
        let mut output_arg = output_guard.ptr;
        let mut len_arg = pixel_count as u32;
        let mut args: [*mut c_void; 3] = [
            (&mut input_arg as *mut CuDevicePtr).cast(),
            (&mut output_arg as *mut CuDevicePtr).cast(),
            (&mut len_arg as *mut u32).cast(),
        ];
        let submit_start = std::time::Instant::now();
        let events = CudaEventPair::new(&driver).ok();
        if let Some(events) = events.as_ref() {
            events.record_start()?;
        }
        let requested_repeat = options.repeat.max(1);
        let max_duration = std::time::Duration::from_secs(options.seconds.max(1));
        let launch_start = std::time::Instant::now();
        let mut actual_repeat = 0u32;
        while actual_repeat < requested_repeat && launch_start.elapsed() < max_duration {
            launch_without_sync(&driver, function, pixel_count, &mut args)?;
            actual_repeat += 1;
        }
        if actual_repeat == 0 {
            launch_without_sync(&driver, function, pixel_count, &mut args)?;
            actual_repeat = 1;
        }
        let real_cuda_gpu_ms = if let Some(events) = events.as_ref() {
            events.record_stop()?;
            events.elapsed_ms()?
        } else {
            check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;
            None
        };
        let cpu_submit_wait_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

        let readback_start = std::time::Instant::now();
        let mut first = [0.0f32; 4];
        let mut last = [0.0f32; 4];
        check(
            (driver.cu_memcpy_dtoh)(first.as_mut_ptr().cast(), output_guard.ptr, 16),
            "cuMemcpyDtoH CUDA stress first sentinel",
        )?;
        let last_offset = ((pixel_count - 1) * 16) as u64;
        check(
            (driver.cu_memcpy_dtoh)(last.as_mut_ptr().cast(), output_guard.ptr + last_offset, 16),
            "cuMemcpyDtoH CUDA stress last sentinel",
        )?;
        let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
        let memory_after_finish = query_cuda_memory(&driver);

        if options.hold_mb.is_some() {
            std::thread::sleep(std::time::Duration::from_secs(
                options.seconds.min(10).max(1),
            ));
        }

        let expected_last = input[pixel_count - 1];
        let verification_passed =
            rgba_close(first, input[0], 1.0e-6) && rgba_close(last, expected_last, 1.0e-6);
        let allocated_device_bytes = (byte_len * 2) as u64;
        drop(events);
        drop(output_guard);
        drop(input_guard);
        let memory_after_free = query_cuda_memory(&driver);
        drop(module_guard);
        drop(context_guard);

        Ok(CudaStressTestResult {
            backend: GpuApiBackend::Cuda.label().to_string(),
            adapter_name: device.identity.name,
            adapter_vendor: "NVIDIA".to_string(),
            adapter_ordinal: Some(device.ordinal),
            adapter_uuid: device.identity.uuid,
            adapter_luid: device.identity.luid,
            total_memory_bytes: device.identity.total_memory_bytes,
            cuda_free_before_bytes: memory_before.free_bytes,
            cuda_total_before_bytes: memory_before.total_bytes,
            cuda_free_after_alloc_bytes: memory_after_alloc.free_bytes,
            cuda_total_after_alloc_bytes: memory_after_alloc.total_bytes,
            cuda_free_after_finish_bytes: memory_after_finish.free_bytes,
            cuda_total_after_finish_bytes: memory_after_finish.total_bytes,
            cuda_free_after_free_bytes: memory_after_free.free_bytes,
            cuda_total_after_free_bytes: memory_after_free.total_bytes,
            allocated_device_bytes,
            upload_bytes: byte_len as u64,
            readback_bytes: 32,
            repeat: actual_repeat,
            dispatch_group_count: pixel_count.div_ceil(THREADS_PER_BLOCK) as u32,
            real_cuda_gpu_ms,
            cpu_upload_ms,
            cpu_submit_wait_ms,
            cpu_readback_ms,
            verification_passed,
            fallback_entered: false,
        })
    }
}

fn select_cuda_stress_device(
    devices: Vec<CudaDevice>,
    options: &GpuStressTestOptions,
) -> Option<CudaDevice> {
    if let (Some(high), Some(low)) = (options.adapter_luid_high, options.adapter_luid_low) {
        let needle = format!("{:08X}:{low:08X}", high as u32);
        if let Some(position) = devices
            .iter()
            .position(|device| device.identity.luid.as_deref() == Some(needle.as_str()))
        {
            return devices.into_iter().nth(position);
        }
    }

    let config = GpuSelectionConfig {
        gpu_mode: super::GpuMode::Custom,
        processing_backend: GpuApiBackend::Cuda,
        force_gpu_name: options.adapter_name.clone(),
        prefer_high_performance_gpu: true,
        ..GpuSelectionConfig::default()
    };
    select_cuda_device(devices, &config)
}

fn choose_cuda_stress_buffer_bytes(
    options: &GpuStressTestOptions,
    free_bytes: u64,
) -> Result<u64, String> {
    const MB: u64 = 1024 * 1024;
    let requested_pixels = u64::from(options.width).saturating_mul(u64::from(options.height));
    let requested_bytes = requested_pixels.saturating_mul(16);
    let requested_or_default = options
        .hold_mb
        .map(|mb| mb.saturating_mul(MB))
        .unwrap_or(requested_bytes);
    let mut target = requested_or_default.clamp(256 * MB, 512 * MB);
    let safe_single_buffer_cap = free_bytes.saturating_mul(3).saturating_div(8);
    if target > safe_single_buffer_cap {
        target = safe_single_buffer_cap;
    }
    target = (target / 16) * 16;
    if target < 16 * MB {
        return Err(format!(
            "CUDA stress test needs at least 16 MB per buffer; free memory report allows only {} bytes.",
            target
        ));
    }
    Ok(target)
}

fn rgba_close(actual: [f32; 4], expected: [f32; 4], tolerance: f32) -> bool {
    actual
        .iter()
        .zip(expected.iter())
        .all(|(a, b)| (a - b).abs() <= tolerance)
}

unsafe fn run_identity_kernel(
    driver: &CudaDriver,
    ordinal: c_int,
    input: &[[f32; 4]],
) -> Result<Vec<[f32; 4]>, String> {
    run_identity_kernel_with_trace(driver, ordinal, input).map(|(output, _)| output)
}

unsafe fn run_identity_kernel_with_trace(
    driver: &CudaDriver,
    ordinal: c_int,
    input: &[[f32; 4]],
) -> Result<(Vec<[f32; 4]>, CudaProductionTrace), String> {
    let mut device = 0;
    check((driver.cu_device_get)(&mut device, ordinal), "cuDeviceGet")?;

    let mut context: CuContext = ptr::null_mut();
    check(
        (driver.cu_ctx_create)(&mut context, 0, device),
        "cuCtxCreate_v2",
    )?;
    let context_guard = ContextGuard { driver, context };
    let memory_before = query_cuda_memory(driver);

    let mut module: CuModule = ptr::null_mut();
    check(
        (driver.cu_module_load_data)(&mut module, IDENTITY_PTX.as_ptr().cast()),
        "cuModuleLoadData",
    )?;
    let module_guard = ModuleGuard { driver, module };

    let mut function: CuFunction = ptr::null_mut();
    check(
        (driver.cu_module_get_function)(
            &mut function,
            module_guard.module,
            c"identity_rgba32f".as_ptr(),
        ),
        "cuModuleGetFunction",
    )?;

    let byte_len = mem::size_of_val(input);
    let mut input_device = 0;
    let mut output_device = 0;
    check(
        (driver.cu_mem_alloc)(&mut input_device, byte_len),
        "cuMemAlloc input",
    )?;
    let input_guard = DeviceAllocation {
        driver,
        ptr: input_device,
    };
    check(
        (driver.cu_mem_alloc)(&mut output_device, byte_len),
        "cuMemAlloc output",
    )?;
    let output_guard = DeviceAllocation {
        driver,
        ptr: output_device,
    };

    let upload_start = std::time::Instant::now();
    check(
        (driver.cu_memcpy_htod)(input_guard.ptr, input.as_ptr().cast(), byte_len),
        "cuMemcpyHtoD",
    )?;
    let cpu_upload_ms = upload_start.elapsed().as_secs_f64() * 1000.0;

    let mut input_arg = input_guard.ptr;
    let mut output_arg = output_guard.ptr;
    let mut len_arg = input.len() as u32;
    let mut args: [*mut c_void; 3] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
    ];
    let submit_start = std::time::Instant::now();
    let gpu_elapsed_ms = launch_and_time(driver, function, input.len(), &mut args)?;
    let cpu_submit_sync_ms = submit_start.elapsed().as_secs_f64() * 1000.0;

    let mut output = vec![[0.0; 4]; input.len()];
    let readback_start = std::time::Instant::now();
    check(
        (driver.cu_memcpy_dtoh)(output.as_mut_ptr().cast(), output_guard.ptr, byte_len),
        "cuMemcpyDtoH",
    )?;
    let cpu_readback_ms = readback_start.elapsed().as_secs_f64() * 1000.0;
    let memory_after = query_cuda_memory(driver);

    drop(output_guard);
    drop(input_guard);
    drop(module_guard);
    drop(context_guard);
    Ok((
        output,
        CudaProductionTrace {
            memory_before,
            memory_after,
            gpu_elapsed_ms,
            cpu_upload_ms: Some(cpu_upload_ms),
            cpu_submit_sync_ms: Some(cpu_submit_sync_ms),
            cpu_readback_ms: Some(cpu_readback_ms),
            upload_bytes: byte_len as u64,
            readback_bytes: byte_len as u64,
            device_bytes: (byte_len * 2) as u64,
            intermediate_readback_count: 0,
            kernel_count: 1,
            cache_used: false,
            smoke_wrapper_used: true,
            device_resident_chain_used: false,
            ..CudaProductionTrace::default()
        },
    ))
}

unsafe fn run_normalize_base_log_kernel(
    driver: &CudaDriver,
    ordinal: c_int,
    input: &[[f32; 4]],
    params: NormalizeBaseLogParams,
) -> Result<Vec<[f32; 4]>, String> {
    let mut device = 0;
    check((driver.cu_device_get)(&mut device, ordinal), "cuDeviceGet")?;

    let mut context: CuContext = ptr::null_mut();
    check(
        (driver.cu_ctx_create)(&mut context, 0, device),
        "cuCtxCreate_v2",
    )?;
    let context_guard = ContextGuard { driver, context };

    let mut module: CuModule = ptr::null_mut();
    check(
        (driver.cu_module_load_data)(&mut module, NORMALIZE_BASE_LOG_PTX.as_ptr().cast()),
        "cuModuleLoadData",
    )?;
    let module_guard = ModuleGuard { driver, module };

    let mut function: CuFunction = ptr::null_mut();
    check(
        (driver.cu_module_get_function)(
            &mut function,
            module_guard.module,
            c"normalize_base_log".as_ptr(),
        ),
        "cuModuleGetFunction",
    )?;

    let byte_len = mem::size_of_val(input);
    let mut input_device = 0;
    let mut output_device = 0;
    check(
        (driver.cu_mem_alloc)(&mut input_device, byte_len),
        "cuMemAlloc input",
    )?;
    let input_guard = DeviceAllocation {
        driver,
        ptr: input_device,
    };
    check(
        (driver.cu_mem_alloc)(&mut output_device, byte_len),
        "cuMemAlloc output",
    )?;
    let output_guard = DeviceAllocation {
        driver,
        ptr: output_device,
    };

    check(
        (driver.cu_memcpy_htod)(input_guard.ptr, input.as_ptr().cast(), byte_len),
        "cuMemcpyHtoD",
    )?;

    let len = input.len() as u32;
    let mut input_arg = input_guard.ptr;
    let mut output_arg = output_guard.ptr;
    let mut len_arg = len;
    let mut black0 = params.black[0];
    let mut black1 = params.black[1];
    let mut black2 = params.black[2];
    let mut base0 = params.base[0];
    let mut base1 = params.base[1];
    let mut base2 = params.base[2];
    let mut gain0 = params.density_gains[0];
    let mut gain1 = params.density_gains[1];
    let mut gain2 = params.density_gains[2];
    let mut chroma_gain = params.chroma_density_gain.clamp(0.5, 2.0);
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 14] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut black0 as *mut f32).cast(),
        (&mut black1 as *mut f32).cast(),
        (&mut black2 as *mut f32).cast(),
        (&mut base0 as *mut f32).cast(),
        (&mut base1 as *mut f32).cast(),
        (&mut base2 as *mut f32).cast(),
        (&mut gain0 as *mut f32).cast(),
        (&mut gain1 as *mut f32).cast(),
        (&mut gain2 as *mut f32).cast(),
        (&mut chroma_gain as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    let blocks = input.len().div_ceil(THREADS_PER_BLOCK) as c_uint;
    check(
        (driver.cu_launch_kernel)(
            function,
            blocks,
            1,
            1,
            THREADS_PER_BLOCK as c_uint,
            1,
            1,
            0,
            ptr::null_mut(),
            args.as_mut_ptr(),
            ptr::null_mut(),
        ),
        "cuLaunchKernel",
    )?;
    check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;

    let mut output = vec![[0.0; 4]; input.len()];
    check(
        (driver.cu_memcpy_dtoh)(output.as_mut_ptr().cast(), output_guard.ptr, byte_len),
        "cuMemcpyDtoH",
    )?;

    drop(output_guard);
    drop(input_guard);
    drop(module_guard);
    drop(context_guard);
    Ok(output)
}

unsafe fn run_density_mapping_kernel(
    driver: &CudaDriver,
    ordinal: c_int,
    input: &[[f32; 4]],
    params: DensityMappingParams,
) -> Result<Vec<[f32; 4]>, String> {
    let mut device = 0;
    check((driver.cu_device_get)(&mut device, ordinal), "cuDeviceGet")?;

    let mut context: CuContext = ptr::null_mut();
    check(
        (driver.cu_ctx_create)(&mut context, 0, device),
        "cuCtxCreate_v2",
    )?;
    let context_guard = ContextGuard { driver, context };

    let mut module: CuModule = ptr::null_mut();
    check(
        (driver.cu_module_load_data)(&mut module, DENSITY_MAPPING_PTX.as_ptr().cast()),
        "cuModuleLoadData",
    )?;
    let module_guard = ModuleGuard { driver, module };

    let mut function: CuFunction = ptr::null_mut();
    check(
        (driver.cu_module_get_function)(
            &mut function,
            module_guard.module,
            c"density_mapping".as_ptr(),
        ),
        "cuModuleGetFunction",
    )?;

    let byte_len = mem::size_of_val(input);
    let mut input_device = 0;
    let mut output_device = 0;
    check(
        (driver.cu_mem_alloc)(&mut input_device, byte_len),
        "cuMemAlloc input",
    )?;
    let input_guard = DeviceAllocation {
        driver,
        ptr: input_device,
    };
    check(
        (driver.cu_mem_alloc)(&mut output_device, byte_len),
        "cuMemAlloc output",
    )?;
    let output_guard = DeviceAllocation {
        driver,
        ptr: output_device,
    };

    check(
        (driver.cu_memcpy_htod)(input_guard.ptr, input.as_ptr().cast(), byte_len),
        "cuMemcpyHtoD",
    )?;

    let len = input.len() as u32;
    let mut input_arg = input_guard.ptr;
    let mut output_arg = output_guard.ptr;
    let mut len_arg = len;
    let mut black0 = params.black[0];
    let mut black1 = params.black[1];
    let mut black2 = params.black[2];
    let mut white0 = params.white[0];
    let mut white1 = params.white[1];
    let mut white2 = params.white[2];
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 10] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut black0 as *mut f32).cast(),
        (&mut black1 as *mut f32).cast(),
        (&mut black2 as *mut f32).cast(),
        (&mut white0 as *mut f32).cast(),
        (&mut white1 as *mut f32).cast(),
        (&mut white2 as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    launch_and_wait(driver, function, input.len(), &mut args)?;

    let mut output = vec![[0.0; 4]; input.len()];
    check(
        (driver.cu_memcpy_dtoh)(output.as_mut_ptr().cast(), output_guard.ptr, byte_len),
        "cuMemcpyDtoH",
    )?;

    drop(output_guard);
    drop(input_guard);
    drop(module_guard);
    drop(context_guard);
    Ok(output)
}

unsafe fn run_render_srgb_kernel(
    driver: &CudaDriver,
    ordinal: c_int,
    input: &[[f32; 4]],
    params: RenderSrgbParams,
) -> Result<Vec<[f32; 4]>, String> {
    let mut device = 0;
    check((driver.cu_device_get)(&mut device, ordinal), "cuDeviceGet")?;

    let mut context: CuContext = ptr::null_mut();
    check(
        (driver.cu_ctx_create)(&mut context, 0, device),
        "cuCtxCreate_v2",
    )?;
    let context_guard = ContextGuard { driver, context };

    let mut module: CuModule = ptr::null_mut();
    check(
        (driver.cu_module_load_data)(&mut module, RENDER_SRGB_PTX.as_ptr().cast()),
        "cuModuleLoadData",
    )?;
    let module_guard = ModuleGuard { driver, module };

    let mut function: CuFunction = ptr::null_mut();
    check(
        (driver.cu_module_get_function)(
            &mut function,
            module_guard.module,
            c"render_srgb".as_ptr(),
        ),
        "cuModuleGetFunction",
    )?;

    let byte_len = mem::size_of_val(input);
    let mut input_device = 0;
    let mut linear_device = 0;
    let mut output_device = 0;
    check(
        (driver.cu_mem_alloc)(&mut input_device, byte_len),
        "cuMemAlloc input",
    )?;
    let input_guard = DeviceAllocation {
        driver,
        ptr: input_device,
    };
    check(
        (driver.cu_mem_alloc)(&mut linear_device, byte_len),
        "cuMemAlloc linear output",
    )?;
    let linear_guard = DeviceAllocation {
        driver,
        ptr: linear_device,
    };
    check(
        (driver.cu_mem_alloc)(&mut output_device, byte_len),
        "cuMemAlloc sRGB output",
    )?;
    let output_guard = DeviceAllocation {
        driver,
        ptr: output_device,
    };

    check(
        (driver.cu_memcpy_htod)(input_guard.ptr, input.as_ptr().cast(), byte_len),
        "cuMemcpyHtoD",
    )?;

    let len = input.len() as u32;
    let mut input_arg = input_guard.ptr;
    let mut linear_arg = linear_guard.ptr;
    let mut output_arg = output_guard.ptr;
    let mut len_arg = len;
    let mut tone_curve_mode = params.tone_curve_mode;
    let mut gamut_mode = params.gamut_mode;
    let mut render_contrast = params.render_contrast;
    let mut render_saturation = params.render_saturation;
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 9] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut linear_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut tone_curve_mode as *mut u32).cast(),
        (&mut gamut_mode as *mut u32).cast(),
        (&mut render_contrast as *mut f32).cast(),
        (&mut render_saturation as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    launch_and_wait(driver, function, input.len(), &mut args)?;

    let mut output = vec![[0.0; 4]; input.len()];
    check(
        (driver.cu_memcpy_dtoh)(output.as_mut_ptr().cast(), output_guard.ptr, byte_len),
        "cuMemcpyDtoH",
    )?;

    drop(output_guard);
    drop(linear_guard);
    drop(input_guard);
    drop(module_guard);
    drop(context_guard);
    Ok(output)
}

unsafe fn run_noise_reduction_kernel(
    driver: &CudaDriver,
    ordinal: c_int,
    input: &[[f32; 4]],
    params: NoiseReductionParams,
) -> Result<Vec<[f32; 4]>, String> {
    let mut device = 0;
    check((driver.cu_device_get)(&mut device, ordinal), "cuDeviceGet")?;

    let mut context: CuContext = ptr::null_mut();
    check(
        (driver.cu_ctx_create)(&mut context, 0, device),
        "cuCtxCreate_v2",
    )?;
    let context_guard = ContextGuard { driver, context };

    let mut module: CuModule = ptr::null_mut();
    check(
        (driver.cu_module_load_data)(&mut module, NOISE_REDUCTION_PTX.as_ptr().cast()),
        "cuModuleLoadData",
    )?;
    let module_guard = ModuleGuard { driver, module };

    let mut function: CuFunction = ptr::null_mut();
    check(
        (driver.cu_module_get_function)(
            &mut function,
            module_guard.module,
            c"noise_reduction".as_ptr(),
        ),
        "cuModuleGetFunction",
    )?;

    let byte_len = mem::size_of_val(input);
    let mut input_device = 0;
    let mut output_device = 0;
    check(
        (driver.cu_mem_alloc)(&mut input_device, byte_len),
        "cuMemAlloc input",
    )?;
    let input_guard = DeviceAllocation {
        driver,
        ptr: input_device,
    };
    check(
        (driver.cu_mem_alloc)(&mut output_device, byte_len),
        "cuMemAlloc output",
    )?;
    let output_guard = DeviceAllocation {
        driver,
        ptr: output_device,
    };

    check(
        (driver.cu_memcpy_htod)(input_guard.ptr, input.as_ptr().cast(), byte_len),
        "cuMemcpyHtoD",
    )?;

    let len = input.len() as u32;
    let mut input_arg = input_guard.ptr;
    let mut output_arg = output_guard.ptr;
    let mut len_arg = len;
    let mut width = params.width;
    let mut height = params.height;
    let mut radius = params.radius.min(5);
    let mut luma_strength = params.luma_strength.clamp(0.0, 1.0);
    let mut chroma_strength = params.chroma_strength.clamp(0.0, 1.0);
    let mut spatial_sigma = params.spatial_sigma.max(0.25);
    let mut range_sigma = params.range_sigma.max(0.005);
    let mut edge_protection = params.edge_protection.max(0.0);
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 12] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut width as *mut u32).cast(),
        (&mut height as *mut u32).cast(),
        (&mut radius as *mut u32).cast(),
        (&mut luma_strength as *mut f32).cast(),
        (&mut chroma_strength as *mut f32).cast(),
        (&mut spatial_sigma as *mut f32).cast(),
        (&mut range_sigma as *mut f32).cast(),
        (&mut edge_protection as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    launch_and_wait(driver, function, input.len(), &mut args)?;

    let mut output = vec![[0.0; 4]; input.len()];
    check(
        (driver.cu_memcpy_dtoh)(output.as_mut_ptr().cast(), output_guard.ptr, byte_len),
        "cuMemcpyDtoH",
    )?;

    drop(output_guard);
    drop(input_guard);
    drop(module_guard);
    drop(context_guard);
    Ok(output)
}

unsafe fn launch_and_wait(
    driver: &CudaDriver,
    function: CuFunction,
    input_len: usize,
    args: &mut [*mut c_void],
) -> Result<(), String> {
    let blocks = input_len.div_ceil(THREADS_PER_BLOCK) as c_uint;
    check(
        (driver.cu_launch_kernel)(
            function,
            blocks,
            1,
            1,
            THREADS_PER_BLOCK as c_uint,
            1,
            1,
            0,
            ptr::null_mut(),
            args.as_mut_ptr(),
            ptr::null_mut(),
        ),
        "cuLaunchKernel",
    )?;
    check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")
}

unsafe fn launch_and_time(
    driver: &CudaDriver,
    function: CuFunction,
    input_len: usize,
    args: &mut [*mut c_void],
) -> Result<Option<f32>, String> {
    let events = CudaEventPair::new(driver).ok();
    if let Some(events) = events.as_ref() {
        events.record_start()?;
    }
    let blocks = input_len.div_ceil(THREADS_PER_BLOCK) as c_uint;
    check(
        (driver.cu_launch_kernel)(
            function,
            blocks,
            1,
            1,
            THREADS_PER_BLOCK as c_uint,
            1,
            1,
            0,
            ptr::null_mut(),
            args.as_mut_ptr(),
            ptr::null_mut(),
        ),
        "cuLaunchKernel",
    )?;
    if let Some(events) = events.as_ref() {
        events.record_stop()?;
        events.elapsed_ms()
    } else {
        check((driver.cu_ctx_synchronize)(), "cuCtxSynchronize")?;
        Ok(None)
    }
}

unsafe fn launch_without_sync(
    driver: &CudaDriver,
    function: CuFunction,
    input_len: usize,
    args: &mut [*mut c_void],
) -> Result<(), String> {
    let blocks = input_len.div_ceil(THREADS_PER_BLOCK) as c_uint;
    check(
        (driver.cu_launch_kernel)(
            function,
            blocks,
            1,
            1,
            THREADS_PER_BLOCK as c_uint,
            1,
            1,
            0,
            ptr::null_mut(),
            args.as_mut_ptr(),
            ptr::null_mut(),
        ),
        "cuLaunchKernel",
    )
}

unsafe fn launch_sequence_timed(
    driver: &CudaDriver,
    run: impl FnOnce(&CudaDriver, Option<&CudaEventPair<'_>>) -> Result<(), String>,
) -> Result<Option<f32>, String> {
    let events = CudaEventPair::new(driver).ok();
    if let Some(events) = events.as_ref() {
        events.record_start()?;
    }
    run(driver, events.as_ref())?;
    if let Some(events) = events.as_ref() {
        events.record_stop()?;
        events.elapsed_ms()
    } else {
        Ok(None)
    }
}

unsafe fn launch_normalize_base_log_device(
    driver: &CudaDriver,
    function: CuFunction,
    input_device: CuDevicePtr,
    output_device: CuDevicePtr,
    len: usize,
    params: NormalizeBaseLogParams,
) -> Result<(), String> {
    let mut input_arg = input_device;
    let mut output_arg = output_device;
    let mut len_arg = len as u32;
    let mut black0 = params.black[0];
    let mut black1 = params.black[1];
    let mut black2 = params.black[2];
    let mut base0 = params.base[0];
    let mut base1 = params.base[1];
    let mut base2 = params.base[2];
    let mut gain0 = params.density_gains[0];
    let mut gain1 = params.density_gains[1];
    let mut gain2 = params.density_gains[2];
    let mut chroma_gain = params.chroma_density_gain.clamp(0.5, 2.0);
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 14] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut black0 as *mut f32).cast(),
        (&mut black1 as *mut f32).cast(),
        (&mut black2 as *mut f32).cast(),
        (&mut base0 as *mut f32).cast(),
        (&mut base1 as *mut f32).cast(),
        (&mut base2 as *mut f32).cast(),
        (&mut gain0 as *mut f32).cast(),
        (&mut gain1 as *mut f32).cast(),
        (&mut gain2 as *mut f32).cast(),
        (&mut chroma_gain as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    launch_without_sync(driver, function, len, &mut args)
}

unsafe fn launch_density_mapping_device(
    driver: &CudaDriver,
    function: CuFunction,
    input_device: CuDevicePtr,
    output_device: CuDevicePtr,
    len: usize,
    params: DensityMappingParams,
) -> Result<(), String> {
    let mut input_arg = input_device;
    let mut output_arg = output_device;
    let mut len_arg = len as u32;
    let mut black0 = params.black[0];
    let mut black1 = params.black[1];
    let mut black2 = params.black[2];
    let mut white0 = params.white[0];
    let mut white1 = params.white[1];
    let mut white2 = params.white[2];
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 10] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut black0 as *mut f32).cast(),
        (&mut black1 as *mut f32).cast(),
        (&mut black2 as *mut f32).cast(),
        (&mut white0 as *mut f32).cast(),
        (&mut white1 as *mut f32).cast(),
        (&mut white2 as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    launch_without_sync(driver, function, len, &mut args)
}

unsafe fn launch_noise_reduction_device(
    driver: &CudaDriver,
    function: CuFunction,
    input_device: CuDevicePtr,
    output_device: CuDevicePtr,
    len: usize,
    params: NoiseReductionParams,
) -> Result<(), String> {
    let mut input_arg = input_device;
    let mut output_arg = output_device;
    let mut len_arg = len as u32;
    let mut width = params.width;
    let mut height = params.height;
    let mut radius = params.radius.min(5);
    let mut luma_strength = params.luma_strength.clamp(0.0, 1.0);
    let mut chroma_strength = params.chroma_strength.clamp(0.0, 1.0);
    let mut spatial_sigma = params.spatial_sigma.max(0.25);
    let mut range_sigma = params.range_sigma.max(0.005);
    let mut edge_protection = params.edge_protection.max(0.0);
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 12] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut width as *mut u32).cast(),
        (&mut height as *mut u32).cast(),
        (&mut radius as *mut u32).cast(),
        (&mut luma_strength as *mut f32).cast(),
        (&mut chroma_strength as *mut f32).cast(),
        (&mut spatial_sigma as *mut f32).cast(),
        (&mut range_sigma as *mut f32).cast(),
        (&mut edge_protection as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    launch_without_sync(driver, function, len, &mut args)
}

unsafe fn launch_render_srgb_device(
    driver: &CudaDriver,
    function: CuFunction,
    input_device: CuDevicePtr,
    output_linear_device: CuDevicePtr,
    output_device: CuDevicePtr,
    len: usize,
    params: RenderSrgbParams,
) -> Result<(), String> {
    let mut input_arg = input_device;
    let mut linear_arg = output_linear_device;
    let mut output_arg = output_device;
    let mut len_arg = len as u32;
    let mut tone_curve_mode = params.tone_curve_mode;
    let mut gamut_mode = params.gamut_mode;
    let mut render_contrast = params.render_contrast;
    let mut render_saturation = params.render_saturation;
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 9] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut linear_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut tone_curve_mode as *mut u32).cast(),
        (&mut gamut_mode as *mut u32).cast(),
        (&mut render_contrast as *mut f32).cast(),
        (&mut render_saturation as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    launch_without_sync(driver, function, len, &mut args)
}

unsafe fn launch_display_srgb_device(
    driver: &CudaDriver,
    function: CuFunction,
    input_device: CuDevicePtr,
    output_device: CuDevicePtr,
    len: usize,
    input_color_space: u32,
) -> Result<(), String> {
    let mut input_arg = input_device;
    let mut output_arg = output_device;
    let mut len_arg = len as u32;
    let mut input_color_space_arg = input_color_space;
    let mut args: [*mut c_void; 4] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut input_color_space_arg as *mut u32).cast(),
    ];
    launch_without_sync(driver, function, len, &mut args)
}

unsafe fn launch_neutral_density_device(
    driver: &CudaDriver,
    function: CuFunction,
    input_device: CuDevicePtr,
    output_device: CuDevicePtr,
    len: usize,
    params: NeutralDensityParams,
) -> Result<(), String> {
    let mut input_arg = input_device;
    let mut output_arg = output_device;
    let mut len_arg = len as u32;
    let mut base_r = params.base[0];
    let mut base_g = params.base[1];
    let mut base_b = params.base[2];
    let mut black_r = params.black[0];
    let mut black_g = params.black[1];
    let mut black_b = params.black[2];
    let mut white_r = params.white[0];
    let mut white_g = params.white[1];
    let mut white_b = params.white[2];
    let mut gain_r = params.gains[0];
    let mut gain_g = params.gains[1];
    let mut gain_b = params.gains[2];
    let mut soft_shoulder = params.soft_shoulder;
    let mut epsilon = params.epsilon.max(1.0e-12);
    let mut args: [*mut c_void; 17] = [
        (&mut input_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut len_arg as *mut u32).cast(),
        (&mut base_r as *mut f32).cast(),
        (&mut base_g as *mut f32).cast(),
        (&mut base_b as *mut f32).cast(),
        (&mut black_r as *mut f32).cast(),
        (&mut black_g as *mut f32).cast(),
        (&mut black_b as *mut f32).cast(),
        (&mut white_r as *mut f32).cast(),
        (&mut white_g as *mut f32).cast(),
        (&mut white_b as *mut f32).cast(),
        (&mut gain_r as *mut f32).cast(),
        (&mut gain_g as *mut f32).cast(),
        (&mut gain_b as *mut f32).cast(),
        (&mut soft_shoulder as *mut f32).cast(),
        (&mut epsilon as *mut f32).cast(),
    ];
    launch_without_sync(driver, function, len, &mut args)
}

unsafe fn launch_bayer_proxy_device(
    driver: &CudaDriver,
    function: CuFunction,
    mosaic_device: CuDevicePtr,
    output_device: CuDevicePtr,
    output_len: usize,
    constants: &[u32],
) -> Result<(), String> {
    let mut mosaic_arg = mosaic_device;
    let mut output_arg = output_device;
    let mut output_count = output_len as u32;
    let mut raw_width = constants[1];
    let mut raw_height = constants[2];
    let mut active_left = constants[3];
    let mut active_top = constants[4];
    let mut proxy_width = constants[5];
    let mut proxy_height = constants[6];
    let mut cfa_filters = constants[7];
    let mut black0 = f32::from_bits(constants[8]);
    let mut black1 = f32::from_bits(constants[9]);
    let mut black2 = f32::from_bits(constants[10]);
    let mut black3 = f32::from_bits(constants[11]);
    let mut white_level = f32::from_bits(constants[12]);
    let mut cfa_to_rgb_packed = constants[13];
    let mut args: [*mut c_void; 16] = [
        (&mut mosaic_arg as *mut CuDevicePtr).cast(),
        (&mut output_arg as *mut CuDevicePtr).cast(),
        (&mut output_count as *mut u32).cast(),
        (&mut raw_width as *mut u32).cast(),
        (&mut raw_height as *mut u32).cast(),
        (&mut active_left as *mut u32).cast(),
        (&mut active_top as *mut u32).cast(),
        (&mut proxy_width as *mut u32).cast(),
        (&mut proxy_height as *mut u32).cast(),
        (&mut cfa_filters as *mut u32).cast(),
        (&mut black0 as *mut f32).cast(),
        (&mut black1 as *mut f32).cast(),
        (&mut black2 as *mut f32).cast(),
        (&mut black3 as *mut f32).cast(),
        (&mut white_level as *mut f32).cast(),
        (&mut cfa_to_rgb_packed as *mut u32).cast(),
    ];
    launch_without_sync(driver, function, output_len, &mut args)
}

struct CudaEventPair<'a> {
    driver: &'a CudaDriver,
    start: CuEvent,
    stop: CuEvent,
}

impl<'a> CudaEventPair<'a> {
    unsafe fn new(driver: &'a CudaDriver) -> Result<Self, String> {
        let (Some(cu_event_create), Some(_), Some(_), Some(_), Some(_)) = (
            driver.cu_event_create,
            driver.cu_event_destroy,
            driver.cu_event_record,
            driver.cu_event_synchronize,
            driver.cu_event_elapsed_time,
        ) else {
            return Err("CUDA event API is not available from nvcuda.dll".to_string());
        };
        let mut start = ptr::null_mut();
        let mut stop = ptr::null_mut();
        check(cu_event_create(&mut start, 0), "cuEventCreate start")?;
        check(cu_event_create(&mut stop, 0), "cuEventCreate stop")?;
        Ok(Self {
            driver,
            start,
            stop,
        })
    }

    unsafe fn record_start(&self) -> Result<(), String> {
        let Some(cu_event_record) = self.driver.cu_event_record else {
            return Err("cuEventRecord was not loaded".to_string());
        };
        check(
            cu_event_record(self.start, ptr::null_mut()),
            "cuEventRecord start",
        )
    }

    unsafe fn record_stop(&self) -> Result<(), String> {
        let Some(cu_event_record) = self.driver.cu_event_record else {
            return Err("cuEventRecord was not loaded".to_string());
        };
        check(
            cu_event_record(self.stop, ptr::null_mut()),
            "cuEventRecord stop",
        )
    }

    unsafe fn elapsed_ms(&self) -> Result<Option<f32>, String> {
        let Some(cu_event_synchronize) = self.driver.cu_event_synchronize else {
            return Err("cuEventSynchronize was not loaded".to_string());
        };
        let Some(cu_event_elapsed_time) = self.driver.cu_event_elapsed_time else {
            return Err("cuEventElapsedTime was not loaded".to_string());
        };
        check(cu_event_synchronize(self.stop), "cuEventSynchronize stop")?;
        let mut elapsed = 0.0f32;
        check(
            cu_event_elapsed_time(&mut elapsed, self.start, self.stop),
            "cuEventElapsedTime",
        )?;
        Ok(Some(elapsed))
    }
}

impl Drop for CudaEventPair<'_> {
    fn drop(&mut self) {
        if let Some(cu_event_destroy) = self.driver.cu_event_destroy {
            if !self.stop.is_null() {
                let _ = unsafe { cu_event_destroy(self.stop) };
            }
            if !self.start.is_null() {
                let _ = unsafe { cu_event_destroy(self.start) };
            }
        }
    }
}

struct ContextGuard<'a> {
    driver: &'a CudaDriver,
    context: CuContext,
}

impl Drop for ContextGuard<'_> {
    fn drop(&mut self) {
        if !self.context.is_null() {
            let _ = unsafe { (self.driver.cu_ctx_destroy)(self.context) };
        }
    }
}

struct ModuleGuard<'a> {
    driver: &'a CudaDriver,
    module: CuModule,
}

impl Drop for ModuleGuard<'_> {
    fn drop(&mut self) {
        if !self.module.is_null() {
            let _ = unsafe { (self.driver.cu_module_unload)(self.module) };
        }
    }
}

struct DeviceAllocation<'a> {
    driver: &'a CudaDriver,
    ptr: CuDevicePtr,
}

impl Drop for DeviceAllocation<'_> {
    fn drop(&mut self) {
        if self.ptr != 0 {
            let _ = unsafe { (self.driver.cu_mem_free)(self.ptr) };
        }
    }
}

fn check(result: CuResult, operation: &'static str) -> Result<(), String> {
    if result == CUDA_SUCCESS {
        Ok(())
    } else {
        Err(format!("{operation} returned CUDA error code {result}"))
    }
}

fn query_cuda_memory(driver: &CudaDriver) -> CudaMemoryInfo {
    let Some(cu_mem_get_info) = driver.cu_mem_get_info else {
        return CudaMemoryInfo::default();
    };
    let mut free = 0usize;
    let mut total = 0usize;
    if unsafe { cu_mem_get_info(&mut free, &mut total) } == CUDA_SUCCESS {
        CudaMemoryInfo {
            free_bytes: Some(free as u64),
            total_bytes: Some(total as u64),
        }
    } else {
        CudaMemoryInfo::default()
    }
}

fn format_cuda_uuid(bytes: [u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn format_cuda_luid(bytes: [c_char; 8]) -> String {
    let raw = bytes.map(|value| value as u8);
    let low = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let high = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    format!("{high:08X}:{low:08X}")
}

unsafe fn load_symbol<T: Copy>(module: HMODULE, name: &'static CStr) -> Option<T> {
    let proc = GetProcAddress(module, PCSTR(name.as_ptr().cast()))?;
    Some(mem::transmute_copy(&proc))
}
