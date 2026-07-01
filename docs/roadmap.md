# SilverTurn — Roadmap

## Milestone Overview

| MS | Title | Key Deliverables | DoD |
|---|---|---|---|
| M0 | Engine 最小 | TIFF I/O, inversion, auto-exposure, CLI, tests, bench | ビルド成功 + テスト全PASS + ベンチ記録 + docs |
| M1 | 色の土台 | フィルムベース推定, オレンジマスク, sweet-spot v1, ゴールデンテスト | メトリクス回帰なし + docs更新 |
| M2 | 軽量UI最小 | フォルダブラウザ, サムネ, プレビュー, 調整, バッチキュー | UI応答 < 100ms + キャッシュ実装 |
| M3 | 埃検出連携 | アダプタ層, ワーカープール, 失敗耐性 | 外部ツール連携テスト |
| M4 | 自動方向修正 | 縦横判定, 信頼度しきい値, 手動override | 正解率 > 95% (テストセット) |
| M5 | 大規模データ評価 | manifest生成, サブセット回帰, ボトルネック分析 | 1000枚ベンチ記録 |
| M6 | リリース準備 | 配布, マニュアル, プリセット, ライセンス | macOS/Windows配布テスト |

## M0: Engine 最小（動く・測れる）

### 完了条件
- [x] Cargo workspace 構成 (core + cli)
- [ ] `ImageBuffer` 型 (f32, 行並列アクセス)
- [ ] TIFF 16-bit read/write (`tiff` crate)
- [ ] ネガ→ポジ反転 (reciprocal in linear domain)
- [ ] 自動露出補正 (percentile-based, luminance mode)
- [ ] `ConversionMetrics` 算出
- [ ] `pipeline::convert()` 統合
- [ ] CLI: `silverturn --input dir --output dir --jobs N`
- [ ] 合成テスト画像生成スクリプト
- [ ] Unit tests (全モジュール)
- [ ] Integration test (roundtrip)
- [ ] Golden test (メトリクス回帰)
- [ ] Criterion benchmarks (pipeline + I/O)
- [ ] docs/spec.md, docs/architecture.md 初版

### 入力制限 (M0)
- 16-bit TIFF (RGB) のみ
- フィルムベースは統計的推定のみ（方式B）
- sweet-spot 探索なし（M1で追加）

## M1: 色の土台（破綻しない）

- [ ] フィルムベース推定: 方式A (border) + 方式B (statistical) + 方式C (manual)
- [ ] オレンジマスク補正の精度改善
- [ ] sweet-spot WB 探索 v1 (20×20 grid search on downsampled preview)
- [ ] 品質メトリクス: clipping, neutral_deviation, colorfulness, saturation
- [ ] ゴールデンテスト拡充 (オレンジマスク付き合成画像)
- [ ] RAW 入力の準備 (LibRaw/CDDL, feature-gated)
- [ ] docs/color_science.md 更新

## M2: 軽量UI最小

- [ ] eframe/egui アプリケーションシェル
- [ ] フォルダブラウザ (native file dialog)
- [ ] サムネイル生成 + ディスクキャッシュ (ピラミッド構造)
- [ ] プレビューペイン (GPU テクスチャアップロード)
- [ ] 調整スライダー (露出, WB R/B, フィルムベース)
- [ ] バッチキュー + 進捗
- [ ] 設定永続化 (TOML)
- [ ] キーボードショートカット
- [ ] docs/architecture.md UI セクション追加

## M3: 埃検出連携

- [ ] `DustDetector` トレイト定義
- [ ] 外部ツールアダプタ (subprocess 起動 + I/O パース)
- [ ] ワーカープール (backpressure 付き)
- [ ] 失敗処理: スキップ / リトライ / ログ / 継続
- [ ] UI統合: プレビュー上に埃領域オーバーレイ

## M4: 自動方向修正

- [ ] 低解像度特徴抽出 (edge orientation histogram 等)
- [ ] 縦横判定 (rule-based or lightweight ML)
- [ ] 信頼度しきい値 (自動回転は高信頼度のみ)
- [ ] 手動 override + ログ
- [ ] テストセットで正解率評価

## M5: 大規模データ評価

- [ ] Dataset manifest 形式定義 (JSON: path, expected_metrics, tags)
- [ ] `manifest-tool`: パイプライン実行 → メトリクス収集
- [ ] サブセット回帰: メトリクス退行した画像をフラグ
- [ ] 大規模ベンチ (1000枚+)
- [ ] ボトルネックプロファイラ: 最も遅いステージを特定
- [ ] データはコミットしない。manifest のみ管理

## M6: リリース準備

- [ ] ライセンス最終決定
- [ ] THIRD_PARTY_NOTICES.md 自動生成
- [ ] macOS: .app バンドル (universal binary aarch64 + x86_64)
- [ ] Windows: .msi or .exe installer (portable option)
- [ ] ユーザーマニュアル
- [ ] フィルムストックプリセット (Portra 400, Ektar 100, Tri-X 等)
- [ ] Changelog / Release notes

## Current Position

The project has already completed:
- prototype freeze
- RAW optional by default
- TIFF I/O separation
- minimal app boundary
- vision/dataset contract crates
- dataset seam
- reduced normal-run diagnostics
- overall timing
- run directory management

Current focus:
- add coarse internal stage timing inside the core conversion pipeline
- this is measurement only
- no optimization yet

Next expected stage boundaries:
- prep / base-removal
- inversion / cap
- auto-exposure
- white balance
- optional metrics

## Additional Development Direction

In parallel with architecture cleanup, measurement, and performance work, the project will also prioritize building real editing functionality for film-negative conversion.

The goal is not only to maintain a clean conversion pipeline, but to evolve the software into a tool that can be used in real digitization work.

Negative Lab Pro is a reference point for the editing experience and practical usability, but the implementation should be adapted to this project’s own architecture and workflow.

Priority will gradually expand from:
- core conversion stability
- measurement and performance visibility

toward:
- practical editing controls
- repeatable color tuning
- roll-level consistency
- reusable presets / parameter sets
- workflow features needed for actual lab use

Editing system structure is defined in docs/editing_system_map.md