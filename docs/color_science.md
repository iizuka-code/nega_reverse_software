# SilverTurn — Color Science

## 1. Film Negative Characteristics

### How Color Negative Film Works
カラーネガフィルムは3層の銀塩乳剤（赤・緑・青感光）を持つ。露光量に応じて銀粒子が還元され、現像後にカプラーが色素を形成する。
- 多く露光された部分 → 濃い色素（高密度）→ スキャン時に暗い
- 少なく露光された部分 → 薄い色素（低密度）→ スキャン時に明るい

つまりスキャン値は被写体輝度と**反比例**する。

### Orange Mask
カラーネガフィルムには「オレンジマスク」と呼ばれる着色層がある。
- 目的: カプラー色素の不完全な吸収特性を補正するインターイメージ効果
- 効果: フィルム全体にオレンジ〜琥珀色のバイアスがかかる
- スキャン値: R >> G >> B（オレンジ = Rが最も高い）
- 補正: チャネルごとにフィルムベースを推定・除去（除算 or 減算）することで除去

### Density vs. Linear Light
```
密度 (Density) = -log10(透過率)
透過率 (Transmittance) = 10^(-Density)
スキャン値 (Linear) ∝ 透過率
```

## 2. Scanning and Digitization

### Camera Scanning vs. Flatbed
- **カメラスキャン**: デジタルカメラ + マクロレンズ + ライトボックス。高解像度、高速
- **フラットベッド**: 低速だが均一照明。Dmax が高い機種もある

### Linear RAW Capture の重要性
- カメラの RAW データは線形光に比例（ガンマなし）
- JPEG/TIFF (sRGB) はガンマ圧縮済み → 反転前に線形化が必要
- **SilverTurn は内部的に全て線形 f32 で処理する**

### Bit Depth Requirements
- 8-bit: 256 レベル → 反転後に量子化ノイズが顕著
- 16-bit: 65,536 レベル → 十分なダイナミックレンジ
- f32 内部処理: ~16M レベルの精度。マルチステップ処理での累積誤差を排除

## 3. Inversion Mathematics

### Linear Domain Inversion (採用方式)
```
入力: scan[c] (線形光、フィルムベース除去済み)
出力: pos[c] = 1.0 / scan[c]
```

直感: 透過率が低い（暗い）→ 大きな密度 → 元は明るい被写体 → 反転後に明るくなる。

### Log Domain Inversion (参考)
```
density[c] = -log10(scan[c])
pos_density[c] = max_density - density[c]
pos[c] = 10^(-pos_density[c])
```

数学的に同等（定数スケールの違いのみ）。線形ドメインの方が計算が単純で高速。

### Epsilon Handling
```rust
const EPSILON: f32 = 1e-7;
pos[c] = 1.0 / scan[c].max(EPSILON);
```
スキャン値が 0 に近い場合（完全不透明な部分）のゼロ除算を防止。

## 4. Film Base Estimation

### Method A: Manual Override
```
ユーザーが FilmBase { r, g, b } を直接指定
```

### Method B: ROI Sampling
```
1. ユーザー指定 ROI から RGB サンプルを取得
2. 各チャネルをロバストメディアンで集約
3. → FilmBase { r, g, b }
```
- クロップ済み、または未露光部が分かっている場合に最も安定する
- 自動推定より優先される

### Method C: Bright Stable Cluster (現在の自動推定)
```
1. 線形 RGB の輝度上位 99.5% 近辺を候補にする
2. full-resolution replay でも軽く保つため、推定用サンプルは代表ピクセルに制限する
3. 白い被写体だけで候補が埋まる場合に備えて候補数を最低値まで広げる
4. 各候補を r=R/(R+G+B), g=G/(R+G+B), b=B/(R+G+B) に正規化
5. 正規化 RGB 比率を k=2/3 の小さな deterministic k-means でクラスタリング
6. 低分散かつ R>=G>=B / 青吸収を持つクラスタを優先
7. 選択クラスタの RGB メディアンを FilmBase とする
```
- 前提: 未露光部、パーフォレーション付近、または非常に薄い領域が画像内に残っている
- トリミング済み画像では信頼度が落ちる
- レポートには `base_rgb`, `base_ratio_RG`, `base_ratio_BG`, `base_luminance`,
  `mask_strength = 1 - B_B / B_R` を記録する

### Method D: Top-Luminance Fallback
```
1. 明部クラスタが小さすぎる、または異常値の場合に使用
2. 画像全体の上位 0.1% 輝度サンプルを平均
3. confidence を低くし、warning を出す
```

### Base Removal — Two Hypotheses

オレンジマスクのモデリングには2つの仮説がある。どちらが最適かは
スキャナー、フィルムストック、露光条件に依存し、**実データでの検証が必要**。
SilverTurn は `BaseRemovalMethod` で切替可能にし、デフォルトを固定しない方針。

#### Hypothesis A: Normalize (Division)

オレンジマスクを**乗法バイアス**としてモデル化:
```
scan[c] = transmittance[c] * film_base[c]
normalized[c] = scan[c] / film_base[c]
```
- フィルムベースピクセル → 1.0
- シーンピクセル → 0.0–1.0（透過率に比例）
- 理論的根拠: リニアライト空間では、均一なフィルター（オレンジマスク）は
  透過率の乗算として作用する

#### Hypothesis B: Subtract

オレンジマスクを**加法バイアス**としてモデル化:
```
scan[c] = scene_signal[c] + film_base_offset[c]
corrected[c] = (scan[c] - film_base[c]).max(epsilon)
```
- フィルムベースピクセル → epsilon（≈ 0.0）
- シーンピクセル → 残差信号
- 理論的根拠: スキャナーのブラックオフセットや散乱光成分は加法的に重畳する

#### 使い分けの指針（仮説、要検証）
| 条件 | 推奨仮説 | 理由 |
|------|----------|------|
| カメラスキャン (線形RAW) | Normalize | 光学的に乗法モデルが近い |
| フラットベッド (散乱光多) | Subtract or Normalize | 加法成分が大きい可能性 |
| 高 Dmax フィルム (Portra 等) | 要検証 | 密度域によりモデルの適合度が変わる |

**現時点のデフォルト**: `Normalize`（初期仮説）。M1 で実フィルムデータを用いた
A/B テストにより、デフォルトを再評価する。

```rust
pub enum BaseRemovalMethod {
    Normalize,  // scan / base (乗法モデル)
    Subtract,   // scan - base (加法モデル)
}
```

## 5. Auto-Exposure

### Algorithm (Percentile-Based)
```
1. 輝度ヒストグラム算出 (65536 ビン)
   L = 0.2126*R + 0.7152*G + 0.0722*B
2. black_point = percentile(L, 0.1%)   // 暗部
3. white_point = percentile(L, 99.9%)  // ハイライト
4. scale = 1.0 / (white_point - black_point)
5. offset = -black_point * scale
6. out = clamp(in * scale + offset, 0.0, 1.0)
```

### Per-Channel vs. Luminance
- **Luminance mode** (デフォルト): 3ch共通のスケール → 色バランスを保持
- **Per-channel mode**: ch独立 → より攻めた露出だがWBがずれうる

## 6. Sweet-Spot White Balance Search (M1)

### Problem Statement
「最も色が綺麗に出る WB パラメータ」を自動で見つける。
主観を排し、計測可能なメトリクスの組合せで定義する。

### Parameter Space
```
探索変数: [wb_red, wb_blue] ∈ [0.5, 3.0] × [0.5, 3.0]
(green は基準チャネル = 1.0)

適用: pixel[R] *= wb_red
      pixel[B] *= wb_blue
(ベース減算前 or 後に適用可。後の方が安定)
```

### Objective Function (Multi-Objective)
```
score = w1 * clipping_penalty(img)
      + w2 * neutral_deviation(img)
      + w3 * colorfulness_penalty(img)
      + w4 * saturation_uniformity(img)

minimize(score)  // 低いほど良い
```

### Metric Definitions

#### Clipping Rate
```
clip_rate[c] = count(pixel[c] <= 0.0 or pixel[c] >= 1.0) / total_pixels
clipping_penalty = sum(max(0, clip_rate[c] - 0.005)^2 for c in R,G,B) * 1000
```
0.5% 以下のクリップは許容。超過分を二乗で罰する。

#### Neutral Deviation
```
1. ニュートラル候補ピクセルを特定: saturation(HSL) < 0.1
2. 各候補で rg = R - G, gb = G - B を算出
3. neutral_deviation = sqrt(mean(rg^2 + gb^2))
```
完全にニュートラルなピクセルは rg = gb = 0。

#### Colorfulness (Hasler-Susstrunk M3)
```
rg = R - G
yb = 0.5*(R + G) - B
σ_rg = stddev(rg), σ_yb = stddev(yb)
μ_rg = mean(rg),   μ_yb = mean(yb)
σ_rgyb = sqrt(σ_rg^2 + σ_yb^2)
μ_rgyb = sqrt(μ_rg^2 + μ_yb^2)
M3 = σ_rgyb + 0.3 * μ_rgyb

colorfulness_penalty = (M3 - target)^2 / target^2
where target = 50  // 適度な彩度
```

#### Saturation Uniformity
```
sat = HSL saturation for each pixel
hist = histogram(sat, 20 bins)
entropy = -sum(p * log(p)) for p in normalized hist
saturation_uniformity = -entropy  // 高エントロピー = 良い分布 → ペナルティ小
```

### Search Algorithm
```
M1: Grid Search
  wb_red  ∈ linspace(0.5, 3.0, 20)
  wb_blue ∈ linspace(0.5, 3.0, 20)
  400 evalu価 × ~1ms each (on 500×333 preview) = ~0.4 秒

M2: Grid → Nelder-Mead refinement
  Grid で top-3 候補を特定 → 各候補から Nelder-Mead で局所最適化
```

### Guardrails
- wb_red, wb_blue ∈ [0.3, 5.0]（物理的にありえない範囲を排除）
- clipping > 5% → 即座にペナルティ最大化（探索打ち切り）

## 7. Color Space Pipeline

```
カメラ RGB (線形)
  → [M1: カメラ→ProPhoto RGB 変換行列]
  → ProPhoto RGB (線形) — 作業空間
  → 全処理 (base removal [normalize/subtract], inversion, exposure, WB)
  → [出力時: ProPhoto → sRGB 変換]
  → sRGB (ガンマ適用) — 出力
```

M0 では色空間変換行列は省略。入力を「線形 RGB」として直接処理。
M1 でカメラプロファイルに基づく色空間変換を導入。

### sRGB Gamma
```
linear_to_srgb(x):
  if x <= 0.0031308: 12.92 * x
  else: 1.055 * x^(1/2.4) - 0.055

srgb_to_linear(x):
  if x <= 0.04045: x / 12.92
  else: ((x + 0.055) / 1.055)^2.4
```

## 8. Regression Metrics

全出力画像に対して `ConversionMetrics` を算出し記録:

```rust
pub struct ConversionMetrics {
    pub clipping_rate_r: f32,
    pub clipping_rate_g: f32,
    pub clipping_rate_b: f32,
    pub neutral_deviation: f32,
    pub colorfulness: f32,
    pub mean_saturation: f32,
    pub saturation_stddev: f32,
    pub dynamic_range_stops: f32,
    pub histogram_entropy: f32,
}
```

ゴールデンテスト: 参照メトリクスとの差分が閾値を超えたら FAIL。

## 9. References

- Kodak Technical Publication E-77: *Characteristics of Kodak Color Films*
- Hasler, D. & Susstrunk, S. (2003). *Measuring Colourfulness in Natural Images*. SPIE.
- ICC Specification ICC.1:2022 (Color Management)
- Charles Poynton: *Digital Video and HD: Algorithms and Interfaces* (gamma, color spaces)
