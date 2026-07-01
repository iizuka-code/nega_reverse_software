# Film Negative Converter — Project Charter

## What This Project Is

**単体のフィルムネガ反転アプリケーション。**
Lightroom プラグインでも Capture One プラグインでもない。
カメラスキャンしたフィルムネガ画像を入力し、色・濃度を補正したポジ画像を出力する、独立したデスクトップ／CLI アプリケーション。

## Scope Guard（スコープ暴走防止）

以下は **明示的にスコープ外** とする。安易に取り込まない。

- Lightroom / Capture One / darktable 等の機能を「全部」再実装すること
- RAW 現像パイプライン全体の再発明
- クラウド同期・マルチユーザー機能
- プラグインホスト側のバグ回避を目的とした互換レイヤー

スコープを広げたい場合は、必ず Plan Mode で提案し承認を得ること。

## Definition of Done (DoD)

タスクを「完了」とみなすには、以下を **すべて** 満たすこと。

1. **テスト**: 関連するユニットテスト／統合テストが追加または更新され、全て PASS していること
2. **ベンチマーク**: パフォーマンスに影響する変更の場合、ベンチマーク結果を示すこと
3. **ドキュメント**: 公開 API やユーザー向け機能の変更は、対応するドキュメントを更新すること
4. **Lint / Format**: プロジェクトの lint・format ルールに違反がないこと
5. **ビルド**: CI 相当のビルドがローカルで成功すること

## License & IP Policy（ライセンス・知的財産方針）

- **GPL コピペ禁止**: GPL ライセンスのコードをそのままコピーしてはならない。GPL ライブラリを依存に追加する場合は Plan Mode で影響を確認すること。
- 依存ライブラリのライセンスは MIT / Apache-2.0 / BSD を優先する。
- AI 生成コードであっても、既知の GPL コードと実質同一のパターンは避ける。

## Data Policy（データセット方針）

- **データセットをリポジトリにコミットしない。**
- テスト用サンプル画像は `tests/fixtures/` に最小限（各 < 500KB）のみ許可。
- 大きなデータセットは `.gitignore` に記載し、README にダウンロード手順を書く。

## Workflow Conventions

- **Plan Mode 優先**: 非自明な変更は必ず Plan Mode で設計→承認→実装の流れを踏む。
- **Agent Teams**: 独立したサブタスクは並列エージェントに委譲してよい。
- **Hooks による品質ゲート**: タスク完了時・チームメイト待機時に自動で fmt/lint/test/build を実行する。

## Architecture Principles（実装原則）

- **非破壊編集を原則とする**: ソースの RAW / DNG は常に不変とし、編集結果はパラメータとして保持する。
- **バックエンドを正とする**: 画像処理・色管理・ヒストグラム・キャッシュ・書き出しはバックエンドが責務を持つ。フロントエンドは UI と表示に専念する。
- **Preview と Export の数理を分離しない**: プロキシでは空間解像度を落としてよいが、色処理・編集ロジック・パラメータ意味論は preview/export で一致させる。
- **Export は必ず元ソースから再生する**: プロキシ画像から最終書き出ししてはならない。元の RAW / DNG を再度開き、同じ EditRecipe をフル解像度で再適用する。
- **軽さのための近道は局所化する**: preview 専用の高速化は許可するが、export 経路に漏らさないこと。
- **最小実装優先**: 「高機能」より「色の一貫性・速度・保守性」を優先し、不要な編集機能や大規模再設計を避ける。

## Processing Pipeline（処理順序）

以下の順序を基本とし、変更する場合は Plan Mode で理由を説明すること。

1. RAW / DNG の decode
2. sensor 値の linearization
3. black level subtraction
4. white level normalization
5. capture white balance の適用
6. camera space → XYZ D50 変換
7. working space への変換（既存実装がなければ linear Rec.2020 を優先）
8. film negative inversion model の適用
9. tone / local edits の適用
10. preview 用 display transform または export 用 output transform の適用

補足:

- 反転処理は display-referred 空間ではなく、可能な限り scene-linear / working-space linear 段で扱う。
- プロキシ生成のために空間解像度を落とす場合でも、色変換の意味はこのパイプラインに従う。

## Frontend / Backend Split（責務分離）

### Frontend

- ファイル選択
- 進捗表示
- キャンセル操作
- パラメータ UI
- ズーム / パン
- ピッカー操作
- オーバーレイ表示
- 最終的な画面合成

### Backend

- RAW / DNG の decode と metadata 解析
- normalize 処理
- proxy 生成
- render DAG / pipeline graph
- tile cache
- histogram / statistics
- negative inversion
- export replay
- テストとベンチマーク

原則として、フロントエンド側に色変換や RAW 固有処理を持ち込まないこと。

## Proxy Strategy（軽量 preview 方針）

- Bayer 系センサーでは、既存スタックに無理なく載るなら **0.5x 4-plane sensor proxy**（R / G1 / G2 / B を 2x2 マクロピクセル単位で保持）を優先する。
- 非 Bayer、または上記が不自然に複雑化する場合は、最も侵襲の小さい代替策を採用する。例: 低コスト demosaic → linear RGB → 高品質 downsample。
- preview を軽くするために、preview 専用の別色モデルを導入してはならない。
- proxy の役割は主に **空間解像度削減と計算量削減** であり、色処理の意味を変えることではない。
- どの proxy 方式を採るかは、センサー形式ごとに明示し、unsupported / fallback を文書化すること。

## Render & Cache Strategy（描画・キャッシュ戦略）

- render は **DAG / stage graph** として構成し、変更時は影響を受ける downstream stage のみ invalidate する。
- キャッシュは最低限、以下の層を想定する。
  - metadata cache
  - proxy cache
  - display tile cache
- 画像表示は固定サイズ tile と MIP level を基本にする。
- tile の優先度は **visible tiles → neighboring tiles → prefetch** の順とする。
- render job には immutable な recipe snapshot を渡し、途中で UI state を直接参照しないこと。
- cancellation は協調的で安価に実装すること。
- メモリ使用量は bounded に保ち、無制限キャッシュを作らないこと。

## Invalidation Rules（再計算の粒度）

変更時にパイプライン全体を毎回再実行しないこと。少なくとも以下を守る。

- crop / rotate: geometry 依存の downstream stage のみ invalidate
- exposure / tone: tone 以降または関連 downstream stage のみ invalidate
- white balance / camera transform: 色依存 downstream stage のみ invalidate
- demosaic / proxy setting: 影響を受ける upstream / downstream stage のみ invalidate

invalidate 範囲が広がる理由がある場合は、コードコメントまたは設計メモに根拠を残すこと。

## Core Data Models（中核データ構造）

以下の概念を、既存命名に合わせて導入または対応付けること。

- `SourceAsset`: 元ファイルの識別子、パス、種別、寸法、メタデータ参照
- `RawMeta`: black / white level、CFA / X-Trans、crop、WB、camera matrix 等
- `RollProfile`: ロール単位の光源、film base、Dmin / Dmax、銘柄モデル、基準サンプル等
- `EditRecipe`: 非破壊編集パラメータ一式
- `CacheKey`: source / pipeline / recipe / mip / tile を表すキー
- `TileCache`: tile + MIP + eviction policy を持つキャッシュ

既存コードにより適切な名前がある場合は、その名前を優先してよい。ただし責務は曖昧にしないこと。

## Negative Inversion Policy（ネガ反転の扱い）

- ネガ反転は working-space linear 段で扱うことを基本とする。
- ロール単位で共有すべきパラメータは `RollProfile` に寄せる。
- 少なくとも以下の概念を保持できるようにする。
  - illuminant / capture WB
  - film-base RGB
  - Dmin / Dmax
  - stock model parameter またはそれに相当する inversion parameter
- preview と export で反転モデルの意味が変わってはならない。

## Dependency Policy（依存方針）

- まず既存の言語・ライブラリ・抽象化・命名規則を再利用すること。
- **RAW parser をゼロから書かない。**
- 新しい依存を追加する場合は、スコープ・保守コスト・代替案・ライセンス影響を説明すること。
- 既存実装に明確な選択がない場合の優先順位は以下とする。
  - RAW decode: 実績のある既存ライブラリを優先
  - ICC / color transform: 軽量で広く使われるライブラリを優先
  - DNG 固有の難所は必要な範囲でのみ fallback を設ける
- GPU 最適化は correctness と preview/export 一貫性を満たした後に検討する。

## Implementation Discipline（実装規律）

- 大きな変更の前に必ず Plan Mode で、影響ファイル・責務分離・テスト戦略・性能リスクを明示する。
- 変更は小さく reviewable に保つ。
- 不要なフレームワーク置換や見た目だけの大規模リファクタを避ける。
- 画像処理の仕様変更には、少なくとも以下のいずれかを追加すること。
  - 単体テスト
  - ゴールデン比較
  - ベンチマーク
  - 設計メモ
- 不確実な点は隠さず、明示的な TODO と制約を書き残すこと。

## Verification Addendum（画像処理タスクの追加検証項目）

画像処理パイプラインに関わる変更では、DoD に加えて可能な限り以下を満たすこと。

- import normalization のテストがあること
- proxy generation のテストがあること
- cache invalidation のテストがあること
- preview / export consistency の検証があること
- export replay が元ソースから行われることを確認するテストがあること
- interactive preview latency または export throughput / memory のベンチマークがあること
- unsupported RAW variant や近似処理をドキュメント化していること
