# SilverTurn 現行色反転アルゴリズム説明

更新日: 2026-05-15

この文書は、SilverTurn の現在の「濃度ベース反転 v2」を、別の AI や実装担当者に説明するための仕様メモです。対象は `region_color_negative_v0_1` です。

## 対象機能

UI 上の名称:

- English: `Density Inversion v2` / `Run Selected Mode`
- 日本語: `濃度ベース反転 v2` / `選択モードで実行`

現在はテスト段階として、同じ backend 計算材料から複数の診断ビューを出せます。

| mode | purpose |
|---|---|
| `Density` | 主処理。`T = signal/base`、`D = -log10(T)`、像領域のチャンネル別 density percentile mapping。 |
| `Monochrome` | `D` の輝度だけを RGB に複製する。色以前の明暗破綻を切り分ける。 |
| `RawNormalized` | 反転せず、現 backend 入力の f32 RGB を表示する。読み込み/デコード確認用。 |
| `Transmittance` | film base 補正後の相対透過率 `T` を表示する。base が正しければ未露光部は白寄り。 |
| `DensityPreview` | `D = -log10(T)` の表示用プレビュー。未露光部は黒寄り。 |
| `ClipWarning` | 赤=白飛び、青=黒つぶれ、黄=`T>1`、紫=`T<=0`/invalid を表示する。 |
| `LegacyFilmBase` | 旧式比較用。推奨処理ではない。 |
| `Simple` | `1.0 - rgb` だけの描画診断用。推奨処理ではない。 |

主な実装ファイル:

- `crates/silverturn-core/src/color/neutral_negative.rs`
  - `RegionNegativeConfig`
  - `RegionDensitySettings`
  - `convert_region_negative`
  - `compute_transmittance`
  - `compute_density_log10`
  - `compute_density_range_from_image_region`
  - `map_density_positive`
  - `map_monochrome_density_positive`
  - `map_transmittance_preview`
  - `map_density_preview`
  - `map_clip_warning_preview`
  - `map_legacy_film_base_inversion`
  - `invert_color_negative_density`
  - `reduce_film_noise`
  - `render_positive_from_linear`
- `crates/silverturn-core/src/render/types.rs`
  - `RollProfile::region_color_negative`
  - `RollProfile::region_color_negative_from_unexposed`
- `crates/silverturn-ui/src/app/methods.rs`
  - WB sample RGB を `film_base_rgb_sample` として保持する
  - `current_roll_profile()` で backend に渡す
- `crates/silverturn-ui/src/ui/inspector.rs`
  - 像領域指定、診断ベース領域指定、WB取得、診断モード選択、黒点/白点 percentile、チャンネル別濃度レベル、描画コントラスト/彩度

## 重要な方針

この機能は、未補正の `1.0 - rgb` 反転ではありません。

2026-05-13 現在、実出力は `film_raw_negative_inversion_method_v2.md` の考え方を、現行の `ImageBuffer` RGB f32 パイプラインへ移植した方式です。

元案は RAW sensor / CFA 平面で処理する想定ですが、現行の `convert_region_negative()` に届く画像は LibRaw / loader 後の demosaic 済み RGB です。そのため、この段階では CFA pattern、crop offset、R/G1/G2/B 個別 plane、24通り permutation はまだ扱えません。backend report warning にこの制約を出します。

主処理 `Density` で使っている順序:

```text
linear RGB
-> black level correction
-> relative transmittance: T = signal / film_base_signal
-> density conversion: D = -log10(T)
-> optional density channel / chroma gain
-> image-region per-channel black/white density percentile range
-> positive mapping: P = (D - black) / (white - black)
-> continuous contrast around 0.5
-> optional exposure offset
-> final clamp only
-> P_linear
-> lightweight luma-preserving film noise reduction
-> luminance-preserving render tone curve
-> luminance-preserving render saturation
-> gamut mapping
-> sRGB encode for preview/PNG
```

意味:

- WB取得で得た未露光ベース値を `film_base_signal` として使います。
- 未露光ベースは相対透過率 `T = 1.0` の基準です。
- 濃度 `D = -log10(T)` は、ネガ上で濃い部分ほど大きくなります。
- ネガ上で濃い部分は元シーンでは明るい部分なので、濃度画像 `D` はポジ画像の明暗方向に近い値です。
- そのため、最後に `1.0 - value` や `max - value` の単純反転は行いません。

## 反転後のノイズ低減段階

`invert_color_negative_density()` は、濃度反転の候補 `P_linear` を作ったあと、
`reduce_film_noise()` を通して `P_denoised` を作ります。
これは反転本体ではなく、トーンカーブ・彩度補正・sRGB変換より前の軽量な色ノイズ低減段階です。

処理順:

```text
P_linear
-> Y = 0.2126R + 0.7152G + 0.0722B
-> C_R/C_G/C_B = RGB - Y
-> Y guided joint bilateral filter
-> chroma guided joint bilateral filter
-> blend original/filtered with luma/chroma strengths
-> clamp 0..1
-> P_denoised
```

初期プリセット:

| preset | luma | chroma | radius | spatial sigma | range sigma |
|---|---:|---:|---:|---:|---:|
| `off` | 0.00 | 0.00 | 0 | 1.0 | 0.05 |
| `chroma_light` | 0.00 | 0.25 | 2 | 1.2 | 0.05 |
| `standard` | 0.05 | 0.35 | 2 | 1.5 | 0.05 |
| `strong` | 0.10 | 0.55 | 3 | 1.8 | 0.07 |

重要:

- ノイズ低減は `D = -log10(T)` より後、`P_linear` より後でのみ行います。
- `T`、`D`、density percentile mapping には混ぜません。
- 輝度粒状性は残し、色差のちらつきを主に抑えます。
- GUIプレビュー、通常書き出し、診断CLIは同じ `reduce_film_noise()` を使います。
- GPU化する場合も、この関数境界を維持するのが前提です。

## 反転後の描画段階

`invert_color_negative_density()` は、`P_denoised` を作ったあと、
必ず `render_positive_from_linear()` を通して最終表示用の `final_srgb` を作ります。
この描画段階は反転アルゴリズムではなく、正しく得られたポジ候補へプリントらしい濃度感と彩度を足す段です。

処理順:

```text
P_denoised
-> tone curve on luminance Y only
-> apply same scale to RGB to preserve hue
-> saturation around luminance Y
-> gamut mapping
-> sRGB transfer
```

初期プリセット:

| preset | contrast | saturation | tone curve | gamut |
|---|---:|---:|---|---|
| `neutral` | 1.00 | 1.00 | `none` | `desaturate_to_fit` |
| `linear_flat` | 0.98 | 1.00 | `none` | `desaturate_to_fit` |
| `linear_deep` | 1.06 | 1.05 | `linear_contrast` | `desaturate_to_fit` |
| `lab_soft` | 1.03 | 1.10 | `logit_s_curve` | `desaturate_to_fit` |
| `standard` | 1.08 | 1.15 | `logit_s_curve` | `desaturate_to_fit` |
| `lab_hard` | 1.16 | 1.18 | `logit_s_curve` | `desaturate_to_fit` |
| `cinematic_flat` | 0.95 | 1.06 | `logit_s_curve` | `desaturate_to_fit` |
| `cinematic_rich` | 1.04 | 1.22 | `logit_s_curve` | `desaturate_to_fit` |
| `punchy` | 1.12 | 1.20 | `logit_s_curve` | `desaturate_to_fit` |

`linear_*`, `lab_*`, and `cinematic_*` are SilverTurn clean-room starting points. They are not
third-party curve copies; each profile simply expands to the public `PositiveRenderSettings`
parameters shown above.

WB density policy:

| policy | behavior |
|---|---|
| `neutral_density` | Default. The density-mapped positive keeps luminance stable; existing GPU production tail remains available. |
| `add_density` | Residual chroma adds a small amount of density, so colorful imbalance darkens slightly in a print-like way. |
| `subtract_density` | Residual chroma subtracts a small amount of density, so colorful imbalance brightens slightly in an edit-like way. |

This is a clean-room SilverTurn policy. It does not apply fixed blue/pink compensation and does not
change hue by itself; non-neutral policies scale RGB equally from the chroma residual after
per-channel density mapping. Until GPU parity is implemented, non-neutral policies run the CPU
reference tail and emit a GPU-skip warning rather than silently returning a different D3D12/CUDA
result.

重要:

- `P_unclamped` は診断専用です。本番表示や通常書き出しには使いません。
- `P_linear` は 0〜1 clamp 済みの線形RGBです。
- `P_denoised` は `P_linear` に軽量ノイズ低減を適用した線形RGBです。
- `P_tone`、`P_saturated`、`P_gamut_mapped` は描画診断用にも保存できます。
- GUIプレビュー、通常書き出し、診断CLIの final image は同じ `render_positive_from_linear()` を使います。
- common-luma reference は比較用であり、本番経路には使いません。
- `stretch_k` と `mean_balance_enabled` は既存設定互換用に構造体へ残っていますが、v2 の出力計算では使いません。
- `単純変換` ボタンは描画経路切り分け用の診断モードです。`1.0 - rgb` だけを行い、film base / density 補正は行いません。
- `LegacyFilmBase` だけは旧式の平均補正と k 処理を比較用に実行できます。主処理には混ぜません。

## UI 経路

1. ユーザーが「像領域」を矩形指定する。
   - ドラッグ中の矩形がそのまま現在の像領域として自動適用される。
2. ユーザーが「WB取得」を押し、未露光フィルムベース部分を 1 回クリックする。
   - これは未露光領域の矩形指定ではない。
   - backend が元ソースから、反転・編集なしの passthrough 経路で WB sample RGB を返す。
   - UI はその値を `film_base_rgb_sample` として保持する。
3. ユーザーが診断モードを選び、「選択モードで実行」を押す。
4. `current_roll_profile()` が `RollProfile::region_color_negative(image_region, film_base_rgb_sample)` を作る。
5. backend の `RenderEngine` が `convert_region_negative()` を呼ぶ。
6. preview と export は同じ backend ロジックを使う。

診断用に「単純変換」ボタンもあります。この場合は像領域や WB が未設定でも full-frame の `1.0 - rgb` を backend で実行します。描画、texture upload、display transform の問題と、濃度アルゴリズムの問題を切り分けるための機能です。

古い状態との互換用に `unexposed_region` が残っている場合だけ、`RollProfile::region_color_negative_from_unexposed()` に fallback します。

## 入力データ

`convert_region_negative(input, config)` が受け取る `input` は `ImageBuffer` です。

想定:

- 内部データは `f32 RGB`
- RAW 由来の working image
- 可能な限り linear RGB / linear Rec.2020

現在の制約:

- `RegionDensitySettings.black_rgb` で任意の黒レベルを渡せる。
- 未指定時は互換性のため `black_rgb = [0.0, 0.0, 0.0]` として扱う。
- RAW metadata 由来の black level を render pipeline から自動接続する作業はまだ未完了。
- `ColorSpace::LinearRec2020` など camera transform 後 RGB で処理する場合、report に物理的妥当性の warning を出す。
- RAW CFA plane 上の black / white / base 推定は、次段階の sensor/proxy stage 実装対象です。

## 処理詳細

### 1. 領域検証

入力:

- `image_region`: 実際に写真が写っている normalized rect `[x, y, w, h]`
- `base_rgb`: WB取得でサンプルした未露光フィルムベース RGB
- fallback: `unexposed_region`

検証:

- 画像内に収める。
- 最小画素数 `MIN_REGION_PIXELS = 32` 未満ならエラー。
- base_area と image_area が重なる場合はエラー。
- image_area が画面の大部分を覆う場合は、黒枠/中央帯/スプロケット穴/余白混入リスクを警告。
- 像領域がない場合: `像領域を指定してください`
- base RGB / fallback 未露光領域がない場合: `未露光部分でWBを取得してください`

### 2. フィルムベース取得

通常 UI 経路では、WB取得で得た `base_rgb` を manual base として使います。

```rust
RegionNegativeConfig::new(image_region, base_rgb)
```

この場合、`base_estimation_method = ManualRgb` になります。

API から `unexposed_region` を指定した場合だけ、矩形内の robust median / percentile による推定を行います。

### 3. 黒レベル補正

```text
black_rgb = config.density.black_rgb or [0, 0, 0]
signal = input_rgb - black_rgb
base_signal = max(base_rgb - black_rgb, eps)
```

負値や 0 signal は診断対象です。非有限値や log 不可能な値を巨大な濃度に変換して白ドット化させないため、濃度計算では無効値として扱います。

### 4. 相対透過率

```text
T = signal / base_signal
```

意味:

- `T ≒ 1.0`: 未露光フィルムベース相当
- `T < 1.0`: ネガ上で濃い部分
- `T > 1.0`: ノイズ、光ムラ、推定誤差、またはベースより明るく見える部分

ここでは `T > 1.0` を 1.0 に丸めません。診断のために保持します。

### 5. 濃度変換

```text
D = -log10(T) for finite T > 0
D = NaN for invalid T
```

無効な signal は巨大な白点にせず `NaN` とし、range 推定から除外します。

report には以下を出します。

- `processing_mode`
- `base_density_median`
- `base_image_overlap_percent`
- `transmittance_percentiles`
- `transmittance_percentiles_per_channel`
- `density_percentiles`
- `density_ln_percentiles_per_channel`
- `density_log10_percentiles_per_channel`
- `density_luma_log10_p5_p50_p95`
- `t_greater_than_one_rate`
- `density_negative_rate`
- `negative_or_zero_signal_rate`

### 6. 任意の濃度係数

`RegionDensitySettings` には既存互換の調整値が残っています。

```text
D_R *= red_density_gain
D_G *= green_density_gain
D_B *= blue_density_gain
```

また、`chroma_density_gain` が 1.0 以外の場合、濃度の輝度からの色差を増減します。

初期値では、これらはすべて見た目を変えません。

### 7. 黒点・白点

初期状態では、像領域内の濃度からチャンネル別に黒点・白点を決めます。

```text
dblack_R = percentile(D_R in image_region, density_black_percentile)
dblack_G = percentile(D_G in image_region, density_black_percentile)
dblack_B = percentile(D_B in image_region, density_black_percentile)

dwhite_R = percentile(D_R in image_region, density_white_percentile)
dwhite_G = percentile(D_G in image_region, density_white_percentile)
dwhite_B = percentile(D_B in image_region, density_white_percentile)
```

この方式は、赤チャンネルだけ濃度レンジが低いネガで、共通輝度黒点により赤が黒つぶれし、緑/青だけが残ってシアン化する問題への対策です。

`use_per_channel_density_range = false` にすると旧診断用の共通輝度 range に戻せます。ただし現在の既定値は `true` です。

### 8. ポジ階調への写像

```text
P_c = (D_c - black_c) / max(white_c - black_c, eps)
```

shared luma range の場合:

```text
black_c = black
white_c = white
```

per-channel range の場合:

```text
black_c = black_R/G/B
white_c = white_R/G/B
```

重要:

- ここで `1.0 - P` は行いません。
- 濃度が高い部分はポジでも明るく扱います。
- `P` は最終 clamp まで `0..1` 外を許容します。

`Monochrome` モードでは、ここで `Y = luma(D)` だけを使い、RGB へ同じ値を複製します。これで正常な白黒ポジにならない場合、問題は色補正ではなく、base 推定、T、D、または image_area の黒点白点推定にあります。

`RawNormalized` / `Transmittance` / `DensityPreview` / `ClipWarning` は写真仕上げではなく、処理段階を直接見るための diagnostic output です。

### 9. 連続コントラストと露光

```text
P2 = 0.5 + (P - 0.5) * output_contrast
P2 += output_exposure_offset
```

これは v2 の `pivot + contrast*(x-pivot)` に相当します。

旧方式の `stretch_k` は平均上下で式が分岐して不連続になるため、v2 の実出力では使いません。

### 10. 任意の中立補正

`use_auto_gray_world = true` の場合のみ、像領域を使って簡易 gray-world 補正を行います。

デフォルトは false です。写真内容によって gray-world は失敗しやすいため、自動で強制しません。

専用の中立領域 UI はまだありません。

### 11. クリップ統計

最終 clamp の前に、像領域内で clip 率を計算します。

- `white_clip_percent`: いずれかのチャンネルが `> 1.0` の画素割合
- `black_clip_percent`: いずれかのチャンネルが `< 0.0` の画素割合
- `clip_low_rates`
- `clip_high_rates`

### 12. 最終 clamp

最後にだけ:

```text
result = clamp(P2, 0.0, 1.0)
```

この `result` が preview / export の後段へ渡されます。

## 疑似コード

```text
function convert_region_negative(input, config):
    image_rect = validate(config.image_region)
    black_rgb = config.density.black_rgb or [0, 0, 0]
    base_rgb = config.base_rgb or estimate_base_from_unexposed_region()

    base_signal = max(base_rgb - black_rgb, eps)
    signal = input.rgb - black_rgb

    T = signal / base_signal
    D = -log10(T) for finite T > 0
    D = NaN for invalid T

    D *= channel_density_gains
    D = luma(D) + chroma_density_gain * (D - luma(D))

    if use_per_channel_density_range:
        black_rgb = percentile(D.rgb inside image_rect, black_percentile)
        white_rgb = percentile(D.rgb inside image_rect, white_percentile)
        P = (D - black_rgb) / max(white_rgb - black_rgb, eps)
    else:
        Y = luma(D)
        black = percentile(Y inside image_rect, black_percentile)
        white = percentile(Y inside image_rect, white_percentile)
        P = (D - black) / max(white - black, eps)

    P = 0.5 + (P - 0.5) * output_contrast
    P += output_exposure_offset

    if use_auto_gray_world:
        P *= gray_world_gain_from_image_rect(P)

    clip_stats = compute_clip_stats(P, image_rect)
    result = clamp(P, 0, 1)

    return result, report
```

## UI パラメータ

`RegionDensitySettings` の名前は既存互換のため density という名前を残していますが、領域指定カラー反転 v2 では以下のように使います。

| parameter | default | current meaning |
|---|---:|---|
| `density_black_percentile` | `0.5` | 像領域濃度の黒点側 percentile |
| `density_white_percentile` | `99.5` | 像領域濃度の白点側 percentile |
| `min_density_range` | `0.05` | 濃度 range の最小値 |
| `red_density_gain` | `1.0` | R 濃度チャンネル係数。UI主操作には出していない |
| `green_density_gain` | `1.0` | G 濃度チャンネル係数。UI主操作には出していない |
| `blue_density_gain` | `1.0` | B 濃度チャンネル係数。UI主操作には出していない |
| `chroma_density_gain` | `1.0` | luma からの色差強調。1.0 は無効 |
| `output_exposure_offset` | `0.0` | コントラスト調整後の明るさ微調整 |
| `output_contrast` | `1.0` | 0.5 を中心とする連続コントラスト |
| `inversion_mode` | `Density` | `Density` / `Monochrome` / `RawNormalized` / `Transmittance` / `DensityPreview` / `ClipWarning` / `LegacyFilmBase` / `Simple` |
| `use_per_channel_density_range` | `true` | チャンネル別Dパーセンタイル。シアン化/緑化対策の既定モード |
| `use_auto_gray_world` | `false` | 自動グレー仮定 |
| `mean_balance_enabled` | `true` | 旧方式互換フィールド。v2 出力では未使用 |
| `stretch_k` | `1.0` | 旧方式互換フィールド。v2 出力では未使用 |

## テストで確認していること

主なテスト:

- `region_negative_v2_maps_log_density_to_positive_order`
  - 高い濃度が明るいポジ値へ写像されること。
- `region_negative_v2_continuous_contrast_expands_density_range`
  - `output_contrast` が 0.5 を中心に連続的にレンジを広げること。
- `region_negative_v2_ignores_legacy_stretch_k`
  - 旧 `stretch_k` が v2 出力に影響しないこと。
- `region_negative_monochrome_mode_is_luma_only_diagnostic`
  - 単色診断モードが RGB 同値の白黒出力を作り、濃度順序を保つこと。
- `region_negative_raw_normalized_mode_does_not_need_film_base_or_invert`
  - 生データ確認モードが base なしで動き、反転しないこと。
- `region_negative_density_range_uses_image_area_not_outer_borders`
  - image_area 外の黒枠が黒点白点推定に混ざらないこと。
- `region_negative_rejects_when_base_and_image_areas_overlap`
  - base_area と image_area の重なりをエラーにできること。
- `region_negative_legacy_mode_is_separated_and_warned`
  - 旧式比較モードが主処理から分離され、警告を出すこと。
- `region_negative_uses_base_then_density_mapping`
  - 未露光フィルムベースが黒へ落ち、濃度 range が有効であること。
- `region_negative_uses_manual_wb_sample_base_without_unexposed_rect`
  - WB sample RGB だけで反転できること。
- `region_negative_preserves_out_of_range_density_until_final_clip`
  - 診断上 `T > 1` と `D < 0` を途中で潰さないこと。
- `region_negative_excludes_invalid_signal_from_density_range`
  - 無効 signal が巨大濃度や白ドットとしてレンジを壊さないこと。
- `invert_color_negative_density_separates_unclamped_linear_and_srgb_outputs`
  - 診断用 `P_unclamped`、本番用 `P_linear`、表示/PNG用 `final_srgb` を分離すること。
- `region_negative_uses_optional_black_rgb_without_quantizing`
  - optional black RGB を使っても 8bit 化せず、float 処理を保つこと。
- `region_negative_uses_unexposed_base_and_image_luma`
  - fallback の未露光領域推定でも動くこと。

## 既知の制限

1. RAW metadata 由来の black / white level は UI からまだ自動接続していない。
2. 現行実装は demosaic 後 RGB f32 に対する v2 近似であり、RAW CFA plane での処理ではない。
3. CFA pattern / crop offset / R-G1-G2-B plane 処理は未実装。
4. 専用の中立色矩形 UI はまだない。
5. proprietary lab look ではない。
6. 色再現は未露光WBサンプルの精度に強く依存する。
7. 実写ネガでの回帰フィクスチャはまだ不足している。
8. GPU 実処理は未実装。

## 他の AI に伝えるべき要点

- 未露光フィルムベースは `T = 1.0` の基準である。
- WB sample RGB を `base_rgb` として、`T = signal / base_signal` を計算する。
- 現在の実出力は `D = -log10(T)` を使い、濃度をポジ階調へ写像する。
- 最後に `1.0 - rgb` や `max - value` の単純反転は行わない。
- `.rw2` / `.fff` の整数 bit depth へ再量子化しない。`ImageBuffer` の f32 domain を維持する。
- `T > 1` と `D < 0` は診断値として保持し、途中で 1 や 0 に潰さない。
- 出力値全体の final clamp は最後だけにする。
- `単純変換` は `1.0 - rgb` の診断用であり、色再現用ではない。
- 8bit 化してから処理しない。
- preview と export で別の色計算にしない。
- UI に色処理を移さない。
