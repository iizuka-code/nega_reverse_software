# SilverTurn GPU Processing Current Structure

Last updated: 2026-05-23

この文書は、現時点の SilverTurn の GPU 処理まわりを、実装の事実に沿って整理したものです。
設計理想ではなく、現在のコードがどう動くか、どこまで GPU に乗っていて、どこが CPU に残っているかを明確にします。

## 要約

現在の SilverTurn は、Windows では D3D12 を production 用の GPU 経路として使います。
NVIDIA RTX 3070 Laptop GPU のような外部 GPU がある場合、起動時に DXGI から GPU 一覧と専用 VRAM の空き予算を読み、空き専用 VRAM が最も大きい D3D12 アダプタを自動選択します。

CUDA は検出とセルフテストには対応しています。ただし、現時点の preview/export production 経路は CUDA ではなく D3D12 です。UI 上で CUDA を選べるのは、CUDA ドライバーやデバイスが動くかを確認する診断用途です。

RAW ファイルを選択したとき、RAW ファイルそのものを無制限に GPU メモリへ常駐させる設計ではありません。安全のため、CPU/LibRaw で必要なファイル解析や unpack を行い、GPU が処理する段階で、モザイクまたは RGB float 画像を D3D12 バッファへアップロードします。D3D12 側は reusable な thread-local context と grow-only buffer を持ち、preview/export のたびに device/pipeline/buffer を作り直さないようにしています。

GPU が担当する主な処理:

- 起動時の D3D12 GPU 選択
- Bayer RAW から 0.5x RGB sensor proxy を作る処理
- CPU RGB32F と GPU RGBA32F の恒等変換検証
- neutral-density 反転の per-pixel 本体処理
- region-density 反転の normalize/base/log、density mapping、noise reduction、positive render
- Linear Rec.2020 / linear RGB から display sRGB への表示変換
- D3D12 / CUDA self-test

CPU に残っている主な処理:

- RAW ファイル open、メタデータ解析、LibRaw unpack
- FFF TIFF/3F 本体デコード
- 非 Bayer RAW や未対応 RAW の fallback demosaic
- film base 推定、ROI 統計、percentile/range 設定
- preview MIP / tile 合成
- egui への texture upload
- 書き出しファイルの resize と encode
- CUDA production preview/export

## 主要ファイル

| ファイル | 役割 |
|---|---|
| `crates/silverturn-core/src/gpu.rs` | GPU 設定、GPU 一覧、GPU 選択、CPU/GPU pixel format 変換、D3D12/CUDA 呼び出しの public wrapper、self-test |
| `crates/silverturn-core/src/gpu/d3d12_smoke.rs` | Windows D3D12 実装。DXGI adapter 選択、D3D12 device/context/cache、HLSL compile、dispatch、readback |
| `crates/silverturn-core/src/gpu/cuda_driver.rs` | CUDA Driver API の動的ロード、CUDA device 列挙、CUDA smoke kernels |
| `crates/silverturn-core/src/gpu/*.hlsl` | D3D12 compute shader 群 |
| `crates/silverturn-core/src/render/engine.rs` | RenderEngine、proxy/stage/tile cache、preview/export replay、GPU display transform の接続 |
| `crates/silverturn-core/src/color/neutral_negative.rs` | neutral-density / region-density の CPU reference と GPU production hook |
| `crates/silverturn-io/src/loader.rs` | source/proxy/export decode の入口。RAW feature の有無もここで分岐 |
| `crates/silverturn-io/src/raw.rs` | LibRaw 経路、Bayer sensor proxy、FFF TIFF/3F 経路、RAW export decode |
| `crates/silverturn-app/src/backend.rs` | preview/export worker、BackendCommand、RenderEngine への GPU config 配布 |
| `crates/silverturn-ui/src/app/state.rs` | UI 状態、起動時 GPU 環境確認 thread、startup splash 用状態 |
| `crates/silverturn-ui/src/app/methods.rs` | startup probe 結果の反映、GPU self-test、GPU config 切替、render/export request |
| `crates/silverturn-ui/src/ui/preferences.rs` | 環境設定 > GPU タブ |

## GPU 設定モデル

GPU 設定の中心は `GpuSelectionConfig` です。

場所:

- `crates/silverturn-core/src/gpu.rs`

主なフィールド:

| フィールド | 意味 |
|---|---|
| `gpu_mode` | `Auto` / `Off` / `Custom` |
| `use_gpu_display` | display 変換に GPU を使うか |
| `use_gpu_processing` | preview/processing に GPU を使うか |
| `use_gpu_export` | export に GPU を使うか |
| `debug_gpu_identity` | GPU 恒等変換デバッグ用 |
| `processing_backend` | `Auto` / `Cpu` / `D3d12` / `Cuda` / `Metal` |
| `export_backend` | export 用 backend 指定 |
| `display_backend` | display 用 backend 指定 |
| `gpu_index` | 選択 GPU の index。UI 起動時はここを pin する |
| `selected_d3d12_identity` | D3D12 production adapter の identity。実行時は LUID、永続再解決は name/vendor/device/VRAM を使う |
| `force_gpu_name` | 選択 GPU 名の pin |
| `prefer_high_performance_gpu` | discrete/high-performance GPU 優先 |
| `tile_size` | tile サイズ設定 |
| `tile_halo` | tile halo 設定 |

デフォルトでは GPU display / processing / export は true です。ただし、実際に GPU 経路へ入るには backend が D3D12 であり、かつ D3D12 adapter が選択できる必要があります。

## GPU デバイス情報

GPU 一覧は `GpuDeviceInfo` で表現します。

主なフィールド:

| フィールド | 意味 |
|---|---|
| `index` | SilverTurn 内の device index。0 は CPU reference |
| `name` | GPU 名 |
| `vendor` | NVIDIA / AMD / Intel など |
| `device_type` | Cpu / Integrated / Discrete / Unknown |
| `api_backend` | Cpu / D3d12 / Cuda / Metal |
| `is_integrated` | 内蔵 GPU 判定 |
| `is_discrete` | 外部/独立 GPU 判定 |
| `memory_total_mb` | 専用 VRAM 量。D3D12 では DXGI の `DedicatedVideoMemory` |
| `memory_available_mb` | 使用可能な専用 VRAM 予算 |
| `adapter_luid_low` / `adapter_luid_high` | DXGI adapter LUID。`ID3D12Device::GetAdapterLuid()` の実行時照合に使う |
| `vendor_id` / `device_id` | DXGI `VendorId` / `DeviceId` |
| `subsystem_id` / `revision` | 取得できる場合の DXGI subtype 情報 |
| `dedicated_video_memory_bytes` | DXGI `DedicatedVideoMemory` の byte 値 |
| `is_software_adapter` | software adapter 判定 |

`memory_available_mb` は、D3D12 adapter については DXGI `QueryVideoMemoryInfo` の `Budget - CurrentUsage` から計算します。
ただし、ここが重要です。内蔵 GPU は shared system memory を非常に大きく報告する場合があるため、現在は必ず `DedicatedVideoMemory` で上限をかけています。

つまり:

```text
available_mb = min(DXGI local budget - current usage, dedicated_vram_mb)
```

これにより、内蔵 GPU が「共有メモリが大きい」だけで RTX より優先される事故を防いでいます。

`selected_d3d12_identity` は、設定保存時に LUID だけへ依存しません。Windows の再起動や driver 状態で LUID が変わる可能性があるため、保存後の再選択では `name`、`vendor_id`、`device_id`、`dedicated_video_memory_bytes`、software adapter 判定も使います。一方、実際に `D3D12CreateDevice` が返した device の検証では、`ID3D12Device::GetAdapterLuid()` の LUID を DXGI 列挙結果へ逆引きし、選択 adapter と actual device adapter が一致することを確認します。

## D3D12 production dispatch の証明ログ

`SILVERTURN_GPU_TRACE=1` のとき、production D3D12 dispatch ごとに `GpuTraceRecord` が stderr と UI の GPU タブへ出ます。

記録する主な項目:

- requested backend
- processing / export / display backend
- `gpu_mode`
- `use_gpu_display` / `use_gpu_processing` / `use_gpu_export`
- `gpu_index`
- `force_gpu_name`
- `selected_d3d12_identity`
- selected adapter の name / LUID / vendor_id / device_id / dedicated VRAM
- actual device adapter の name / LUID / vendor_id / device_id / dedicated VRAM
- shader name
- dispatch group count
- upload / default heap / readback bytes
- CPU upload / submit-wait / readback ms
- D3D12 GPU timestamp ms
- `QueryVideoMemoryInfo` の budget / current_usage / available before-after
- fallback の有無と理由

`SILVERTURN_GPU_REQUIRE=1` のときは、CPU fallback で見た目だけ成功させません。adapter が見つからない、`D3D12CreateDevice` が失敗する、selected/actual LUID が一致しない、shader compile / upload / dispatch / readback が失敗する、GPU が無効になっている、D3D12 production を要求したのに CPU/CUDA/Metal へ落ちる、などは明示エラーにします。通常モードでは従来どおり安全な CPU fallback を残します。

UI の `環境設定 > GPU` では、直近 dispatch の selected adapter と actual adapter を並べて表示します。不一致、fallback、または actual adapter が NVIDIA RTX 3070 Laptop GPU ではない場合は警告色で表示します。CUDA は検出と self-test 用であり、production preview/export は現時点では D3D12 です。

## 起動時 GPU 選択

UI 起動時の流れは次の通りです。

```mermaid
flowchart TD
    A["SilverTurnUi::new()"] --> B["ProcessingBackend::new()"]
    B --> C["preview worker starts"]
    B --> D["export worker starts"]
    A --> E["spawn startup environment probe thread"]
    E --> F["list_available_gpus()"]
    F --> G["enumerate D3D12 adapters via DXGI"]
    F --> H["enumerate CUDA devices via nvcuda.dll"]
    G --> I["query dedicated VRAM and available local budget"]
    I --> J["cap available memory to dedicated VRAM"]
    F --> K["preferred_d3d12_gpu_config_from_devices()"]
    K --> L["send StartupInitResult to UI"]
    A --> M["show silverturn splash for minimum duration"]
    L --> N["apply_startup_environment()"]
    N --> O["BackendCommand::ConfigureGpu broadcast"]
    O --> P["preview/export RenderEngine store same GPU config"]
    M --> Q["after splash: open launch file or watch-folder import"]
```

関係するコード:

- `SilverTurnUi::new()`
- `poll_startup_environment()`
- `apply_startup_environment()`
- `draw_startup_splash()`
- `preferred_d3d12_gpu_config_from_devices()`
- `ProcessingBackend::submit(BackendCommand::ConfigureGpu)`

起動スプラッシュの最小表示時間は `STARTUP_SPLASH_MIN_DURATION = 1600ms` です。
この間に GPU 一覧、VRAM、driver 状況を調べます。GPU 検出が終わっても 1600ms 未満ならスプラッシュを維持し、検出が遅い場合は結果が来るまで待ちます。

### D3D12 adapter の優先順位

現在の `preferred_d3d12_rank()` は、おおまかに次の順で GPU を選びます。

1. 使用可能な専用 VRAM が大きい
2. NVIDIA / GeForce / RTX / GTX 名を持つ
3. discrete GPU である
4. high-performance GPU らしい名前である
5. 専用 VRAM 総量が大きい
6. 先に列挙された adapter

この優先順位により、RTX 3070 Laptop GPU が AMD 内蔵 GPU より優先されます。

実機で確認済みの例:

```text
[1] NVIDIA GeForce RTX 3070 Laptop GPU | backend=d3d12 | memory_mb=8018 | available_mb=7250
[2] AMD Radeon(TM) Graphics            | backend=d3d12 | memory_mb=496  | available_mb=496
[3] AMD Radeon(TM) Graphics            | backend=d3d12 | memory_mb=496  | available_mb=496
[4] NVIDIA GeForce RTX 3070 Laptop GPU | backend=cuda  | memory_mb=8191 | available_mb=unknown
```

## Backend worker 構造

UI と実処理は分離されています。

`ProcessingBackend` は preview worker と export worker を持ちます。

```mermaid
flowchart LR
    UI["SilverTurnUi"] --> Submit["ProcessingBackend::submit"]
    Submit --> PreviewTx["preview_tx"]
    Submit --> ExportTx["export_tx"]
    PreviewTx --> PreviewWorker["preview worker thread"]
    ExportTx --> ExportWorker["export worker thread"]
    PreviewWorker --> PreviewEngine["RenderEngine<IoRenderSourceProvider>"]
    ExportWorker --> ExportEngine["RenderEngine<IoRenderSourceProvider>"]
    PreviewEngine --> Events["BackendEvent"]
    ExportEngine --> Events
    Events --> UI
```

preview worker が受ける主な command:

| Command | 目的 |
|---|---|
| `OpenSourcePreview` | 読み込んだだけの source preview を作る |
| `OpenAsset` | 現在画像の processed preview を作る |
| `RenderPreview` | 既存 asset から processed preview を作る |
| `PrefetchNeighbors` | フォルダ内画像の source thumbnail/proxy を先読み |
| `PrefetchProcessed` | 反転後 batch thumbnail/proxy を順次生成 |
| `AutoCropBatch` | 複数画像の auto crop 推定 |
| `SampleWhiteBalance` | 元ソースから WB サンプル |

export worker が受ける主な command:

| Command | 目的 |
|---|---|
| `QueueExport` | 複数画像を順次 export |
| `ConfigureGpu` | export worker 側の GPU config 更新 |
| `ClearRenderCaches` | export worker 側 cache clear |
| `Cancel` | export cancel |

`ConfigureGpu` と `ClearRenderCaches` は preview worker と export worker の両方へ送られます。
これにより、UI の GPU 設定変更が preview/export の両方に反映されます。

## RenderEngine のキャッシュ層

`RenderEngine` は次の cache を持ちます。

| Cache | 内容 |
|---|---|
| `metadata_cache` | `SourceAsset` |
| `proxy_cache` | `(source_revision, preview_spec_hash, decoder_mode)` ごとの proxy image |
| `proxy_cache_order` | proxy cache の LRU 順 |
| `stage_cache` | render stage ごとの中間画像 |
| `statistics_cache` | histogram / metrics / neutral report |
| `neutral_report_cache` | neutral negative report |
| `tile_cache` | preview display tile |

GPU config が変わると `set_gpu_selection_config()` が cache を clear します。
これは CPU/GPU や adapter の差分が古い proxy/stage に混ざることを避けるためです。

processed preview/proxy を作ったあと、不要になった source/proxy/stage/tile/stat cache は `release_render_caches_for_source()` で捨てるようになっています。
メモリ効率を優先するため、元 RAW 相当の重いデータをいつまでも持ち続けない方針です。

## Pixel format contract

GPU まわりで最重要の契約です。
以前の紫/シアンかぶり問題を避けるため、CPU と GPU の画素形式を明確に分けています。

### CPU 側

`ImageBuffer`:

```text
format: RGB32Float
channels: 3
dtype: f32
range: 0.0..1.0
row stride: width * 3 floats
bytes per row: width * 12
color order: R, G, B
alpha: none
```

### GPU 側

D3D12/CUDA 処理 buffer:

```text
logical format: RGBA32Float
channels: 4
dtype: f32
range: 0.0..1.0
row stride: width * 4 floats
bytes per row: width * 16
color order: R, G, B, A
alpha: always 1.0
```

D3D12 では texture ではなく `StructuredBuffer<float4>` / `RWStructuredBuffer<float4>` を使っています。
そのため、現在の production path では texture row padding の問題はありません。
D3D12 resource の format は `DXGI_FORMAT_UNKNOWN` です。

### 変換関数

| 関数 | 役割 |
|---|---|
| `image_to_gpu_rgba32f()` | CPU RGB32F を GPU RGBA32F へ展開。alpha は 1.0 固定 |
| `image_from_gpu_rgba32f()` | GPU RGBA32F から RGB だけを CPU ImageBuffer へ戻す。alpha は捨てる |
| `run_gpu_identity_roundtrip()` | RGB/RGBA 契約の恒等変換セルフテスト |

GPU に 3 channel RGB を 4 channel RGBA として直接渡すことは禁止です。
RGBA readback の alpha を blue などの color channel として読むことも禁止です。

### pixel debug

環境変数:

```powershell
$env:SILVERTURN_GPU_PIXEL_DEBUG='1'
```

これを有効にすると、upload/readback/display 境界で以下をログ出力します。

- width
- height
- channels
- dtype
- value range
- stride
- bytes per row
- texture/buffer format
- color space
- top-left / center / bottom-right sample

これは反転アルゴリズムの調整ではなく、GPU 入出力の正しさを追うためのログです。

## D3D12 実装

D3D12 実装は `crates/silverturn-core/src/gpu/d3d12_smoke.rs` にあります。
ファイル名に `smoke` とありますが、現在は self-test だけでなく production D3D12 path もここに入っています。

### HLSL shader

| Shader | 役割 |
|---|---|
| `d3d12_identity.hlsl` | RGBA32F 恒等変換 |
| `d3d12_bayer_proxy.hlsl` | Bayer RAW mosaic から 0.5x RGB sensor proxy |
| `d3d12_normalize_base_log.hlsl` | black/base 正規化と `D = -log10(T)` |
| `d3d12_density_mapping.hlsl` | density から positive linear への mapping |
| `d3d12_noise_reduction.hlsl` | film noise reduction |
| `d3d12_render_srgb.hlsl` | positive render + sRGB |
| `d3d12_render_linear_srgb.hlsl` | linear render 系 |
| `d3d12_display_srgb.hlsl` | display/output sRGB transform |
| `d3d12_neutral_density.hlsl` | neutral-density crop-and-invert production kernel |

### ProductionDensityPipelineCache

D3D12 production path は thread-local cache を持ちます。

主な保持物:

- `ID3D12Device`
- `ID3D12RootSignature`
- 各 shader の `ID3D12PipelineState`
- `ID3D12CommandQueue`
- `ID3D12CommandAllocator`
- `ID3D12GraphicsCommandList`
- `ID3D12Fence`
- timestamp query heap / readback buffer
- reusable buffers

`PRODUCTION_DENSITY_CACHE` は thread-local です。
preview worker と export worker は別 thread なので、それぞれ別の D3D12 cache を持ちます。

adapter が変わった場合は `adapter_key` が変わるため、cache を作り直します。現在の `adapter_key` は GPU index や名前だけではなく、D3D12 adapter LUID、vendor/device id、name を含みます。同じ adapter のままなら device / root signature / pipeline / command queue / buffer を再利用します。

cache 作成時は、選択済み `IDXGIAdapter` を `D3D12CreateDevice` に明示的に渡します。`nullptr` による OS 既定 adapter 任せは production path では使いません。device 作成後に `ID3D12Device::GetAdapterLuid()` を読み、その LUID を DXGI adapter 列挙へ逆引きして `actual_adapter` を得ます。`selected_adapter` と `actual_adapter` の LUID が一致しない場合、production cache 作成は失敗します。通常モードでは上位層が CPU fallback できますが、`SILVERTURN_GPU_REQUIRE=1` の診断モードでは fallback せず明示エラーになります。

### D3D12 buffer

主な buffer:

- input buffer
- density buffer
- p_linear buffer
- p_denoised buffer
- p_gamut_mapped buffer
- final_srgb buffer
- p_gamut_mapped readback
- final_srgb readback

production path では、通常は全 intermediate を CPU へ戻しません。
読み戻すのは基本的に:

- `P_gamut_mapped`
- `final_srgb`

です。

full diagnostic path では比較のために intermediate も読み戻せます。

### D3D12 execution

基本手順:

```text
CPU ImageBuffer / mosaic
-> upload heap
-> default heap UAV buffer
-> compute shader dispatch
-> resource barrier
-> readback heap
-> CPU ImageBuffer
```

command queue は compute queue type です。
dispatch 後は fence で同期し、readback buffer から CPU 側へ戻します。

production 実行ごとに `GpuTraceRecord` を更新します。記録される主な値:

- function name / shader name
- selected adapter と actual device adapter の name / LUID / vendor_id / device_id / dedicated VRAM
- input width/height/channels/format
- upload bytes / default heap bytes / readback bytes
- queue type と dispatch group count
- CPU upload / submit+wait / readback ms
- D3D12 timestamp query による GPU ms
- `QueryVideoMemoryInfo` local budget / current usage / available before-after
- fallback 有無と fallback reason

UI の `環境設定 > GPU` はこの直近 trace を表示します。これにより、タスクマネージャーで GPU 使用率が断続的でも、どの物理 D3D12 device 上で dispatch されたかを LUID と timestamp で確認できます。

### 診断用 environment variables

| 変数 | 意味 |
|---|---|
| `SILVERTURN_GPU_TRACE=1` | fallback と GPU trace を標準エラーへ出す |
| `SILVERTURN_GPU_REQUIRE=1` | GPU 失敗時に CPU fallback せずエラーにする |
| `SILVERTURN_GPU_STRESS_HOLD_MB=256` | stress test の default heap hold 量を MB 指定する |

stress/self-test:

```powershell
.\target\debug\silverturn.exe --gpu-adapter-self-test
.\target\debug\silverturn.exe --gpu-stress-test --backend d3d12 --adapter-name NVIDIA --seconds 15 --width 8192 --height 8192 --repeat 1000
```

`--gpu-stress-test` は指定 adapter で device を作り、256-512MB 程度の default heap buffer を予算内で確保し、identity compute shader を反復実行します。GPU timestamp、VRAM current_usage の変化、readback 検証結果を表示します。

Optimus 環境では、主解決は明示 adapter 選択と LUID 検証です。必要に応じて Windows の `設定 > システム > ディスプレイ > グラフィック > SilverTurn > 高パフォーマンス` を UI exe と CLI exe の両方へ設定してください。

## CUDA 実装

CUDA 実装は `crates/silverturn-core/src/gpu/cuda_driver.rs` にあります。

現在の CUDA は Driver API を動的にロードします。
CUDA Toolkit は不要で、NVIDIA driver が提供する `nvcuda.dll` を使います。

動的に解決する主な関数:

- `cuInit`
- `cuDeviceGetCount`
- `cuDeviceGet`
- `cuDeviceGetName`
- `cuDeviceTotalMem_v2`
- `cuCtxCreate_v2`
- `cuCtxDestroy_v2`
- `cuModuleLoadData`
- `cuModuleGetFunction`
- `cuMemAlloc_v2`
- `cuMemcpyHtoD_v2`
- `cuMemcpyDtoH_v2`
- `cuLaunchKernel`

CUDA で実装済みの用途:

- CUDA device enumeration
- RGBA32F identity smoke
- normalize/base/log smoke
- density mapping smoke
- noise reduction smoke
- render/sRGB smoke

CUDA で未実装の用途:

- production RAW proxy
- production preview
- production export

UI で CUDA を選んでも、production preview/export は D3D12 のままです。
これは、CUDA を選んだ結果 production が silently CPU fallback になるのを避けるための安全設計です。

## RAW proxy 経路

RAW proxy の入口:

- `decode_proxy_with_gpu()`
- `decode_raw_proxy_with_gpu()`

```mermaid
flowchart TD
    A["decode_proxy_with_gpu(asset, preview_spec, gpu_config)"] --> B{"file is RAW?"}
    B -- "no" --> C["decode_source()"]
    C --> D["downsample_to_max(max_proxy_dim)"]
    B -- "yes" --> E["decode_raw_proxy_with_gpu()"]
    E --> F{"FFF?"}
    F -- "yes" --> G["try decode_fff_tiff_source()"]
    G -- "ok" --> H["CPU TIFF/3F body decode + downsample"]
    G -- "fail" --> I["LibRaw camera fallback"]
    F -- "no" --> J{"max_proxy_dim != original?"}
    J -- "yes" --> K["decode_raw_sensor_proxy()"]
    K --> L{"Bayer raw_image exposed?"}
    L -- "yes + GPU config" --> M["run_gpu_bayer_sensor_proxy()"]
    L -- "yes + no GPU/fail" --> N["cpu_bayer_sensor_proxy()"]
    L -- "no" --> O["LibRaw cooked RGB fallback"]
    J -- "no" --> O
```

### Bayer RAW fast proxy

Bayer RAW の場合、LibRaw で `libraw_unpack()` して raw mosaic を取り出します。
ここでまだ full cooked RGB demosaic はしません。

取得する情報:

- `raw_width`
- `raw_height`
- `rawdata.raw_image`
- active area
- black levels
- white level
- CFA filters
- color descriptor

GPU が使える場合:

```text
u16 Bayer mosaic
-> u32 buffer へ変換
-> D3D12 d3d12_bayer_proxy.hlsl
-> 0.5x RGB linear proxy
-> ImageBuffer RGB32F
```

GPU が使えない、または失敗した場合:

1. CPU の `cpu_bayer_sensor_proxy()`
2. それも無理なら LibRaw cooked RGB

の順に fallback します。

### FFF

FFF は RW2 などの Bayer camera RAW と同一扱いしません。

現在の FFF 方針:

- まず TIFF/3F body image として読めるか確認
- 最大 body image を選ぶ
- 16bit RGB を保持する
- planar/interleaved、bits/sample、photometric 等をログする
- TIFF/3F として読めない場合は LibRaw camera RAW fallback を試す

FFF TIFF/3F decode は CPU 経路です。
現時点では FFF body decode を D3D12 に載せていません。

## source preview 経路

source preview は「読み込んだだけの画像」です。
ユーザーが反転を明示していない段階では、ネガ反転や色補正を実行しません。

流れ:

```mermaid
flowchart TD
    A["User selects file"] --> B["OpenSourcePreview"]
    B --> C["inspect_source()"]
    C --> D["render_source_preview_with_tiles()"]
    D --> E["source_proxy_image()"]
    E --> F["decode_proxy_with_gpu()"]
    F --> G["source proxy ImageBuffer"]
    G --> H["display_ready_clone_with_gpu()"]
    H --> I["D3D12 display_srgb if enabled, else CPU display transform"]
    I --> J["downsample_to_max(max_preview_dim)"]
    J --> K["PreviewReady"]
    K --> L["sourceDisplayed"]
```

重要:

- source preview では `processStarted` が出てはいけません
- inversion / film-base removal / LUT / tone / edit recipe は実行しません
- GPU が使われる場合でも、source preview で使われるのは RAW Bayer proxy と display sRGB 変換までです
- 色がおかしい場合は、反転アルゴリズムではなく decode / color transform / pixel format を疑います

## processed preview 経路

processed preview は、ユーザーが反転などを明示した後の画像です。

流れ:

```mermaid
flowchart TD
    A["User requests process/invert"] --> B["OpenAsset or RenderPreview"]
    B --> C["proxy_working_image()"]
    C --> D["decode_proxy_with_gpu()"]
    D --> E["render_working_image()"]
    E --> F["CaptureWhiteBalanced"]
    F --> G["CameraTransformed"]
    G --> H["WorkingSpace"]
    H --> I["RollNormalized"]
    I --> J["Inverted"]
    J --> K["ToneMapped"]
    K --> L["Edited"]
    L --> M["Geometry"]
    M --> N["cached_statistics()"]
    N --> O["compose_preview_tiles()"]
    O --> P["display_mip_image()"]
    P --> Q["display_ready_clone_with_gpu()"]
    Q --> R["tile composition on CPU"]
    R --> S["PreviewReady / processedDisplayed"]
```

### GPU が入る stage

`Inverted` stage の中で、roll profile に応じて GPU path が使われます。

主な path:

| roll profile / mode | GPU 関数 | 備考 |
|---|---|---|
| neutral-density crop-and-invert | `convert_neutral_negative_with_gpu()` | CPU で base/range/gain 推定後、D3D12 `neutral_density` kernel |
| region-density inversion | `invert_color_negative_density_with_gpu()` | CPU で base/percentile setup 後、D3D12 full density production |
| passthrough/source view | なし | 反転しない |

## neutral-density GPU path

入口:

- `convert_neutral_negative_with_gpu()`

CPU が担当すること:

- film base 推定
- base sanitize
- base density 計算
- sample pixels の relative density 作成
- density range 正規化
- midtone neutral gain 推定

GPU が担当すること:

- full image に対する per-pixel neutral-density 反転
- range mapping
- neutral gain
- soft shoulder

GPU 関数:

- `run_gpu_neutral_density_production()`
- D3D12: `run_neutral_density_production()`
- HLSL: `d3d12_neutral_density.hlsl`

失敗時:

- CPU reference `convert_neutral_negative()` に fallback
- report warning に GPU 失敗理由を残す

## region-density GPU path

入口:

- `invert_color_negative_density_with_gpu()`

CPU が担当すること:

- `prepare_region_negative()`
- base estimation
- density range selection
- percentile setup
- diagnostic 用 `S/T/D` 構築

GPU が担当すること:

- normalize/base/log
- density mapping
- noise reduction
- render

GPU 関数:

- `run_gpu_full_density_pipeline_production()`
- D3D12: `run_full_density_pipeline_production()`
- HLSL:
  - `d3d12_normalize_base_log.hlsl`
  - `d3d12_density_mapping.hlsl`
  - `d3d12_noise_reduction.hlsl`
  - `d3d12_render_srgb.hlsl`

production readback:

- `P_gamut_mapped`
- `final_srgb`

diagnostic readback:

- `D`
- `P_linear`
- `P_denoised`
- `P_gamut_mapped`
- `final_srgb`
- diff images

失敗時:

- CPU reference path に fallback
- report warning に GPU 失敗理由を残す

## display / export sRGB transform

表示用変換は `display_ready_clone_with_gpu()` で分岐します。

```text
if image.color_space == Srgb:
    clone
else if gpu_config exists and D3D12 succeeds:
    run_gpu_display_srgb()
else:
    CPU display_ready_clone()
```

`run_gpu_display_srgb()` は、入力 color space を code で shader に渡します。

| color space | code |
|---|---|
| LinearRec2020 | 1 |
| その他 | 0 |

Linear Rec.2020 の場合、CPU fallback と同じ Rec.2020 -> linear sRGB matrix を通してから sRGB encode します。
これにより、CPU/GPU で display 色がズレる問題を防いでいます。

## export 経路

export は preview proxy から書き出しません。
必ず元ソースを開き直します。

流れ:

```mermaid
flowchart TD
    A["QueueExport"] --> B["export worker"]
    B --> C["inspect_source(input_path)"]
    C --> D["export_replay()"]
    D --> E["decode_export_source()"]
    E --> F["full resolution source ImageBuffer"]
    F --> G["render_working_image(RenderKind::Full)"]
    G --> H["GPU inversion if enabled"]
    H --> I["apply_output_transform_with_gpu()"]
    I --> J["resize_export_image()"]
    J --> K["write_export_image()"]
    K --> L["TIFF / PNG / JPEG encode on CPU"]
```

重要:

- export は proxy cache を使わず、元 RAW/DNG/FFF 等を再度 decode します
- export の反転ロジックは preview と同じ `EditRecipe` / `RollProfile` を使います
- display sRGB output の場合、GPU display transform を使える
- 最終 file encode は CPU 側です

現在の export で GPU 使用率が断続的になりやすい理由:

- RAW decode は CPU/LibRaw
- FFF decode は CPU
- base/percentile/ROI 統計は CPU
- GPU kernel dispatch は高速で短時間に終わる
- readback がある
- resize/encode は CPU
- 画像ごとの export は順次処理

## GPU に実際に載るデータ

「ファイルをGPUメモリに入れる」という要求に対し、現在は安全のため次のように解釈しています。

| 対象 | GPU に載るか | 理由 |
|---|---:|---|
| RAW ファイル bytes 全体 | いいえ | LibRaw/format parser が CPU 側。無制限 VRAM 常駐は危険 |
| LibRaw unpack 後の Bayer mosaic | はい、Bayer proxy 生成時 | D3D12 Bayer proxy shader の input |
| CPU ImageBuffer RGB32F | はい、処理時に RGBA32F へ展開して upload | display/inversion/render 用 |
| D3D12 intermediate buffers | はい | density/p_linear/p_denoised/p_gamut/final_srgb |
| egui texture | CPU/UI 側から upload | 現在は GPU compute buffer と UI renderer texture は別系統 |
| export encoded bytes | いいえ | TIFF/PNG/JPEG encode は CPU |

RAW bytes 全体を VRAM に置く設計にしない理由:

- RAW parser/LibRaw は CPU library
- RAW format ごとに構造が違う
- FFF/TIFF/3F は IFD/planar/compression/ICC などがあり、単純な GPU buffer では扱えない
- VRAM を圧迫すると OS/driver 側で eviction や failure が起きる
- 現在の安全設計では、必要な decoded pixel buffer だけを bounded に GPU へ渡す

## UI の GPU 設定

環境設定 > GPU で確認できること:

- GPU preview/export acceleration の ON/OFF
- D3D12 production / CUDA diagnostics の選択
- GPU 一覧更新
- D3D12 または CUDA self-test
- 検出 GPU 一覧
- GPU が担当する処理
- CPU に残る処理

注意:

- CUDA を選んでも production preview/export は D3D12 です
- CUDA self-test は CUDA driver/device が使えるかの診断です
- GPU ON/OFF や adapter 変更時は cache が clear されます

## CLI / diagnostics

主な CLI:

```powershell
.\silverturn.exe --list-gpus
.\silverturn.exe --gpu-identity-self-test
.\silverturn.exe --gpu-self-test
.\silverturn.exe --cuda-self-test
```

`--list-gpus`:

- CPU reference
- D3D12 adapters
- CUDA devices

を表示します。

`--gpu-identity-self-test`:

- red
- green
- blue
- white
- color negative-like orange `230,120,80,255`

を GPU roundtrip し、RGB/RGBA channel order が壊れていないことを確認します。

`--gpu-self-test`:

- D3D12 Bayer proxy
- normalize/base/log
- density mapping
- noise reduction
- render
- display transform

を CPU reference と比較します。

`--cuda-self-test`:

- CUDA identity
- normalize/base/log
- density mapping
- noise reduction
- render

を CPU reference と比較します。

## エラー時の安全設計

GPU 関数は、次の条件ではエラーを返し、呼び出し元は CPU reference へ fallback します。

- `gpu_mode == Off`
- `use_gpu_processing == false`
- backend が CPU / CUDA / Metal で、D3D12 production 関数が要求された
- Windows 以外で D3D12 関数を呼んだ
- adapter が見つからない
- shader compile に失敗
- D3D12CreateDevice に失敗
- upload / dispatch / readback に失敗
- input buffer サイズが不正
- Bayer proxy で active area が空
- Bayer proxy で mosaic が足りない

fallback は「見た目だけ合わせる補正」ではなく、CPU reference path に戻すものです。
GPU failure の理由は report warning や diagnostics に残します。

## 現在の制約

現時点で GPU がまだ完全ではない点です。

1. RAW decode 自体は CPU/LibRaw

   D3D12 に乗っているのは Bayer mosaic から proxy を作る部分と、その後の per-pixel 処理です。
   RAW container parser や LibRaw の代替 GPU decoder は実装していません。

2. CUDA production は未接続

   CUDA は self-test と device diagnostics までです。
   production preview/export へ CUDA kernel chain は接続されていません。

3. FFF は CPU decode

   FFF TIFF/3F body decode は CPU です。
   FFF を Bayer RAW と同じ D3D12 Bayer proxy に流すことはしていません。

4. UI texture は compute buffer と直結していない

   D3D12 compute result は CPU readback 後に egui texture へ渡します。
   GPU compute buffer から UI renderer texture へ zero-copy 表示する経路はありません。

5. export encode は CPU

   TIFF/PNG/JPEG encode は CPU です。
   GPU が active でも、書き出しの最後は CPU 負荷になります。

6. GPU 使用率は bursty になりやすい

   現在の GPU kernel は短時間で終わるため、Task Manager では断続的に見える場合があります。
   RAW decode、統計、encode が CPU に残っているため、常時 100% の GPU 使用率にはなりません。

7. preview/export worker は別々の D3D12 cache

   thread-local cache のため、preview と export はそれぞれ D3D12 context/cache を持ちます。
   同一 thread 内では再利用されますが、全 worker 共通の global GPU scheduler ではありません。

## 直近の検証結果

2026-05-23 の実機検証:

```text
GPU list:
NVIDIA GeForce RTX 3070 Laptop GPU | D3D12 | memory_mb=8018 | available_mb=7250
AMD Radeon(TM) Graphics            | D3D12 | memory_mb=496  | available_mb=496
NVIDIA GeForce RTX 3070 Laptop GPU | CUDA  | memory_mb=8191 | available_mb=unknown

D3D12 self-test:
adapter="NVIDIA GeForce RTX 3070 Laptop GPU"
passed=true
max_abs_error=0.00000024

CUDA self-test:
adapter="NVIDIA GeForce RTX 3070 Laptop GPU"
passed=true
max_abs_error=0.00000012

RAW feature tests:
silverturn-io raw tests: 16 passed

workspace tests:
cargo test --workspace: passed

benchmark:
render_preview_warm_proxy: about 75 ms
render_preview_hot_proxy_recipe_change: about 1.66 ms
export_replay_full_resolution: about 260 ms
film_noise_reduction_chroma_light_960x640: about 25 ms
```

## 次に GPU 活用を深めるなら

優先度順です。

1. Export encode 前の resize を GPU 化する

   現在は export replay 後の resize が CPU です。
   full-size RAW 書き出しではここが重くなる可能性があります。

2. GPU-resident preview 表示

   D3D12 compute output を CPU readback して egui texture に渡すのではなく、表示 texture へ直接渡す経路を検討します。
   ただし eframe/egui backend との統合が必要で、実装リスクは高めです。

3. ROI statistics / percentile の GPU reduction

   film base 推定や percentile setup が CPU に残っています。
   histogram/reduction kernel を作ると、GPU の滞在時間を伸ばせます。

4. Export worker の GPU job batching

   複数画像の export を、decode / GPU dispatch / encode の pipeline として重ねると、GPU の空き時間を減らせます。
   ただしメモリ上限と cancel を厳密に扱う必要があります。

5. CUDA production chain

   CUDA self-test の kernel 群を production preview/export に接続します。
   ただし、D3D12 と同じ pixel contract、diagnostics、fallback、cache invalidation を満たす必要があります。

6. FFF 専用 decode/processing policy の強化

   FFF は Bayer RAW ではない可能性が高いため、GPU 化より先に decode structure と ICC/color handling の確実性を優先すべきです。

## 開発時チェックリスト

GPU 周りを変更したら、最低限以下を確認します。

```powershell
cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
.\target\debug\silverturn.exe --list-gpus
.\target\debug\silverturn.exe --gpu-identity-self-test
.\target\debug\silverturn.exe --gpu-self-test
.\target\debug\silverturn.exe --cuda-self-test
```

RAW feature を含む Windows GNU build では:

```powershell
cargo +stable-x86_64-pc-windows-gnu test -p silverturn-io --release --features raw --target x86_64-pc-windows-gnu --target-dir C:\tmp\silverturn-gnu-target
```

性能に触る変更では:

```powershell
cargo bench -p silverturn-core --bench render_bench -- --sample-size 10 --noplot
```

pixel format を疑う場合:

```powershell
$env:SILVERTURN_GPU_PIXEL_DEBUG='1'
.\target\debug\silverturn.exe --gpu-identity-self-test
```

## まとめ

現在の SilverTurn は「全処理が GPU resident」なアプリではありません。
実装済みの安全な GPU production path は、CPU/LibRaw で正しく source を読み、GPU に向いた per-pixel 処理だけを D3D12 に渡し、失敗時は CPU reference に戻す構造です。

そのため、GPU 使用率は連続的ではなく断続的に見えることがあります。
これは、D3D12 が使えていないという意味とは限りません。
RAW decode、FFF decode、ROI 統計、percentile setup、UI texture upload、file encode が CPU 側に残っているためです。

今後 GPU 使用率と export throughput をさらに上げるには、D3D12 kernel を増やすだけでなく、decode / GPU dispatch / readback / encode の pipeline scheduling と、GPU-resident 表示経路の設計が必要です。
