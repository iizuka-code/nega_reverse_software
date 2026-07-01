# SilverTurn — Functional Specification

## 1. Purpose

カメラスキャンしたフィルムネガ画像を入力し、色・濃度を自動補正したポジ画像を高速で出力する単体アプリケーション。
Lightroom / Capture One 等のプラグインではなく、独立したCLI + GUIツール。

**ターゲットユーザー**: 大量スキャン（1日数百〜数千枚）を行うフィルムフォトグラファー、ラボ。

## 2. Input / Output

### 入力
| フォーマット | マイルストーン | 備考 |
|---|---|---|
| 16-bit TIFF (RGB) | M0 | 線形 or ガンマ。メタデータでタグ判定 |
| RAW (CR2, CR3, NEF, ARW, DNG, ...) | M1+ | LibRaw (CDDL) via feature-gate |

### 出力
| フォーマット | ビット深度 | 備考 |
|---|---|---|
| TIFF | 16-bit | デフォルト出力。ロスレス |
| TIFF | 8-bit | オプション |
| JPEG | 8-bit | プレビュー・共有用 |
| PNG | 8-bit / 16-bit | オプション |

### メタデータ
- 入力 EXIF を出力にコピー（可能な範囲）
- 変換パラメータを EXIF UserComment or サイドカー JSON に記録

## 3. Conversion Pipeline

```
入力ファイル
  → decode (TIFF 16bit / RAW)
  → f32 linear RGB に変換
  → フィルムベース推定 + 減算
  → ネガ→ポジ反転 (reciprocal in linear domain)
  → 自動露出補正 (percentile-based)
  → ホワイトバランス適用
  → [M1] sweet-spot 探索 (縮小画像で最適WB探索)
  → [M4] 縦横自動判定 → 回転
  → メトリクス算出
  → 出力エンコード (16bit TIFF)
```

### 3.1 フィルムベース推定
- **方式A**: 未露光フィルム枠のピクセルサンプリング（メディアン/ch）
- **方式B**: 統計的推定 — 各チャネル 99.5 パーセンタイルをベースとみなす
- **手動オーバーライド**: ユーザーが RGB 値を直接指定可

### 3.2 ネガ→ポジ反転
- 線形ドメインで `positive = 1.0 / (negative - base).max(ε)`
- ε = 1e-7（ゼロ除算防止）

### 3.3 自動露出
- 輝度ヒストグラム算出 (65536 ビン)
- black_point = 0.1% パーセンタイル
- white_point = 99.9% パーセンタイル
- `scale = 1.0 / (white - black)`, `out = clamp((in - black) * scale, 0, 1)`

### 3.4 Sweet-Spot WB 探索 (M1)
- 探索空間: `[wb_red_mult, wb_blue_mult]` (2D)
- 目的関数: clipping penalty + neutral deviation + colorfulness + saturation uniformity
- 手法: 20×20 グリッドサーチ → 局所的 Nelder-Mead（M2で追加）
- 実行対象: 縮小画像（~500×333）で探索 → フル解像度にパラメータ適用

## 4. Quality Metrics

| メトリクス | 定義 | 良好範囲 |
|---|---|---|
| clipping_rate_{r,g,b} | 0.0 or 1.0 のピクセル割合 | < 0.5% |
| neutral_deviation | ニュートラルピクセルの (R-G, G-B) RMS偏差 | < 0.02 |
| colorfulness | Hasler-Susstrunk M3 メトリクス | 20–80 |
| mean_saturation | HSL 彩度の平均 | 0.15–0.60 |
| saturation_stddev | HSL 彩度の標準偏差 | > 0.05 |
| dynamic_range_stops | log2(max/min) of non-clipped | > 8.0 |
| histogram_entropy | 輝度ヒストグラムのシャノンエントロピー | > 6.0 |

ゴールデンテストで各メトリクスの回帰を検出。

## 5. Batch Processing

- **ジョブキュー**: 入力ディレクトリの全ファイルをキューイング
- **並行度**: `--jobs N` で制御。デフォルト = CPU論理コア数 / 2
- **メモリ制限**: 同時展開画像数をメモリ予算で制限
- **エラーハンドリング**: 失敗した画像はスキップし、最後にエラーリストを出力。バッチ全体は停止しない
- **進捗**: CLI は indicatif プログレスバー。GUI は非同期キュー + UIスレッド分離

## 6. User Interface (M2+)

### レイアウト
```
┌─────────────────────────────────────────────────┐
│ メニューバー                                      │
├──────────┬──────────────────────┬────────────────┤
│ フォルダ  │   プレビュー          │  調整パネル    │
│ ブラウザ  │   (選択画像の        │  ・露出        │
│          │    ポジ変換結果)      │  ・WB R/B     │
│          │                      │  ・フィルムベース│
│          │                      │  ・プリセット   │
├──────────┴──────────────────────┤                │
│ サムネイルストリップ              │                │
├─────────────────────────────────┴────────────────┤
│ バッチキュー + 進捗                                │
└─────────────────────────────────────────────────┘
```

### 操作原則
- UI は常時応答（処理はバックグラウンドキュー）
- キャンセル / 再開 / 失敗リスト表示
- キーボードショートカット: ←→ で画像送り、Enter でバッチ追加

## 7. Non-Functional Requirements

| 項目 | 目標 |
|---|---|
| TIFF 16bit read (200MB) | < 2 秒 |
| フルパイプライン (8256×5504) | < 5 秒 (8コア) |
| TIFF 16bit write | < 3 秒 |
| バッチ 1000枚 | < 90 分 (8コア, 32GB RAM) |
| CLI 起動 | < 1 秒 |
| GUI 起動 | < 2 秒 |
| peak RAM (1画像) | < 3 GB |
| peak RAM (バッチ 8並列) | < 16 GB |
