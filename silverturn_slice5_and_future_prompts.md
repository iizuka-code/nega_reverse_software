# SilverTurn Codex Prompts：Slice 5 以降まとめ

このファイルは、現在の非破壊複製ブラシ実装を継続し、Tauri 移行まで進めるための Codex 用スライスプロンプト集です。

対象スライス：

- Slice 5：複製ブラシの連続ストローク化・`CloneStrokeId` 導入・ストローク単位 Undo
- Slice 6：ストローク単位の選択・削除・一括編集
- Slice 7：Retouch tool 抽象化・`RetouchOperation` 基盤
- Slice 8：`HealOperation` 非破壊ヒールブラシ MVP
- Slice 9：補修操作リスト・表示/非表示・順序管理
- Slice 10：`ImageId` / `ImageStore` 本格移行
- Slice 11：preview cache / edit revision / 非同期ジョブ世代管理
- Slice 12：Tauri v2 基盤・Rust bridge・最小 Web UI
- Slice 13：Tauri AppShell・Svelte UI・PreviewReady event
- Slice 14：Tauri サムネイルグリッド・フィルムストリップ・仮想スクロール
- Slice 15：Tauri 補修オーバーレイ・ブラシ入力 MVP
- Slice 16：Tauri 書き出しキュー・進捗イベント・エラー処理
- Slice 17：プロジェクト/セッション保存・非破壊レシピ永続化
- Slice 18：品質保証・性能計測・リリース前ハードニング

---

# Slice 5：複製ブラシの連続ストローク化・StrokeId導入・ストローク単位Undo

## 目的

Slice 4 では、選択中 `CloneOperation` の半径・ぼかし・不透明度編集、source / target ハンドル移動、Undo/Redo 対応が実装された。

Slice 5 では、複製ブラシを「クリックで1点ずつ置く補修」から「ドラッグで塗れる補修」に進める。

具体的には、ドラッグ中に一定間隔で複数の `CloneOperation` を生成し、それらを1つのストロークとして束ねる。

重要なのは、既存の非破壊契約を壊さず、RAW / base image / preview texture に焼き込まないこと。  
描画・書き出しは引き続き `EditRecipe.clone_operations` の操作列を再適用する方式を維持する。

---

## 前提

Slice 2 / 3 / 4 で以下が実装済み。

- `CloneOperation`
- `OperationId`
- `EditRecipe` への clone operations 保存
- `RenderEngine` の `Retouched` stage
- clone operations のプレビュー・書き出し再適用
- egui UI の複製ブラシモード
- 複製元指定
- 半径 / ぼかし / 不透明度
- 現在画像の補修全消去
- Undo snapshot への per-image clone operations 保存
- Redo
- Ctrl+Y
- Ctrl+Shift+Z
- 複製ブラシ overlay
- ブラシカーソル
- 複製元 / 補修先マーカー
- ガイド線
- CloneOperation のクリック選択
- 選択中 CloneOperation の個別削除
- 選択中 CloneOperation の半径 / ぼかし / 不透明度編集
- source / target ハンドルドラッグ移動
- 編集操作の Undo/Redo

関連ファイル例：

```text
crates/silverturn-core/src/render/types.rs
crates/silverturn-core/src/render/engine.rs
crates/silverturn-ui/src/ui/inspector.rs
crates/silverturn-ui/src/app/methods.rs
docs/architecture.md
docs/manual_benchmarks.md
```

実際のファイル構成・型名・関数名は既存コードを優先すること。

---

## 今回の到達点

Slice 5 の完了条件は以下。

1. 複製ブラシモード中、プレビュー上でドラッグすると複数の `CloneOperation` が連続生成される
2. 連続生成された operations は同じ `CloneStrokeId` で束ねられる
3. ストローク中は source と target の相対オフセットが維持される
4. stamp 間隔はブラシ半径に応じて決まる
5. stamp 間隔を Inspector から調整できる
6. クリックだけの場合は従来通り単発補修として動く
7. ドラッグストローク全体が Undo 1回で戻る
8. Redo でストローク全体が復元される
9. 既存の単発 `CloneOperation` の選択・編集・削除が壊れていない
10. 書き出し時にもストローク内の operations が反映される
11. overlay は UI 専用で、書き出し画像に含まれない
12. 既存テストが通る
13. 追加可能な範囲で core / ui のテストを追加する
14. docs / manual_benchmarks を更新する

---

## 重要な制約

### やること

- egui 版の UI を維持したまま実装する
- 既存の `CloneOperation` レンダリング契約を維持する
- 連続ストロークは複数の `CloneOperation` として保存する
- 複数 operations を `CloneStrokeId` で束ねる
- source / target の相対オフセットを維持して stamp を生成する
- Undo はストローク開始時に1回だけ snapshot を積む設計を優先する
- ストローク中に `ImageBuffer` や `TextureHandle` を Undo snapshot に入れない
- 書き出しは従来通り `EditRecipe.clone_operations` を再適用する
- 既存の単発 operation 編集機能を壊さない
- preview cache invalidation は既存経路を使う
- overlay は UI 表示専用にする

### やらないこと

- Tauri を導入しない
- Svelte / React を導入しない
- Heal / AI inpaint / content-aware fill は実装しない
- 複製ブラシの画質アルゴリズムを大幅変更しない
- GPU 処理化しない
- 複数 stroke の同時選択は実装しない
- stroke 単位の移動・変形・半径編集は必須にしない
- stroke の並べ替えは実装しない
- 履歴パネル UI は実装しない
- UI 全体を作り直さない
- RAW 本体や base image に焼き込まない

---

## 1. CloneStrokeId の導入

core 側に `CloneStrokeId` を追加する。

推奨定義：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CloneStrokeId(u64);

impl CloneStrokeId {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}
```

既存で `serde` を使っている場合のみ、既存の derive 方針に合わせる。

```rust
#[derive(Serialize, Deserialize)]
```

ただし、このためだけに新規依存を増やさない。

### 注意

- `CloneStrokeId` は `OperationId` とは別物にする
- `CloneStrokeId` は連続ストロークのグループID
- `OperationId` は個々の `CloneOperation` のID
- 既存の単発 `CloneOperation` との互換性を壊さない
- `CloneStrokeId` を path / index / hash から作らない
- 新規 stroke ごとに一意な ID を発行する
- ID の再利用はしない

---

## 2. CloneOperation に stroke 情報を追加

`CloneOperation` に、可能なら以下を追加する。

```rust
pub stroke_id: Option<CloneStrokeId>,
pub stroke_index: Option<u32>,
```

または既存構造に合わせて、同等の情報を保持する。

### 仕様

- 既存の単発 operation は `stroke_id: None` でもよい
- Slice 5 以降に作成されるドラッグ stroke は `stroke_id: Some(CloneStrokeId)` を持つ
- 同じドラッグで生成された operations は同じ `stroke_id` を持つ
- `stroke_index` は同じ stroke 内の順序を表す
- render / export の適用順序は従来の operation list 順を優先する
- `stroke_index` は UI 表示や将来の stroke 編集用の補助情報として扱う

### 後方互換

既存データ読み込みや default 生成がある場合、`stroke_id` / `stroke_index` の欠損で panic しないようにする。

既存の `CloneOperation` コンストラクタがある場合は、単発用と stroke 用を分けてもよい。

例：

```rust
impl CloneOperation {
    pub fn single_stamp(...) -> Self {
        Self {
            stroke_id: None,
            stroke_index: None,
            ...
        }
    }

    pub fn stroke_stamp(
        stroke_id: CloneStrokeId,
        stroke_index: u32,
        ...
    ) -> Self {
        Self {
            stroke_id: Some(stroke_id),
            stroke_index: Some(stroke_index),
            ...
        }
    }
}
```

実際の引数は既存フィールドに合わせる。

---

## 3. Stroke ID 発行

per-image clone operations 管理層、または UI 側の app state に `next_clone_stroke_id` 相当を追加する。

候補：

```rust
next_clone_stroke_id: u64
```

または既存の `OperationId` 発行と同じ場所に配置する。

### 仕様

- 新しいドラッグ stroke 開始時に `CloneStrokeId` を発行する
- stroke 内の各 `CloneOperation` には同じ `CloneStrokeId` を付ける
- 途中で画像が切り替わった場合は active stroke を終了または破棄する
- ID 再利用はしない
- Undo/Redo 復元時に ID の衝突が起きないよう、必要なら `next_clone_stroke_id` を最大値より大きく補正する

---

## 4. Active stroke state の追加

UI 側に、ドラッグ中の stroke 状態を追加する。

候補：

```rust
struct ActiveCloneStroke {
    stroke_id: CloneStrokeId,
    source_offset: ClonePointOffset,
    last_stamp_target: ClonePoint,
    stroke_index: u32,
    created_operation_ids: Vec<OperationId>,
    undo_snapshot_taken: bool,
}
```

実際の座標型は既存の `CloneOperation` に合わせる。

最低限必要な情報：

```text
- stroke_id
- source と target の相対オフセット
- 最後に stamp を置いた target 座標
- 次の stroke_index
- Undo snapshot を積んだかどうか
```

### source_offset の考え方

最初の target を `T0`、指定済み source を `S0` とする。

```text
source_offset = S0 - T0
```

ドラッグ中の各 target を `Tn` とすると、source は以下で決める。

```text
Sn = Tn + source_offset
```

これにより、一般的な clone stamp と同様に、複製元がブラシ移動に追従する。

---

## 5. stamp spacing の導入

Inspector の複製ブラシ設定に、連続ストローク用の stamp spacing を追加する。

表示名例：

```text
間隔
```

内部名候補：

```rust
clone_brush_spacing_ratio: f32
```

### 推奨仕様

```text
範囲: 0.10 〜 1.00
初期値: 0.35 または 0.50
意味: stamp 間隔 = radius * spacing_ratio
```

実装では最低間隔を設ける。

```rust
let spacing = (radius * spacing_ratio).max(1.0);
```

### 注意

- 半径が小さい場合でも無限生成しない
- spacing が 0 にならないよう clamp する
- 高速ドラッグ時も stroke が途切れすぎないように補間する
- 低速ドラッグ時に同じ場所へ stamp を大量生成しない
- spacing は新規 stroke 作成用設定であり、既存 operation の編集とは分ける

---

## 6. stroke sampling helper

ドラッグ中のポインタ移動から、stamp を置く target 座標を計算する helper を作る。

可能なら pure function にして unit test を書く。

候補：

```rust
fn sample_clone_stamp_targets(
    last_target: ClonePoint,
    current_target: ClonePoint,
    spacing: f32,
) -> Vec<ClonePoint>
```

または、残距離を保持する sampler 構造でもよい。

```rust
struct CloneStrokeSampler {
    spacing: f32,
    last_stamp_target: ClonePoint,
}
```

### 仕様

- `last_target` から `current_target` までの線分上に stamp を等間隔で置く
- 距離が spacing 未満なら stamp を追加しない
- 距離が spacing 以上なら、spacing ごとに補間点を返す
- 高速ドラッグ時は複数 stamp を返す
- `current_target` が画像外なら clamp または skip する
- source 側が画像外になる stamp は skip または clamp する
- どちらにしたか docs に明記する

推奨：

```text
target が画像外: 画像内に clamp
source が画像外: その stamp は skip
```

ただし、既存 clone operation の境界処理と整合させる。

---

## 7. pointer / drag 処理の更新

複製ブラシモード中の pointer 処理を以下の優先順位で整理する。

```text
1. Slice 4 の selected operation handle drag
2. 既存 CloneOperation の選択
3. source 指定操作
4. 新規 continuous clone stroke
```

既存の source 指定操作に修飾キーやボタンがある場合は、それを壊さない。

### stroke 開始

通常クリックまたはドラッグ開始時、以下の条件を満たす場合に active stroke を開始する。

```text
- 複製ブラシモード中
- 現在画像が存在する
- source が指定済み
- pointer が画像領域内
- 既存 operation handle を掴んでいない
- 既存 operation 選択操作として処理されていない
```

処理：

```text
1. target T0 を取得
2. source S0 を取得
3. source_offset = S0 - T0 を計算
4. CloneStrokeId を発行
5. Undo snapshot を1回だけ積む
6. 最初の CloneOperation を作成
7. active stroke state を保持
8. preview を invalidation
```

### stroke 継続

ドラッグ中：

```text
1. current target を取得
2. last_stamp_target から current target までを spacing で sample
3. 各 sample target について source = target + source_offset を計算
4. source / target が有効なら CloneOperation を追加
5. last_stamp_target / stroke_index を更新
6. overlay を更新
7. preview を更新または更新要求する
```

### stroke 終了

pointer release / drag stopped：

```text
1. active stroke を終了
2. 作成 operation 数が 0 の場合は必要なら cleanup
3. preview を最終 invalidation
4. selected operation は最後に作成した operation にしてもよい
5. active stroke state を clear
```

### 単発クリック

クリックのみでほぼ移動がない場合：

```text
- 最初の CloneOperation だけ作成される
- 従来の単発補修と同じ見た目・結果になる
- Undo 1回で消える
```

この単発 operation に `stroke_id` を付けるかどうかはどちらでもよい。  
ただし、一貫性のため、新規作成は `stroke_id: Some(...)` としてもよい。

既存の古い operations は `stroke_id: None` のまま扱えるようにする。

---

## 8. preview 更新の負荷対策

stroke 中に stamp を大量追加すると preview 再生成が重くなる可能性がある。

最低限、以下のどちらかを実装する。

### 案A：簡易実装

```text
- stamp が追加されるたびに current preview を invalidation
- egui の repaint を要求
- 処理が重い場合は docs に制限として記載
```

### 案B：推奨実装

```text
- stroke 中の overlay は即時更新
- render preview の再生成は一定間隔で間引く
- stroke 終了時に必ず最終 preview を再生成
```

可能なら案Bを優先する。

例：

```text
- 最後の preview 更新から 30〜80ms 未満なら再生成を遅らせる
- stroke 終了時は必ず invalidation
```

ただし、既存アーキテクチャに合わない複雑なタイマーを無理に導入しない。  
今回の主目的は continuous stroke の非破壊データ化である。

---

## 9. overlay 表示の更新

Slice 3 / 4 の overlay を維持しつつ、stroke 中の表示を追加する。

表示案：

```text
- active stroke 中は現在の target ブラシ円を表示
- source offset に基づく現在 source marker を表示
- active stroke で生成済みの stamp を薄く表示
- 選択中 operation は従来通り強調表示
```

注意：

- overlay は UI 専用
- export に含めない
- operation 数が多い場合は描画負荷を抑える
- すべての stamp に濃いガイド線を出すと画面が見づらくなるため、通常表示は控えめにする
- active stroke 中は最後の stamp または現在カーソル周辺を優先表示する

---

## 10. operation 選択・削除・編集との整合

Slice 4 までの選択・編集・削除を壊さない。

確認すべきこと：

- stroke で生成された個々の `CloneOperation` をクリック選択できる
- 選択した operation の半径 / ぼかし / 不透明度を編集できる
- 選択した operation の source / target ハンドルをドラッグ移動できる
- 選択した operation を個別削除できる
- 個別削除しても同じ stroke の他 operations は残る
- 全補修消去では stroke 由来 operations も消える
- Undo/Redo 後に存在しない selected operation が残らない

### Slice 5 では必須にしないこと

以下は実装しなくてよい。

```text
- stroke 全体選択
- stroke 全体削除
- stroke 全体移動
- stroke 全体の半径 / ぼかし / 不透明度一括編集
```

ただし、`CloneStrokeId` を保存しておくことで、次 Slice で実装できる状態にする。

---

## 11. Undo/Redo 契約

continuous stroke は、ユーザー操作としては1回のドラッグである。  
したがって Undo も1回で stroke 全体を戻す。

### 必須仕様

```text
stroke 開始前:
  - Undo snapshot を1回だけ積む

stroke 中:
  - stamp を複数追加しても Undo snapshot を追加しない

stroke 終了:
  - Redo stack は通常の編集操作と同様に扱う
```

確認：

- stroke 1本を作る
- Ctrl+Z 1回で stroke 全体が消える
- Ctrl+Y 1回で stroke 全体が戻る
- Ctrl+Shift+Z でも Redo できる
- Undo/Redo 後に overlay が更新される
- Undo/Redo 後に preview が更新される
- Undo/Redo 後に selected operation が無効なら解除される
- UndoSnapshot に `ImageBuffer` / `TextureHandle` を含めない

---

## 12. export 契約

書き出し側は大きく変更しない。

確認すること：

```text
- export は EditRecipe.clone_operations を順番に再適用する
- continuous stroke 由来 operations も通常の CloneOperation と同じように反映される
- stroke_id / stroke_index は export 処理の必須条件にしない
- overlay は export に含めない
```

`stroke_id` は管理用メタデータであり、レンダリング結果そのものは operation list の順序と各 operation の内容で決まるようにする。

---

## 13. Core 側テスト

可能な範囲で core 側にテストを追加する。

候補：

```text
clone_stroke_id_is_distinct_from_operation_id
stroke_operations_share_stroke_id
stroke_operations_preserve_order
single_stamp_can_have_no_stroke_id
clone_operation_with_stroke_id_renders_like_normal_operation
```

既存 render test が重い場合は、データ構造・helper の unit test を優先する。

---

## 14. UI / helper テスト

UI 自動テストが難しい場合は、stroke sampling helper を pure function として切り出し、テストする。

最低限ほしいテスト：

```text
sample_returns_empty_when_distance_below_spacing
sample_returns_one_point_when_distance_reaches_spacing
sample_returns_multiple_points_for_long_drag
sample_points_are_ordered_along_drag_direction
sample_does_not_generate_duplicate_points
source_offset_is_preserved_for_sampled_targets
```

可能なら以下も追加する。

```text
stroke_undo_snapshot_is_taken_once
active_stroke_clears_on_image_change
active_stroke_clears_on_pointer_release
```

無理に壊れやすい UI イベントテストを作らない。  
小さな helper の unit test を優先する。

---

## 15. Inspector 更新

複製ブラシ設定に以下を追加する。

```text
連続ストローク
- 間隔
```

表示例：

```text
間隔: 35%
```

または：

```text
間隔: 0.35 × 半径
```

### 表示仕様

- 複製ブラシモード中に表示
- 新規 stroke 作成用の設定として扱う
- 選択中 operation の既存値編集とは分ける
- 半径が変わった場合、実際の stamp 間隔も変わる
- spacing ratio は clamp する

---

## 16. docs 更新

以下を更新する。

```text
docs/architecture.md
docs/manual_benchmarks.md
```

必要なら以下も更新する。

```text
docs/ui_architecture_separation.md
```

追記内容：

- Slice 5 で continuous clone stroke を追加したこと
- stroke は複数の `CloneOperation` として保存されること
- 同じ stroke の operations は `CloneStrokeId` で束ねられること
- render / export は従来通り operation list を再適用すること
- stroke_id は管理用メタデータであり、レンダリング結果は operation 内容と順序で決まること
- Undo は stroke 単位で行われること
- overlay は UI 専用で export に含まれないこと
- 既知の制限

制限例：

```markdown
## Continuous clone stroke limitations

- A continuous stroke is stored as multiple CloneOperation entries grouped by CloneStrokeId.
- Stroke-level editing is not implemented yet.
- Stroke-level deletion is not implemented yet.
- Individual CloneOperation editing remains supported.
- Stamp spacing is radius-based and may need refinement for very fast pointer movement.
- Overlay is egui-only and is not exported.
- Heal/content-aware inpainting is not implemented yet.
```

実際の実装結果に合わせて書くこと。

---

## 17. manual_benchmarks 更新

`docs/manual_benchmarks.md` に Slice 5 の手動確認項目を追記する。

追加する確認項目：

```text
1. 画像を開く
2. 複製ブラシモードにする
3. 複製元を指定する
4. プレビュー上で短くクリックして単発補修が作られることを確認する
5. プレビュー上でドラッグして連続補修が作られることを確認する
6. ドラッグ中に補修が一定間隔で追加されることを確認する
7. 間隔スライダーを小さくして stamp が密になることを確認する
8. 間隔スライダーを大きくして stamp が疎になることを確認する
9. source と target の相対オフセットがドラッグ中に維持されることを確認する
10. 生成された個別 CloneOperation をクリック選択できることを確認する
11. 選択した operation の半径 / ぼかし / 不透明度を編集できることを確認する
12. 選択した operation の source / target ハンドルを移動できることを確認する
13. 選択した operation を個別削除できることを確認する
14. Ctrl+Z 1回でドラッグ stroke 全体が消えることを確認する
15. Ctrl+Y 1回でドラッグ stroke 全体が戻ることを確認する
16. Ctrl+Shift+Z でも Redo できることを確認する
17. 全補修消去が stroke 由来 operations も消すことを確認する
18. 書き出し画像に overlay が含まれないことを確認する
19. 書き出し画像には continuous stroke の補修結果が反映されることを確認する
```

---

## 18. コード調査指示

実装前に以下を検索する。

```text
CloneOperation
OperationId
CloneStroke
clone_operations
selected_clone_operation
active_clone
source
target
radius
feather
opacity
preview
pointer
drag
drag_started
drag_stopped
hover
hit_test
undo
redo
UndoSnapshot
processed_preview
TextureHandle
invalidate
inspector
manual_benchmarks
```

特に以下を確認する。

- `OperationId` がどこで発行されているか
- clone operation がどこで追加されているか
- source 指定と target クリック処理がどこにあるか
- pointer drag 処理がどこにあるか
- preview coordinate transform がどこにあるか
- Slice 4 の handle drag と競合しないか
- Undo snapshot がどこで積まれているか
- Redo stack がどこでクリアされるか
- preview cache invalidation がどこで行われているか
- export が `EditRecipe.clone_operations` をどこで受け取っているか

---

## 19. 実装手順

推奨順序：

1. 既存の clone operation 作成経路を調査する
2. `CloneStrokeId` を core 側に追加する
3. `CloneOperation` に `stroke_id` / `stroke_index` 相当を追加する
4. 既存の単発 operation 生成が壊れないようにする
5. stroke id 発行経路を追加する
6. Inspector に spacing ratio 設定を追加する
7. stroke sampling helper を追加する
8. sampling helper の unit test を追加する
9. active clone stroke state を UI 側に追加する
10. pointer press で stroke 開始する処理を追加する
11. pointer drag で spacing に応じた operations を追加する
12. pointer release で stroke を終了する
13. Undo snapshot が stroke 開始時に1回だけ積まれるようにする
14. preview invalidation を追加する
15. overlay 表示を active stroke に対応させる
16. 既存の operation 選択・編集・削除と競合しないか確認する
17. Undo/Redo 後の selection / active stroke 整合処理を追加する
18. docs を更新する
19. manual_benchmarks を更新する
20. fmt / test / build を実行する

---

## 20. 成功条件

以下を満たせば Slice 5 完了。

- `CloneStrokeId` が追加されている
- continuous stroke 由来 operations が同じ `CloneStrokeId` を持つ
- 既存の単発 `CloneOperation` との互換性がある
- 複製ブラシでドラッグすると複数 operations が生成される
- source と target の相対オフセットが stroke 中に維持される
- stamp spacing が半径と spacing ratio から決まる
- spacing ratio を Inspector から変更できる
- spacing が小さいほど密に、大きいほど疎に stamp が生成される
- 高速ドラッグでも線分補間で stamp が生成される
- クリックだけなら従来通り単発補修になる
- stroke 作成は Undo 1回で消える
- Redo 1回で stroke 全体が戻る
- 既存の operation 選択が壊れていない
- 既存の operation 編集が壊れていない
- 既存の operation 個別削除が壊れていない
- 既存の全補修消去が壊れていない
- 書き出しに continuous stroke の補修結果が反映される
- 書き出しに overlay が含まれない
- 既存テストが通る
- docs / manual_benchmarks が更新されている

---

## 21. 検証コマンド

最後に以下を実行する。

```bash
cargo fmt --all -- --check
cargo test -p silverturn-core clone --lib
cargo test -p silverturn-ui clone
cargo test -p silverturn-ui
cargo test --workspace
cargo build -p silverturn-ui
```

可能なら以下も実行する。

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

ただし、既存 clippy 警告が大量にある場合は、今回の変更で新規警告を増やさないことを優先する。

---

## 22. 手動確認項目

可能なら exe 起動後に以下を確認する。

```text
1. silverturn-ui.exe を起動する
2. 画像を開く
3. 複製ブラシモードにする
4. 複製元を指定する
5. クリックだけで単発補修を作る
6. ドラッグして連続補修を作る
7. 間隔を小さくして密な stroke を作る
8. 間隔を大きくして疎な stroke を作る
9. source と target の相対オフセットが保たれていることを確認する
10. 生成された operation を選択する
11. 選択した operation を編集する
12. 選択した operation を削除する
13. Ctrl+Z 1回で stroke 全体が消える
14. Ctrl+Y 1回で stroke 全体が戻る
15. Ctrl+Shift+Z でも Redo できる
16. 全補修消去が stroke 由来 operations も消す
17. 書き出し画像に overlay が含まれない
18. 書き出し画像に continuous stroke の補修結果が反映される
```

---

## 23. 最終報告形式

実装後、以下の形式で報告してください。

```markdown
## 実装内容

- 追加した主な機能:
  - CloneStrokeId
  - CloneOperation の stroke_id / stroke_index
  - 複製ブラシの continuous stroke
  - 半径ベースの stamp spacing
  - spacing Inspector
  - stroke 単位 Undo/Redo
  - active stroke overlay 更新

## 更新した主なファイル

- ...

## 非破壊契約

- RAW / base image へ焼き込んでいない
- continuous stroke は複数 CloneOperation として保存
- stroke_id は管理用メタデータ
- render / export は operation list を再適用
- overlay は UI 表示専用
- overlay は書き出しに含まれない

## Undo/Redo

- stroke 作成: Undo 1回で全体削除 / Redo 1回で全体復元
- 単発 operation: 既存通り
- 個別 operation 編集: 既存通り
- 個別 operation 削除: 既存通り

## テスト

- cargo fmt --all -- --check: pass/fail
- cargo test -p silverturn-core clone --lib: pass/fail
- cargo test -p silverturn-ui clone: pass/fail
- cargo test -p silverturn-ui: pass/fail
- cargo test --workspace: pass/fail
- cargo build -p silverturn-ui: pass/fail
- cargo clippy --workspace --all-targets -- -D warnings: pass/fail/not run

## 既知の制限

- ...

## 次に進めるべき Slice

次は、stroke 単位の管理機能、または HealOperation の導入に進むのがよい。
候補:
- stroke 単位選択
- stroke 単位削除
- stroke 単位の半径 / ぼかし / 不透明度一括編集
- RetouchTool abstraction
- HealOperation の型追加
- clone / heal の共通 overlay / Undo 設計
```

---

## GitHub push 用

Title:

```text
feat: add continuous clone brush strokes
```

Description:

```text
SilverTurnの非破壊複製ブラシに、ドラッグで複数のCloneOperationを生成するcontinuous strokeを追加した。同一ドラッグ内のoperationはCloneStrokeIdで束ねられ、source/targetの相対オフセットを維持しながら半径ベースのspacingでstampを生成する。ストローク作成はUndo/Redoで1操作として扱い、render/exportは従来通りoperation listを再適用する。
```

---

# Slice 6：ストローク単位の選択・削除・一括編集

## 目的

Slice 5 で、ドラッグによって複数の `CloneOperation` を生成し、同じ `CloneStrokeId` で束ねる continuous clone stroke を導入した。

Slice 6 では、`CloneStrokeId` を実際の UI 操作単位として使い、ストローク全体の選択・削除・一括編集を追加する。

今回の目的は、補修作業を「個別 stamp の集合」ではなく「ユーザーが描いた1本のストローク」として扱えるようにすること。  
これにより、連続補修の修正・削除・Undo/Redo の体験を商用編集ソフトに近づける。

---

## 前提

Slice 5 で以下が実装済みであること。

- `CloneStrokeId`
- `CloneOperation.stroke_id`
- `CloneOperation.stroke_index`
- continuous clone stroke
- stroke 単位 Undo/Redo
- spacing ratio
- active stroke overlay
- 既存 operation の個別選択・編集・削除

---

## 今回の到達点

1. `CloneStrokeId` を持つ operations を1つの stroke としてグループ化できる
2. UI 上で stroke 全体を選択できる
3. 選択対象を `Operation` と `Stroke` で区別できる
4. stroke 全体を削除できる
5. stroke 全体の半径を一括変更できる
6. stroke 全体のぼかしを一括変更できる
7. stroke 全体の不透明度を一括変更できる
8. stroke 単位編集は Undo/Redo 可能
9. 個別 operation 選択・編集も維持する
10. docs / manual_benchmarks を更新する

---

## 重要な制約

### やること

- `CloneStrokeId` を持つ operations のグループ化 helper を追加する
- UI 選択状態を operation / stroke の両方に対応させる
- stroke 全体削除を実装する
- stroke 全体の半径 / ぼかし / 不透明度一括編集を実装する
- Undo/Redo snapshot に画像バッファや texture を含めない
- export は従来通り operation list を再適用する
- overlay は UI 専用で export に混入させない

### やらないこと

- stroke 全体の平行移動は必須にしない
- stroke の形状変形は実装しない
- 複数 stroke の同時選択は実装しない
- HealOperation はまだ実装しない
- Tauri は導入しない

---

## 1. 選択対象型の導入

UI 側に、補修選択対象を表す enum を追加する。

候補：

```rust
enum SelectedRetouchTarget {
    CloneOperation(OperationId),
    CloneStroke(CloneStrokeId),
}
```

既存の `selected_clone_operation_id: Option<OperationId>` がある場合は、段階的に置き換える。

仕様：

- 個別 stamp 選択時は `CloneOperation(OperationId)`
- stroke 全体選択時は `CloneStroke(CloneStrokeId)`
- 現在画像に存在しない対象は自動解除する
- 画像切り替え時に invalid selection を clear する
- Undo/Redo 後に invalid selection を clear する

---

## 2. stroke grouping helper

core 側または UI 側の per-image clone state に以下の helper を追加する。

```rust
fn clone_operations_for_stroke(&self, stroke_id: CloneStrokeId) -> Vec<&CloneOperation>;
fn clone_operation_ids_for_stroke(&self, stroke_id: CloneStrokeId) -> Vec<OperationId>;
fn contains_clone_stroke(&self, stroke_id: CloneStrokeId) -> bool;
fn remove_clone_stroke(&mut self, stroke_id: CloneStrokeId) -> Vec<CloneOperation>;
fn update_clone_stroke<F>(&mut self, stroke_id: CloneStrokeId, update: F) -> usize
where
    F: Fn(&mut CloneOperation);
```

仕様：

- `stroke_id: None` の単発 operations は stroke helper の対象外
- operation list の順序を変えない
- update は対象 stroke の operations のみを変更する
- remove は対象 stroke の operations のみを削除する
- 見つからない stroke で panic しない

---

## 3. stroke ヒットテスト

Slice 5 までの individual operation hit test に加え、stroke hit test を追加する。

仕様：

- stroke の任意の stamp ring 付近をクリックすると、その stroke を選択できる
- 修飾キーなしクリックは既存 individual selection を優先してもよい
- Shift クリックまたは専用 UI で stroke 選択にしてもよい
- 既存操作との衝突を避けるため、最終仕様を docs に明記する

推奨仕様：

```text
通常クリック:
  - 最も近い CloneOperation を個別選択

Shift + クリック:
  - その CloneOperation が stroke_id を持つ場合、stroke 全体を選択
  - stroke_id がない場合、個別選択
```

理由：通常クリックで常に stroke 全体を選ぶと、Slice 4 の個別編集が使いにくくなるため。

---

## 4. overlay 表示

stroke 選択時に、同じ `CloneStrokeId` を持つ operations を一括強調表示する。

表示案：

- stroke 内の rings を通常より強調
- stroke の代表線または連結線を薄く表示
- selected stroke の source markers は控えめに表示
- individual selected operation とは見分けられる見た目にする

注意：

- 全 stamp に強い線を出すと見づらいので、選択 stroke だけ強調する
- overlay は export に含めない
- operation 数が多い stroke で描画が重くならないようにする

---

## 5. Inspector 表示

Inspector に選択対象に応じた表示を追加する。

### 個別 operation 選択時

既存どおり：

```text
選択中の補修
- id
- target
- source
- radius
- feather
- opacity
- 個別削除
```

### stroke 選択時

新規：

```text
選択中のストローク
- stroke id
- stamp 数
- 半径
- ぼかし
- 不透明度
- ストローク全体を削除
```

一括編集対象：

- 半径
- ぼかし
- 不透明度

値の初期表示：

- stroke 内の全 operations で同じ値ならその値を表示
- 値が混在している場合は「混在」と表示するか、代表値を表示する
- スライダーを動かしたら全 operations に同じ値を適用する

---

## 6. stroke 全体削除

Inspector に「ストローク全体を削除」ボタンを追加する。

仕様：

- selected target が `CloneStroke` の場合のみ有効
- 該当 stroke_id の operations をすべて削除する
- 削除後に選択状態を解除する
- preview cache を invalidation する
- Undo/Redo 可能にする
- export からも該当 stroke の効果が消える

---

## 7. stroke 一括編集

選択中 stroke の半径 / ぼかし / 不透明度を一括更新する。

Undo 粒度：

```text
スライダー操作開始:
  - 編集前 snapshot を1回だけ積む

ドラッグ中:
  - 対象 stroke の operations を更新
  - preview を更新または間引いて更新

操作終了:
  - 確定
```

最低条件：

- 履歴が大量に増えないこと
- Undo 1回で一括編集前に戻ること
- Redo 1回で一括編集後に戻ること

---

## 8. 既存個別編集との整合

必ず確認すること：

- individual operation 選択が維持される
- individual operation の半径 / ぼかし / 不透明度編集が維持される
- individual operation の source / target handle drag が維持される
- individual operation 削除が維持される
- stroke 選択中に individual handle drag が誤発火しない
- active stroke 作成中に stroke 選択が誤発火しない

---

## 9. テスト

core / helper テスト候補：

```text
clone_operations_for_stroke_returns_only_matching_operations
remove_clone_stroke_removes_all_matching_operations
remove_clone_stroke_preserves_other_operations
update_clone_stroke_updates_only_matching_operations
update_clone_stroke_preserves_operation_order
missing_stroke_returns_empty_or_false
stroke_selection_clears_when_stroke_removed
```

UI helper テスト候補：

```text
shift_click_selects_stroke_when_operation_has_stroke_id
normal_click_selects_individual_operation
stroke_bulk_update_changes_all_stamp_radii
stroke_bulk_delete_clears_selection
```

---

## 10. docs 更新

更新対象：

```text
docs/architecture.md
docs/manual_benchmarks.md
```

追記内容：

- Slice 6 で stroke 単位の選択・削除・一括編集が入ったこと
- individual operation と stroke の選択モードが分かれていること
- stroke 編集は operation list の該当 operations を更新するだけで、非破壊契約を維持すること
- overlay は export に含めないこと
- 既知の制限

制限例：

```markdown
## Clone stroke management limitations

- Only one stroke can be selected at a time.
- Multi-stroke selection is not implemented.
- Stroke translation/warping is not implemented.
- Stroke reordering is not implemented.
- Stroke-level edits update the underlying CloneOperation entries.
```

---

## 11. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test -p silverturn-core clone --lib
cargo test -p silverturn-ui clone
cargo test -p silverturn-ui
cargo test --workspace
cargo build -p silverturn-ui
```

可能なら：

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

---

## 12. 最終報告形式

```markdown
## 実装内容

- SelectedRetouchTarget
- CloneStrokeId grouping helper
- stroke selection
- stroke overlay highlight
- stroke delete
- stroke bulk radius/feather/opacity edit
- Undo/Redo integration

## 非破壊契約

- RAW / base image へ焼き込んでいない
- stroke editing updates CloneOperation entries only
- render/export は operation list を再適用
- overlay は export に含めない

## テスト

- cargo fmt --all -- --check: pass/fail
- cargo test -p silverturn-core clone --lib: pass/fail
- cargo test -p silverturn-ui clone: pass/fail
- cargo test -p silverturn-ui: pass/fail
- cargo test --workspace: pass/fail
- cargo build -p silverturn-ui: pass/fail

## 既知の制限

- ...

## 次に進めるべき Slice

次は RetouchTool abstraction と HealOperation の土台を導入する。
```

---

## GitHub push 用

Title:

```text
feat: add clone stroke selection and bulk editing
```

Description:

```text
CloneStrokeIdで束ねられたcontinuous clone strokeをUI上で選択・削除・一括編集できるようにした。stroke単位の半径・ぼかし・不透明度編集は underlying CloneOperation entries を非破壊に更新し、Undo/Redoとexportにも反映される。
```

---

# Slice 7：Retouch tool 抽象化・RetouchOperation 基盤

## 目的

Slice 6 までで、非破壊複製ブラシは単発 operation、continuous stroke、stroke 単位選択・削除・一括編集まで進んだ。

Slice 7 では、今後 `HealOperation` や別の補修ツールを追加するため、clone 専用に増えてきた型・UI・overlay・Undo 経路を抽象化する。

目的は「Heal をすぐ完成させること」ではない。  
`CloneOperation` に密結合した構造を、`RetouchOperation` / `RetouchTool` / 共通 overlay / 共通 selection に移行できる土台を作る。

---

## 今回の到達点

1. `RetouchTool` enum を追加する
2. `RetouchOperation` enum または同等の抽象型を追加する
3. 既存 `CloneOperation` を `RetouchOperation::Clone` として扱えるようにする
4. 既存 render/export 結果を変えない
5. UI の選択対象を clone 専用名から retouch 汎用名へ段階的に移す
6. overlay / hit test helper を retouch 汎用名へ整理する
7. Undo/Redo snapshot の契約を維持する
8. docs を更新する

---

## 重要な制約

### やること

- 既存 clone 機能を壊さない
- render/export の結果を変えない
- 型名・関数名を一気に全面変更せず、互換レイヤーを使う
- `CloneOperation` 自体は残してよい
- 新しい `HealOperation` は skeleton だけでもよい
- UI の tool selection を `RetouchTool::Clone` 前提で整理する

### やらないこと

- Heal の本格レンダリングは Slice 8 に回す
- Tauri は導入しない
- operation list の永続化形式を大きく壊さない
- clone のアルゴリズムを変えない
- export 結果を変えない

---

## 1. RetouchTool の導入

core または ui 共通型として以下を追加する。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetouchTool {
    Clone,
    Heal,
}
```

現時点では `Heal` は UI に非表示または disabled でもよい。  
ただし、型として存在させることで後続 Slice 8 の導入を簡単にする。

---

## 2. RetouchOperation の導入

推奨：

```rust
#[derive(Debug, Clone)]
pub enum RetouchOperation {
    Clone(CloneOperation),
    Heal(HealOperation),
}
```

ただし、Slice 7 では `HealOperation` は最小 skeleton でよい。

```rust
#[derive(Debug, Clone)]
pub struct HealOperation {
    pub id: OperationId,
    pub stroke_id: Option<CloneStrokeId>,
    pub stroke_index: Option<u32>,
    pub source: ...,
    pub target: ...,
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
}
```

`HealOperation` の座標型は `CloneOperation` と揃える。

### 注意

- `CloneStrokeId` という名前が heal に不自然なら、今後のために `RetouchStrokeId` へ移行する検討をする
- ただし既存コードを大きく壊すなら、Slice 7 では alias で逃がしてよい

例：

```rust
pub type RetouchStrokeId = CloneStrokeId;
```

または新規型：

```rust
pub struct RetouchStrokeId(u64);
```

選択は既存影響範囲を見て決めること。

---

## 3. 互換レイヤー

既存の `EditRecipe.clone_operations` をすぐに `retouch_operations` へ全面移行すると破壊的変更が大きい可能性がある。

推奨手順：

### 案A：低リスク

- `EditRecipe.clone_operations` は残す
- `RetouchOperation` は UI / helper 側の抽象化として導入
- render/export は従来通り `clone_operations` を読む
- Slice 8 以降で `heal_operations` または `retouch_operations` へ拡張

### 案B：中リスク

- `EditRecipe.retouch_operations` を追加
- 既存 clone operations を移行する
- 互換用に `clone_operations()` accessor を残す

今回の推奨は案A。  
理由：Slice 7 は抽象化の準備であり、render/export まで大改造すると回帰リスクが高い。

---

## 4. UI 選択型の整理

Slice 6 の `SelectedRetouchTarget` をさらに汎用化する。

候補：

```rust
enum SelectedRetouchTarget {
    Operation(OperationId),
    Stroke(RetouchStrokeId),
}
```

または tool 種別を含める。

```rust
enum SelectedRetouchTarget {
    CloneOperation(OperationId),
    CloneStroke(CloneStrokeId),
    HealOperation(OperationId),
    HealStroke(RetouchStrokeId),
}
```

推奨は前者。  
ただし operation id が clone / heal で衝突しうる設計なら、tool 種別を含める。

---

## 5. overlay / hit test の整理

clone 専用関数名を retouch 汎用名に寄せる。

例：

```text
draw_clone_overlay -> draw_retouch_overlay
hit_test_clone_operation -> hit_test_retouch_operation
selected_clone_operation -> selected_retouch_target
active_clone_drag_handle -> active_retouch_drag_handle
```

ただし、既存コードを無理に大規模 rename しない。  
安全な範囲で段階的に行う。

---

## 6. Undo/Redo 契約

Undo/Redo snapshot は引き続き以下を守る。

- operation list / recipe state だけを保存する
- `ImageBuffer` を保存しない
- `TextureHandle` を保存しない
- UI overlay state は必要なら復元後に整合処理する

Undo/Redo 後：

```text
clear_invalid_selected_retouch_target()
clear_active_retouch_drag_state()
invalidate_current_preview()
```

相当を実行する。

---

## 7. テスト

候補：

```text
retouch_operation_wraps_clone_operation
retouch_tool_clone_is_default
selected_retouch_target_clears_when_missing
clone_render_output_unchanged_after_retouch_abstraction
undo_snapshot_does_not_include_image_buffers
```

render output test が重い場合は、既存 clone tests が全通することを重視する。

---

## 8. docs 更新

更新対象：

```text
docs/architecture.md
docs/ui_architecture_separation.md
docs/manual_benchmarks.md
```

追記内容：

- Slice 7 で retouch abstraction を導入したこと
- `CloneOperation` は既存非破壊操作として維持されること
- `RetouchTool` は clone / heal などのツール選択を表すこと
- `RetouchOperation` は今後の operation 統合の基盤であること
- Slice 7 時点では Heal のレンダリングは未実装または skeleton であること

---

## 9. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test -p silverturn-core clone --lib
cargo test -p silverturn-ui clone
cargo test -p silverturn-ui
cargo test --workspace
cargo build -p silverturn-ui
```

---

## 10. 最終報告形式

```markdown
## 実装内容

- RetouchTool
- RetouchOperation foundation
- HealOperation skeleton
- selected retouch target 整理
- overlay / hit test naming 整理

## 互換性

- 既存 CloneOperation は維持
- render/export 結果は変更なし
- Undo/Redo 契約は維持

## テスト

- cargo fmt --all -- --check: pass/fail
- cargo test -p silverturn-core clone --lib: pass/fail
- cargo test -p silverturn-ui clone: pass/fail
- cargo test -p silverturn-ui: pass/fail
- cargo test --workspace: pass/fail
- cargo build -p silverturn-ui: pass/fail

## 次に進めるべき Slice

HealOperation の MVP レンダリングと UI を追加する。
```

---

## GitHub push 用

Title:

```text
refactor: introduce retouch operation foundation
```

Description:

```text
CloneOperationに密結合していた補修ツール基盤を、将来のHealOperation追加に備えてRetouchTool/RetouchOperationベースへ段階的に整理した。既存cloneのrender/export結果とUndo/Redo契約は維持し、UI選択・overlay・hit testの命名と責務をretouch汎用化した。
```

---

# Slice 8：HealOperation 非破壊ヒールブラシ MVP

## 目的

Slice 7 で `RetouchTool` / `RetouchOperation` の基盤を導入した。

Slice 8 では、非破壊 `HealOperation` を追加し、MVP のヒールブラシを実装する。

ここでの Heal は、AI inpaint や content-aware fill ではない。  
まずは clone と同様に source / target を持ち、source からサンプルした内容を target 周辺へなじませる軽量な補修処理として実装する。

目的は、非破壊補修ツールを clone 以外にも拡張できることを確認すること。

---

## 今回の到達点

1. `HealOperation` を正式に追加する
2. `RetouchTool::Heal` を UI で選択できる
3. Heal 用の source 指定・target stamp 作成ができる
4. Heal 用 overlay を表示できる
5. HealOperation が preview に反映される
6. HealOperation が export に反映される
7. HealOperation の個別選択・削除ができる
8. HealOperation の半径 / ぼかし / 不透明度を編集できる
9. Undo/Redo に対応する
10. docs / manual_benchmarks を更新する

---

## 重要な制約

### やること

- 非破壊 operation として保存する
- RAW / base image に焼き込まない
- preview/export で同じ operation を再適用する
- overlay は UI 専用にする
- clone の既存挙動を壊さない
- Heal の画質は MVP と割り切る

### やらないこと

- AI inpaint は実装しない
- content-aware fill は実装しない
- 高度な Poisson blending は必須にしない
- GPU 処理化しない
- Tauri は導入しない

---

## 1. HealOperation の定義

既存の `CloneOperation` と座標・半径・ぼかし・不透明度の形を揃える。

候補：

```rust
#[derive(Debug, Clone)]
pub struct HealOperation {
    pub id: OperationId,
    pub stroke_id: Option<RetouchStrokeId>,
    pub stroke_index: Option<u32>,
    pub source: ClonePoint,
    pub target: ClonePoint,
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
}
```

型名は既存座標型に合わせる。

注意：

- `OperationId` の一意性を clone / heal 間で保証する
- 既存 `CloneStrokeId` を使い続ける場合は docs に理由を書く
- 可能なら `RetouchStrokeId` に統一する

---

## 2. recipe への保存

低リスク案：

```rust
pub struct EditRecipe {
    pub clone_operations: Vec<CloneOperation>,
    pub heal_operations: Vec<HealOperation>,
    ...
}
```

または、Slice 7 で `retouch_operations` に移行済みなら：

```rust
pub retouch_operations: Vec<RetouchOperation>
```

推奨：既存コードへの影響が小さい方を選ぶ。

必須：

- preview と export が同じ recipe 情報を使う
- UndoSnapshot に heal operations を含める
- ImageBuffer / TextureHandle を snapshot に含めない

---

## 3. Heal レンダリング MVP

MVP の処理方針：

1. source patch を取得
2. target patch と同じ位置に貼る
3. target 周辺の色・明度にある程度なじませる
4. feather / opacity を適用する

最低実装：

```text
healed = mix(target_original, source_sample, opacity * feather_mask)
```

推奨 MVP：

```text
source_detail = source_sample - blur(source_patch)
target_base = blur(target_patch)
healed = target_base + source_detail
result = mix(target_original, healed, opacity * feather_mask)
```

理由：単純 clone より target の明度・色に馴染みやすい。

注意：

- まずは CPU 実装でよい
- 境界外アクセスで panic しない
- 半径が小さい場合も安全に処理する
- 色空間の扱いは既存 render pipeline に合わせる
- 既存 clone の出力を変えない

---

## 4. RenderEngine への統合

`Retouched` stage で以下の順序を明確にする。

推奨：

```text
1. clone operations
2. heal operations
```

ただし `retouch_operations` として統合済みなら、operation list の順序通りに適用する。

docs に適用順序を書くこと。

---

## 5. UI tool selection

Inspector または toolbar に retouch tool selector を追加する。

表示例：

```text
補修ツール
- 複製
- ヒール
```

仕様：

- Clone 選択時は既存 clone brush と同じ挙動
- Heal 選択時は HealOperation を作る
- source 指定 UI は clone と共通でよい
- radius / feather / opacity UI は共通でよい
- spacing は continuous heal stroke にも流用してよいが、Slice 8 では単発 heal だけでもよい

推奨：Slice 8 では heal も continuous stroke に対応させる。  
難しい場合は docs に「Heal continuous stroke は未実装」と書く。

---

## 6. overlay / selection / editing

HealOperation でも以下を使えるようにする。

- source marker
- target marker
- radius ring
- operation hit test
- individual selection
- individual delete
- radius / feather / opacity edit
- source / target handle drag

可能なら clone と共通 helper を使う。

---

## 7. Undo/Redo

以下を確認する。

- HealOperation 作成を Undo/Redo できる
- HealOperation 削除を Undo/Redo できる
- HealOperation 編集を Undo/Redo できる
- HealOperation stroke 作成を Undo/Redo できる場合は stroke 単位で戻る
- Undo/Redo 後に invalid selection が残らない
- preview が更新される

---

## 8. テスト

core 側：

```text
heal_operation_can_be_stored_in_recipe
heal_operation_does_not_modify_source_buffer
heal_operation_applies_to_preview
heal_operation_export_matches_preview_path
heal_operation_handles_edges_without_panic
heal_operation_opacity_zero_is_noop
heal_operation_opacity_one_changes_target_region
```

UI/helper 側：

```text
retouch_tool_heal_creates_heal_operation
heal_operation_selection_works
heal_operation_delete_clears_selection
heal_operation_edit_invalidates_preview
```

---

## 9. docs 更新

更新対象：

```text
docs/architecture.md
docs/manual_benchmarks.md
```

追記内容：

- `HealOperation` の非破壊契約
- MVP heal のアルゴリズム概要
- clone と heal の違い
- preview/export が同じ operations を再適用すること
- overlay は export に含めないこと
- 既知の制限

制限例：

```markdown
## Heal brush limitations

- Heal is currently a lightweight source-based blend, not AI inpainting.
- Content-aware fill is not implemented.
- Advanced Poisson blending is not implemented.
- Heal quality may vary near high-contrast edges.
- Overlay is UI-only and is not exported.
```

---

## 10. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test -p silverturn-core heal --lib
cargo test -p silverturn-core clone --lib
cargo test -p silverturn-ui retouch
cargo test -p silverturn-ui
cargo test --workspace
cargo build -p silverturn-ui
```

---

## 11. 最終報告形式

```markdown
## 実装内容

- HealOperation
- Heal render MVP
- RetouchTool::Heal UI
- Heal overlay / selection / deletion / editing
- Heal preview/export integration
- Undo/Redo integration

## 非破壊契約

- RAW / base image へ焼き込んでいない
- HealOperation は recipe に保存
- preview/export は同じ HealOperation を再適用
- overlay は export に含めない

## テスト

- cargo fmt --all -- --check: pass/fail
- cargo test -p silverturn-core heal --lib: pass/fail
- cargo test -p silverturn-core clone --lib: pass/fail
- cargo test -p silverturn-ui retouch: pass/fail
- cargo test -p silverturn-ui: pass/fail
- cargo test --workspace: pass/fail
- cargo build -p silverturn-ui: pass/fail

## 既知の制限

- ...

## 次に進めるべき Slice

補修操作リストと表示/非表示/順序管理を実装する。
```

---

## GitHub push 用

Title:

```text
feat: add non-destructive heal brush MVP
```

Description:

```text
非破壊補修ツールとしてHealOperationを追加し、source-based blendによるMVPヒールブラシを実装した。HealOperationはrecipeに保存され、preview/exportで再適用される。CloneOperation同様、overlay・選択・削除・編集・Undo/Redoに対応する。
```

---

# Slice 9：補修操作リスト・表示/非表示・順序管理

## 目的

Slice 8 までで、clone / heal の非破壊補修操作が増え、operation / stroke の選択・編集・削除が可能になった。

Slice 9 では、補修操作を Inspector 内または専用パネルで一覧管理できるようにする。

目的は、画像上の overlay だけに依存せず、operation list から補修を選択・無効化・削除・順序変更できるようにすること。

---

## 今回の到達点

1. 現在画像の retouch operations を一覧表示する
2. operation / stroke をリストから選択できる
3. operation / stroke を表示/非表示にできる
4. operation / stroke を削除できる
5. operation の順序を上下に移動できる
6. 有効/無効状態が preview/export に反映される
7. Undo/Redo に対応する
8. docs / manual_benchmarks を更新する

---

## 重要な制約

### やること

- operation list は現在画像だけを対象にする
- 有効/無効は非破壊メタデータとして持つ
- 無効 operation は preview/export で適用しない
- 順序変更は operation list の順序を変える
- overlay は有効/無効状態を反映する
- Undo/Redo に対応する

### やらないこと

- 複数画像横断の補修一覧は作らない
- 複雑な履歴タイムラインは作らない
- レイヤーシステムは作らない
- Tauri は導入しない

---

## 1. enabled flag の導入

`CloneOperation` / `HealOperation` に `enabled: bool` を追加する。  
既存データや既存 constructor では default `true` にする。

例：

```rust
pub enabled: bool,
```

仕様：

- `enabled == false` の operation は render/export で skip する
- overlay では disabled 表示にするか、薄く表示する
- operation list ではチェックボックスで切り替える
- Undo/Redo に含める

---

## 2. operation list UI

Inspector に「補修リスト」セクションを追加する。

表示項目：

```text
- enabled checkbox
- 種類: Clone / Heal
- id または index
- stroke id がある場合は stroke 表示
- 半径 / 不透明度などの簡易情報
- 選択状態
```

操作：

- クリックで選択
- checkbox で有効/無効
- 削除ボタン
- 上へ移動
- 下へ移動

---

## 3. stroke 表示

stroke がある場合、以下のどちらかで表示する。

### 案A：flattened 表示

operation を1行ずつ表示。stroke_id を併記。

### 案B：grouped 表示

stroke を親行として表示し、その下に stamp operations を折りたたみ表示。

推奨は案Bだが、実装が重い場合は案Aでよい。  
ただし Slice 6 の stroke selection があるなら、stroke 行を出せると望ましい。

---

## 4. 順序変更

operation list の順序を上下に移動できるようにする。

仕様：

- 上ボタンで1つ前へ移動
- 下ボタンで1つ後ろへ移動
- index 範囲外なら無効
- stroke 行を移動する場合は stroke 内の operations をまとまりとして移動する
- individual operation 行を移動する場合はその operation だけ移動する
- 移動後 preview/export に反映する
- Undo/Redo に対応する

---

## 5. render/export への反映

`enabled == false` の operation は skip する。

順序変更は render/export 結果に影響するため、preview invalidation を必ず行う。

確認：

- enabled off で補修効果が消える
- enabled on で補修効果が戻る
- export にも同じ結果が反映される
- overlay は export に含めない

---

## 6. Undo/Redo

以下を Undo/Redo 対象にする。

- enabled toggle
- operation delete
- stroke delete
- operation reorder
- stroke reorder

Undo/Redo 後：

- selection の整合性を確認する
- preview を更新する
- operation list UI を更新する

---

## 7. テスト

core/helper テスト：

```text
disabled_clone_operation_is_skipped
disabled_heal_operation_is_skipped
toggle_enabled_affects_render_recipe
move_operation_up_preserves_all_operations
move_operation_down_preserves_all_operations
move_stroke_as_group_preserves_internal_order
remove_disabled_operation_works
```

UI/helper テスト：

```text
operation_list_selects_operation
toggle_enabled_invalidates_preview
reorder_invalidates_preview
selection_clears_when_selected_operation_deleted
```

---

## 8. docs 更新

更新対象：

```text
docs/architecture.md
docs/manual_benchmarks.md
```

追記内容：

- retouch operation list
- enabled flag
- disabled operation は preview/export で skip されること
- operation order が render/export に影響すること
- stroke group reorder の仕様
- 既知の制限

---

## 9. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test -p silverturn-core retouch --lib
cargo test -p silverturn-ui retouch
cargo test -p silverturn-ui
cargo test --workspace
cargo build -p silverturn-ui
```

---

## 10. 最終報告形式

```markdown
## 実装内容

- Retouch operation list UI
- enabled flag
- operation/stroke selection from list
- operation/stroke delete from list
- operation/stroke reorder
- preview/export integration
- Undo/Redo integration

## 非破壊契約

- enabled/reorder/delete は recipe state の変更のみ
- RAW / base image へ焼き込んでいない
- export は enabled/order を反映

## テスト

- ...

## 既知の制限

- ...

## 次に進めるべき Slice

ImageId / ImageStore の本格移行を行い、Tauri 化に向けた画像セッションモデルを安定させる。
```

---

## GitHub push 用

Title:

```text
feat: add retouch operation list management
```

Description:

```text
現在画像の非破壊retouch operationsを一覧管理できるUIを追加した。operation/strokeの選択、enabled切替、削除、順序変更に対応し、preview/exportとUndo/Redoに反映される。
```

---

# Slice 10：ImageId / ImageStore 本格移行

## 目的

これまでの補修機能は per-image state に依存しているが、今後 Tauri 化・非同期 preview job・大量画像管理へ進むには、画像の主キーを `PathBuf` や UI index から切り離す必要がある。

Slice 10 では、`ImageId` / `ImageRecord` / `ImageStore` を本格導入し、選択中画像・補修状態・preview cache・Undo/Redo の参照を可能な範囲で `ImageId` ベースへ移行する。

---

## 今回の到達点

1. `ImageId` を導入または既存実装を強化する
2. `ImageRecord` を導入または強化する
3. `ImageStore` を導入または強化する
4. selected image を `ImageId` ベースにする
5. per-image retouch state を `ImageId` ベースにする
6. preview cache key の準備を行う
7. `PathBuf` 主キー依存を洗い出す
8. docs を更新する

---

## 重要な制約

### やること

- `PathBuf` はファイル場所として保持する
- `ImageId` はアプリ内セッション主キーとして使う
- UI index を画像主キーにしない
- path string を key にしない
- 既存 egui UI の挙動を維持する
- Tauri はまだ導入しない

### やらないこと

- 永続 ImageId は必須にしない
- ファイル監視やリネーム追跡は実装しない
- preview cache の完全再設計は Slice 11 に回す
- UI 全体を書き換えない

---

## 1. ImageId

推奨定義：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ImageId(u64);

impl ImageId {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}
```

仕様：

- path hash にしない
- UI index にしない
- session 内連番でよい
- sort/filter で変わらない

---

## 2. ImageRecord

推奨：

```rust
pub struct ImageRecord {
    pub id: ImageId,
    pub path: PathBuf,
    pub file_name: String,
    pub display_name: String,
    pub original_index: usize,
}
```

必要なら：

```rust
pub dimensions: Option<(u32, u32)>,
pub loaded: bool,
```

---

## 3. ImageStore

推奨：

```rust
pub struct ImageStore {
    records: Vec<ImageRecord>,
    by_id: HashMap<ImageId, usize>,
    by_path: HashMap<PathBuf, ImageId>,
    next_id: u64,
}
```

メソッド：

```rust
pub fn insert_path(&mut self, path: PathBuf) -> ImageId;
pub fn get(&self, id: ImageId) -> Option<&ImageRecord>;
pub fn get_mut(&mut self, id: ImageId) -> Option<&mut ImageRecord>;
pub fn id_for_path(&self, path: &Path) -> Option<ImageId>;
pub fn path_for_id(&self, id: ImageId) -> Option<&Path>;
pub fn iter(&self) -> impl Iterator<Item = &ImageRecord>;
pub fn len(&self) -> usize;
pub fn is_empty(&self) -> bool;
```

---

## 4. selected image 移行

以下のような状態を探す。

```rust
selected_image: Option<PathBuf>
selected_path: Option<PathBuf>
current_image_index: Option<usize>
```

可能な範囲で以下へ移行する。

```rust
selected_image_id: Option<ImageId>
```

注意：

- UI 表示には `ImageStore` から `ImageRecord` を引く
- 既存処理が path を必要とする場合だけ `path_for_id()` で取得する
- 新規コードで path string key を増やさない

---

## 5. per-image state 移行

以下を可能な範囲で `ImageId` key にする。

- retouch operations
- edit recipe
- undo snapshot の per-image state
- selected retouch target の画像紐付け
- preview cache の準備 key

例：

```rust
HashMap<PathBuf, ImageEditState>
```

を：

```rust
HashMap<ImageId, ImageEditState>
```

へ移行する。

---

## 6. 残す PathBuf 依存

以下は今回残してよい。

- ファイル読み込み
- ファイル書き出し
- 表示名生成
- メタデータ読み込み
- 既存 preview cache の一部

ただし、docs に残タスクとして明記する。

---

## 7. テスト

必須候補：

```text
insert_path_assigns_unique_image_ids
insert_same_path_returns_same_image_id
image_store_get_by_id
image_store_id_for_path
image_store_preserves_insertion_order
selected_image_id_resolves_to_path
per_image_state_uses_image_id
missing_image_id_returns_none
```

---

## 8. docs 更新

更新対象：

```text
docs/architecture.md
docs/ui_architecture_separation.md
```

追記内容：

- `ImageId` は session 内画像主キー
- `PathBuf` はファイル場所
- `ImageStore` が ID / path / display name を管理
- retouch state は `ImageId` key へ移行
- 残っている `PathBuf` key state の一覧

---

## 9. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test -p silverturn-core image_store --lib
cargo test -p silverturn-ui image
cargo test -p silverturn-ui retouch
cargo test -p silverturn-ui
cargo test --workspace
cargo build -p silverturn-ui
```

---

## 10. 最終報告形式

```markdown
## 実装内容

- ImageId
- ImageRecord
- ImageStore
- selected_image_id 移行
- per-image retouch state の ImageId 移行

## 残っている PathBuf 主キー依存

- ...

## テスト

- ...

## 次に進めるべき Slice

preview cache / edit revision / 非同期 preview job generation を導入する。
```

---

## GitHub push 用

Title:

```text
refactor: migrate image session state to ImageId
```

Description:

```text
画像セッションの主キーとしてImageId/ImageStoreを導入し、選択中画像およびper-image retouch stateをPathBuf依存からImageIdベースへ段階移行した。今後のpreview cache再設計とTauri bridge化に向けた土台を整備した。
```

---

# Slice 11：preview cache / edit revision / 非同期ジョブ世代管理

## 目的

Slice 10 で `ImageId` / `ImageStore` が導入され、画像セッション状態の主キーが安定した。

Slice 11 では、preview cache を `ImageId + edit_revision + preview_size` ベースに再設計し、非同期 preview job の古い結果が新しい表示を上書きしないようにする。

これは Tauri 化の前提である。  
Web UI へ移行すると、preview 生成と UI 操作の非同期性が強くなるため、今のうちに egui 側で generation / revision 管理を入れておく。

---

## 今回の到達点

1. `EditRevision` を導入する
2. `PreviewSize` を導入する
3. `PreviewCacheKey` を導入する
4. preview cache を `ImageId` ベースにする
5. 編集操作ごとに `edit_revision` を increment する
6. preview job に generation id を持たせる
7. 古い preview result を破棄する
8. preview invalidation を集約する
9. docs を更新する

---

## 重要な制約

### やること

- 古い preview が新しい表示を上書きしないようにする
- cache key から path string を排除する
- preview と export の品質/経路を混同しない
- Undo/Redo 後も revision を更新する
- Tauri bridge 化しやすいイベント設計を意識する

### やらないこと

- Tauri はまだ導入しない
- GPU texture sharing は実装しない
- export pipeline の全面再設計はしない
- Base64 preview 転送設計はしない

---

## 1. EditRevision

推奨：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EditRevision(u64);
```

仕様：

- image edit state ごとに持つ
- retouch operation 追加/編集/削除で increment
- global edit param 変更で increment
- Undo/Redo でも increment
- preview result は request 時の revision を持つ

---

## 2. PreviewSize

推奨：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreviewSize {
    Thumbnail,
    Fit,
    Full,
}
```

必要なら dimensions を含める。

```rust
pub enum PreviewSize {
    Thumbnail { max_edge: u32 },
    Fit { width: u32, height: u32 },
    Full,
}
```

---

## 3. PreviewCacheKey

推奨：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PreviewCacheKey {
    pub image_id: ImageId,
    pub edit_revision: EditRevision,
    pub preview_size: PreviewSize,
}
```

必要なら：

```rust
pub color_space_id: Option<ColorSpaceId>,
pub view_transform_id: Option<ViewTransformId>,
```

ただし今回は最小でよい。

---

## 4. PreviewJobId / generation

非同期 preview job に generation を持たせる。

候補：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PreviewJobId(u64);
```

preview request：

```rust
pub struct PreviewRequest {
    pub job_id: PreviewJobId,
    pub key: PreviewCacheKey,
}
```

preview result：

```rust
pub struct PreviewResult {
    pub job_id: PreviewJobId,
    pub key: PreviewCacheKey,
    pub image: ...,
}
```

UI 側は現在期待している key/job より古い result を捨てる。

---

## 5. invalidation 集約

散らばっている cache clear / texture clear / preview refresh を集約する。

候補：

```rust
fn mark_image_dirty(&mut self, image_id: ImageId, reason: PreviewInvalidationReason);
fn request_preview(&mut self, image_id: ImageId, size: PreviewSize);
fn accept_preview_result(&mut self, result: PreviewResult) -> bool;
```

`accept_preview_result` は以下を確認する。

- image_id が現在存在する
- edit_revision が現在のものと一致する
- preview_size が要求と一致する
- job_id が現在期待しているもの以上

一致しない result は破棄する。

---

## 6. Undo/Redo との関係

Undo/Redo 後は recipe state が変わるため revision を increment する。

仕様：

```text
Undo 実行:
  - state restore
  - edit_revision increment
  - invalid selection clear
  - preview invalidation

Redo 実行:
  - state restore
  - edit_revision increment
  - invalid selection clear
  - preview invalidation
```

---

## 7. テスト

候補：

```text
preview_cache_key_uses_image_id_not_path
edit_revision_increments_on_retouch_change
edit_revision_increments_on_undo
edit_revision_increments_on_redo
old_preview_result_is_rejected
matching_preview_result_is_accepted
preview_cache_distinguishes_preview_size
mark_image_dirty_invalidates_current_preview
```

---

## 8. docs 更新

更新対象：

```text
docs/architecture.md
docs/ui_architecture_separation.md
```

追記内容：

- PreviewCacheKey
- EditRevision
- PreviewJobId / generation
- old preview result rejection
- Tauri PreviewReady event へ繋がる設計

---

## 9. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test -p silverturn-core preview --lib
cargo test -p silverturn-ui preview
cargo test -p silverturn-ui
cargo test --workspace
cargo build -p silverturn-ui
```

---

## 10. 最終報告形式

```markdown
## 実装内容

- EditRevision
- PreviewSize
- PreviewCacheKey
- PreviewJobId
- preview invalidation 集約
- old preview result rejection

## 重要な契約

- cache key は ImageId ベース
- 古い revision の preview result は破棄
- Undo/Redo で revision increment

## テスト

- ...

## 次に進めるべき Slice

Tauri v2 基盤と Rust bridge を追加する。
```

---

## GitHub push 用

Title:

```text
refactor: add preview revision and generation tracking
```

Description:

```text
PreviewCacheKeyをImageId/EditRevision/PreviewSizeベースに整理し、PreviewJobIdによる世代管理を追加した。編集・Undo/Redoでrevisionを更新し、古いpreview resultが新しい表示を上書きしないようにした。
```

---

# Slice 12：Tauri v2 基盤・Rust bridge・最小 Web UI

## 目的

Slice 11 までで、Tauri 化に必要な ImageId / preview revision / preview job 世代管理が整ってきた。

Slice 12 では、既存 egui 版を壊さずに Tauri v2 アプリの最小構成を追加する。

目的は、製品 UI の全面移行ではなく、Rust core を Tauri command / event 経由で呼べる bridge の土台を作ること。

---

## 今回の到達点

1. Tauri v2 アプリ構成を追加する
2. Web frontend は Svelte + TypeScript + Vite を使う
3. Rust command bridge を追加する
4. 画像一覧取得 command を追加する
5. selected image 設定 command を追加する
6. preview request command を追加する
7. preview ready event の土台を追加する
8. TypeScript 側 bridge 層を追加する
9. 最小 AppShell を表示する
10. egui 版 build/test を壊さない

---

## 重要な制約

### やること

- egui 版を残す
- core crate を共有する
- Tauri 固有処理を bridge 層に閉じ込める
- UI コンポーネントが直接 invoke しないようにする
- TypeScript 型を用意する
- preview はまず URL / path 参照で表示する
- Base64 巨大画像転送は避ける

### やらないこと

- 既存 egui UI を削除しない
- 全機能移植しない
- 補修 overlay の Tauri 実装は Slice 15 に回す
- export UI は Slice 16 に回す
- GPU texture sharing は実装しない

---

## 1. ディレクトリ構成

既存 workspace に合わせて、以下のどちらかを選ぶ。

案A：apps 配下

```text
apps/silverturn-tauri/
  src-tauri/
  src/
```

案B：crate 配下

```text
crates/silverturn-tauri/
  src-tauri/
  src/
```

推奨は workspace の既存構造に合わせること。

---

## 2. Frontend 構成

採用：

```text
Tauri v2
Svelte
TypeScript
Vite
CSS variables
```

初期ディレクトリ例：

```text
src/
  app/
  bridge/
  components/
  layouts/
  stores/
  styles/
  types/
```

---

## 3. Rust commands

最小 commands：

```rust
#[tauri::command]
async fn list_images(...) -> Result<Vec<ImageRecordDto>, AppErrorDto>;

#[tauri::command]
async fn select_image(image_id: u64, ...) -> Result<(), AppErrorDto>;

#[tauri::command]
async fn request_preview(image_id: u64, preview_size: String, ...) -> Result<PreviewRequestDto, AppErrorDto>;
```

DTO は Tauri 用に serde 対応する。

---

## 4. Rust events

イベント名候補：

```text
preview://ready
preview://failed
app://error
```

PreviewReady payload：

```rust
pub struct PreviewReadyEventDto {
    pub image_id: u64,
    pub edit_revision: u64,
    pub preview_size: String,
    pub url: String,
}
```

注意：

- 大きな画像バイナリを event payload に入れない
- Base64 を避ける
- url は安全なローカルリソース参照にする

---

## 5. TypeScript bridge

`src/bridge/tauri.ts` に command wrapper を置く。

```ts
export async function listImages(): Promise<ImageRecord[]>;
export async function selectImage(imageId: ImageId): Promise<void>;
export async function requestPreview(req: PreviewRequest): Promise<void>;
export function onPreviewReady(handler: (event: PreviewReadyEvent) => void): UnlistenFn;
```

UI コンポーネントから `invoke` を直接呼ばないこと。

---

## 6. TypeScript types

`src/types/domain.ts` に置く。

```ts
export type ImageId = number;

export type ImageRecord = {
  id: ImageId;
  path: string;
  fileName: string;
  displayName: string;
  originalIndex: number;
};

export type PreviewSize = "thumbnail" | "fit" | "full";

export type PreviewReadyEvent = {
  imageId: ImageId;
  editRevision: number;
  previewSize: PreviewSize;
  url: string;
};

export type AppError = {
  code: string;
  message: string;
  detail?: string;
};
```

---

## 7. 最小 UI

`AppShell` だけ作る。

表示：

```text
- 左: image list placeholder
- 中央: preview placeholder
- 右: inspector placeholder
- 下: filmstrip placeholder
```

まだ本格デザインは不要。  
CSS tokens は最小だけ入れる。

---

## 8. テスト / 検証

Rust：

```bash
cargo fmt --all -- --check
cargo test --workspace
cargo build -p silverturn-ui
```

Tauri 側：

```bash
npm install
npm run build
cargo build
```

プロジェクト構成に合わせて実行可能なコマンドを報告する。

---

## 9. docs 更新

更新対象：

```text
docs/architecture.md
docs/ui_architecture_separation.md
```

追記：

- egui と Tauri の併存方針
- Tauri command/event bridge
- UI は Rust core を直接知らず bridge 経由で呼ぶ
- Base64 preview 転送を避ける契約

---

## 10. 最終報告形式

```markdown
## 実装内容

- Tauri v2 project skeleton
- Svelte + TypeScript + Vite frontend
- Rust command bridge
- TypeScript bridge layer
- AppShell placeholder

## 重要な契約

- egui 版は維持
- Rust core 共有
- UI component は invoke を直接呼ばない
- preview binary を Base64 で送らない

## テスト

- cargo fmt --all -- --check: pass/fail
- cargo test --workspace: pass/fail
- cargo build -p silverturn-ui: pass/fail
- npm run build: pass/fail/not run
- tauri build/dev check: pass/fail/not run

## 次に進めるべき Slice

Tauri AppShell に image list / preview / edit slider / PreviewReady event を接続する。
```

---

## GitHub push 用

Title:

```text
feat: add Tauri frontend foundation
```

Description:

```text
既存egui版を維持したまま、Tauri v2 + Svelte + TypeScript + Viteの最小フロントエンド基盤を追加した。Rust command/event bridgeとTypeScript bridge層を用意し、今後のWeb UI移行に向けた土台を整備した。
```

---

# Slice 13：Tauri AppShell・Svelte UI・PreviewReady event

## 目的

Slice 12 で Tauri v2 の最小基盤と Rust bridge が入った。

Slice 13 では、Tauri Web UI で実際に画像一覧を読み込み、画像選択、preview 表示、編集スライダー1個、PreviewReady event の受信までを接続する。

目的は、Tauri UI が Rust core の状態と preview pipeline を安全に扱えることを検証すること。

---

## 今回の到達点

1. Tauri UI で画像一覧を表示する
2. 画像を選択できる
3. selected `ImageId` を store で管理する
4. Rust に preview request を送る
5. `preview://ready` event を受信する
6. 古い preview event を破棄する
7. preview URL を中央に表示する
8. 編集スライダー1個を Rust command に接続する
9. edit revision が変わると preview を再要求する
10. CSS tokens で最小ダーク UI を作る

---

## 重要な制約

### やること

- UI は ImageId を主キーにする
- path string を主キーにしない
- UI component から invoke を直接呼ばない
- bridge/service 層経由にする
- PreviewReady event は revision / size / imageId を検証してから採用する
- Base64 で preview を送らない

### やらないこと

- retouch overlay はまだ実装しない
- export UI はまだ実装しない
- thumbnail virtualization は Slice 14 に回す
- 既存 egui 版を削除しない

---

## 1. Store 設計

Svelte store を追加する。

候補：

```text
src/stores/images.ts
src/stores/preview.ts
src/stores/edit.ts
src/stores/ui.ts
```

管理する状態：

```ts
images: ImageRecord[]
selectedImageId: ImageId | null
currentPreviewUrl: string | null
currentEditRevision: number
pendingPreview: PreviewRequest | null
previewStatus: "idle" | "loading" | "ready" | "error"
```

---

## 2. bridge 呼び出し

UI component は service を呼ぶ。

```ts
// services/imageService.ts
export async function loadImages(): Promise<void>;
export async function selectImage(imageId: ImageId): Promise<void>;
export async function requestCurrentPreview(): Promise<void>;
```

service が bridge を呼ぶ。

---

## 3. PreviewReady event handling

イベント受信時に以下を確認する。

```text
- event.imageId === selectedImageId
- event.editRevision === currentEditRevision
- event.previewSize === requestedPreviewSize
```

一致しない場合は破棄する。

採用する場合：

```text
currentPreviewUrl = event.url
previewStatus = ready
```

---

## 4. 編集スライダー1個

仮で exposure または retouch opacity ではない基本編集値を1つ接続する。  
既存 core に安全な編集値がなければ dummy command でもよい。

推奨：

```text
Exposure slider
```

仕様：

- UI ローカル値を即時更新
- Rust へ command を送る
- Rust 側で edit revision を更新
- preview を再要求
- 高頻度更新は簡易 debounce する

---

## 5. UI layout

最小構成：

```text
AppShell
  TopBar
  LeftSidebar: image list
  CenterPreview: preview image
  RightEditPanel: slider
  Filmstrip: selected image name placeholder
```

CSS tokens：

```css
:root {
  --color-bg: #...
  --color-panel: #...
  --color-border: #...
  --space-1: 4px;
  --space-2: 8px;
  --font-size-sm: 12px;
}
```

派手なアニメーションは不要。

---

## 6. テスト

TypeScript：

```text
preview event for stale image is ignored
preview event for stale revision is ignored
matching preview event updates url
selected image uses ImageId not path
```

Rust：

```text
request_preview_returns_revision
set_edit_param_increments_revision
```

---

## 7. docs 更新

更新対象：

```text
docs/ui_architecture_separation.md
docs/architecture.md
```

追記：

- Tauri AppShell が image list / preview / edit slider に接続されたこと
- stale PreviewReady event を破棄する契約
- UI state と Rust state の境界

---

## 8. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test --workspace
cargo build -p silverturn-ui
npm run build
```

Tauri project 内で可能なら：

```bash
npm run tauri dev
```

---

## 9. 最終報告形式

```markdown
## 実装内容

- Tauri image list
- selected ImageId store
- preview request
- PreviewReady event handling
- stale event rejection
- edit slider command
- minimal dark AppShell

## テスト

- cargo fmt --all -- --check: pass/fail
- cargo test --workspace: pass/fail
- npm run build: pass/fail
- tauri dev/build: pass/fail/not run

## 次に進めるべき Slice

Tauri thumbnail grid / filmstrip virtualization を実装する。
```

---

## GitHub push 用

Title:

```text
feat: connect Tauri app shell to image preview pipeline
```

Description:

```text
Tauri Web UIで画像一覧、ImageId選択、preview request、PreviewReady event受信、stale event rejection、最小編集スライダーを接続した。UI componentはbridge/service層経由でRust coreと通信する。
```

---

# Slice 14：Tauri サムネイルグリッド・フィルムストリップ・仮想スクロール

## 目的

Slice 13 で、Tauri UI から画像一覧・選択・preview 表示が可能になった。

Slice 14 では、写真編集ソフトとして必須のサムネイル一覧とフィルムストリップを実装する。大量画像でも UI が破綻しないように、仮想スクロール・サムネイルキャッシュ・キーボード選択を導入する。

---

## 今回の到達点

1. Tauri UI に ThumbnailGrid を追加する
2. Filmstrip を実装する
3. thumbnail request command を追加する
4. thumbnail ready event を受信する
5. stale thumbnail event を破棄する
6. 仮想スクロールを導入する
7. キーボード左右/上下移動で画像選択できる
8. selected image と grid/filmstrip が同期する
9. docs を更新する

---

## 重要な制約

### やること

- ImageId を主キーにする
- path string を key にしない
- 大量 thumbnail を一度に DOM へ出さない
- Base64 thumbnail 転送を避ける
- local resource URL / cached file URL を使う
- stale event rejection を入れる

### やらないこと

- 補修 overlay はまだ実装しない
- export UI はまだ実装しない
- GPU texture sharing は実装しない

---

## 1. Rust commands/events

追加 command：

```rust
request_thumbnail(image_id: u64) -> Result<ThumbnailRequestDto, AppErrorDto>
request_thumbnails(image_ids: Vec<u64>) -> Result<(), AppErrorDto>
```

event：

```text
thumbnail://ready
thumbnail://failed
```

payload：

```ts
type ThumbnailReadyEvent = {
  imageId: ImageId;
  editRevision: number;
  url: string;
};
```

---

## 2. Thumbnail store

```ts
type ThumbnailState = {
  status: "idle" | "loading" | "ready" | "error";
  url?: string;
  editRevision?: number;
};
```

store：

```ts
thumbnails: Map<ImageId, ThumbnailState>
visibleImageIds: ImageId[]
```

---

## 3. 仮想スクロール

実装方針：

- まず自前の簡易仮想スクロールでよい
- visible range + overscan を計算
- visible range の thumbnails だけ request する
- DOM node 数を制限する

必要 state：

```ts
scrollTop
containerHeight
itemHeight
columns
overscan
visibleStart
visibleEnd
```

---

## 4. Filmstrip

下部 Filmstrip は横方向リスト。

仕様：

- selected image を中央寄せまたは見える範囲へ scroll
- 左右キーで選択移動
- thumbnail URL を共有 store から使う
- クリックで選択

---

## 5. キーボード操作

実装：

```text
ArrowLeft / ArrowRight: 前後画像
ArrowUp / ArrowDown: grid 上下移動
Home / End: 先頭/末尾
```

入力欄フォーカス中はショートカットを無効にする。

---

## 6. stale event rejection

thumbnail ready event でも以下を確認する。

```text
- imageId が存在する
- editRevision が現在の thumbnail 要求 revision と一致する
```

一致しないものは破棄する。

---

## 7. テスト

TypeScript helper：

```text
virtual_range_limits_rendered_items
overscan_includes_extra_items
thumbnail_event_updates_matching_image
stale_thumbnail_event_is_ignored
keyboard_right_selects_next_image
keyboard_left_selects_previous_image
```

---

## 8. docs 更新

更新対象：

```text
docs/ui_architecture_separation.md
docs/architecture.md
```

追記：

- thumbnail cache と ImageId
- virtual scroll
- thumbnail event stale rejection
- keyboard selection

---

## 9. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test --workspace
npm run build
```

可能なら：

```bash
npm test
npm run tauri dev
```

---

## 10. 最終報告形式

```markdown
## 実装内容

- ThumbnailGrid
- Filmstrip
- thumbnail request/event
- thumbnail store
- virtual scroll
- keyboard navigation

## 性能契約

- ImageId key
- Base64転送なし
- visible thumbnails のみ request
- stale event rejection

## テスト

- ...

## 次に進めるべき Slice

Tauri retouch overlay MVP を実装する。
```

---

## GitHub push 用

Title:

```text
feat: add Tauri thumbnail grid and filmstrip
```

Description:

```text
Tauri UIにThumbnailGridとFilmstripを追加し、ImageIdベースのthumbnail request/event、仮想スクロール、キーボード選択を実装した。thumbnail URLはstoreで管理し、stale eventを破棄する。
```

---

# Slice 15：Tauri 補修オーバーレイ・ブラシ入力 MVP

## 目的

Slice 14 までで Tauri UI の画像一覧・preview・thumbnail が機能する。

Slice 15 では、Tauri Web UI 上で retouch overlay とブラシ入力を実装し、既存 Rust core の clone/heal operations を Tauri から作成・選択・削除できるようにする。

目的は egui 版の補修 UI を完全再現することではなく、Tauri で補修操作を成立させるための最小入力・overlay・bridge を作ること。

---

## 今回の到達点

1. CenterPreview 上に overlay layer を追加する
2. CSS/SVG/Canvas のいずれかで brush cursor を表示する
3. source marker を表示する
4. target marker / operation ring を表示する
5. pointer 座標を image-space に変換する
6. CloneOperation を Tauri command で作成できる
7. RetouchOperation を取得して overlay 表示できる
8. operation をクリック選択できる
9. 選択 operation を削除できる
10. preview ready event と retouch state が同期する

---

## 重要な制約

### やること

- UI は ImageId を主キーにする
- operation id を主キーにする
- path string を key にしない
- UI は画像処理をしない
- overlay は UI 表示専用
- export に overlay を含めない
- Rust core が真実の retouch state を持つ
- TypeScript 側は表示用 copy と一時 input state だけを持つ

### やらないこと

- Tauri で continuous stroke 完全再現は必須にしない
- heal の全編集機能再現は必須にしない
- GPU texture sharing は実装しない
- Base64 preview 転送はしない

---

## 1. Preview transform

TypeScript 側に preview transform helper を作る。

```ts
type PreviewTransform = {
  containerRect: DOMRect;
  imageRect: DOMRect;
  naturalWidth: number;
  naturalHeight: number;
};

function screenToImagePoint(...): ImagePoint | null;
function imageToScreenPoint(...): ScreenPoint;
function imageRadiusToScreenRadius(...): number;
```

仕様：

- object-fit: contain の余白を考慮する
- preview 外 pointer は null
- resize 時に transform を更新する

---

## 2. Rust commands

追加 command：

```rust
set_retouch_tool(tool: String)
set_clone_source(image_id: u64, point: ImagePointDto)
add_clone_operation(image_id: u64, request: AddCloneOperationDto)
list_retouch_operations(image_id: u64)
select_retouch_operation(image_id: u64, operation_id: u64)
delete_retouch_operation(image_id: u64, operation_id: u64)
```

必要なら heal も同様に追加する。

---

## 3. TypeScript retouch store

```ts
type RetouchTool = "clone" | "heal";

type RetouchOperation = {
  id: number;
  kind: "clone" | "heal";
  source: ImagePoint;
  target: ImagePoint;
  radius: number;
  feather: number;
  opacity: number;
  enabled: boolean;
};
```

store：

```ts
currentTool
brushSettings
cloneSource
retouchOperationsByImageId
selectedRetouchTarget
hoveredRetouchTarget
```

---

## 4. Overlay rendering

最初は SVG overlay 推奨。  
理由：circle / line / hit target が扱いやすい。

表示：

- brush cursor
- source marker
- target rings
- source-target guide line
- selected highlight
- disabled operation 表示

---

## 5. pointer input

MVP：

```text
Alt/Option + click: source 指定
通常 click: CloneOperation 作成
operation ring click: operation 選択
Delete key: selected operation 削除
```

continuous stroke は次段階でもよい。  
実装できるなら Slice 5 と同じ spacing で Tauri 側から stroke command を送る。

---

## 6. preview 更新

operation 作成・削除後：

```text
1. Rust command 実行
2. Rust 側で edit revision increment
3. preview request
4. PreviewReady event を待つ
5. stale event は破棄
6. retouch operations 再取得または event で更新
```

---

## 7. テスト

TypeScript helper：

```text
screen_to_image_returns_null_outside_image_rect
screen_to_image_accounts_for_letterbox
image_to_screen_roundtrips
stale_preview_after_retouch_is_ignored
retouch_operation_click_selects_operation
```

Rust：

```text
tauri_add_clone_operation_increments_revision
tauri_delete_clone_operation_increments_revision
tauri_list_retouch_operations_returns_current_image_only
```

---

## 8. docs 更新

更新対象：

```text
docs/ui_architecture_separation.md
docs/architecture.md
```

追記：

- Tauri overlay は UI 専用
- Rust core が retouch state の真実を持つ
- TS は表示用 copy のみ
- preview transform の座標契約

---

## 9. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test --workspace
npm run build
```

可能なら：

```bash
npm test
npm run tauri dev
```

---

## 10. 最終報告形式

```markdown
## 実装内容

- Tauri preview overlay
- preview transform helper
- clone source marker
- retouch operation overlay
- add/delete/select clone operation commands
- retouch store
- preview refresh integration

## 契約

- Rust core が retouch state の真実
- TS は表示用 copy
- overlay は export に含めない
- path string key 禁止

## テスト

- ...

## 次に進めるべき Slice

Tauri export queue / progress event / error handling を実装する。
```

---

## GitHub push 用

Title:

```text
feat: add Tauri retouch overlay MVP
```

Description:

```text
Tauri UIのCenterPreviewにretouch overlayを追加し、ImageIdベースでclone source指定、CloneOperation作成、operation選択・削除をRust bridge経由で実行できるようにした。overlayはUI表示専用で、Rust coreがretouch stateの真実を保持する。
```

---

# Slice 16：Tauri 書き出しキュー・進捗イベント・エラー処理

## 目的

Slice 15 までで Tauri UI から preview / retouch 操作ができる。

Slice 16 では、Tauri UI に書き出しキューを追加し、Rust export pipeline の進捗・完了・失敗を event で受け取れるようにする。

目的は、商用写真編集ソフトに必要な「複数画像の非同期書き出し」「進捗表示」「キャンセル」「エラー通知」の基盤を作ること。

---

## 今回の到達点

1. export command を追加する
2. export queue state を Rust 側に追加または接続する
3. Tauri UI に ExportPanel を追加する
4. export progress event を受信する
5. export complete / failed event を受信する
6. export cancel を実装する
7. AppError 型を整理する
8. Toast / Notification を追加する
9. docs を更新する

---

## 重要な制約

### やること

- export は Rust 側で実行する
- UI は export job を所有しない
- UI は progress 表示と user command のみ担当する
- export は recipe / retouch operations を反映する
- overlay は export に含めない
- エラーは code/message/detail に正規化する

### やらないこと

- UI 側で画像処理しない
- Base64 で書き出し画像を返さない
- export job を UI state だけで完結させない
- 複雑なプリセット管理は Slice 17 以降に回す

---

## 1. Rust DTO

```rust
pub struct ExportRequestDto {
    pub image_ids: Vec<u64>,
    pub output_dir: String,
    pub format: String,
    pub quality: Option<u8>,
    pub resize: Option<ResizeDto>,
}

pub struct ExportJobDto {
    pub job_id: u64,
    pub total: usize,
}
```

---

## 2. commands

```rust
#[tauri::command]
async fn start_export(request: ExportRequestDto) -> Result<ExportJobDto, AppErrorDto>;

#[tauri::command]
async fn cancel_export(job_id: u64) -> Result<(), AppErrorDto>;

#[tauri::command]
async fn list_export_jobs() -> Result<Vec<ExportJobStateDto>, AppErrorDto>;
```

---

## 3. events

```text
export://started
export://progress
export://completed
export://failed
export://cancelled
app://error
```

payload：

```ts
type ExportProgressEvent = {
  jobId: number;
  completed: number;
  total: number;
  currentImageId?: ImageId;
  message?: string;
};
```

---

## 4. UI ExportPanel

表示：

- output dir
- format
- quality
- selected images / all images
- start button
- cancel button
- progress bar
- current file
- error message

最初は最小でよい。

---

## 5. Error handling

共通 AppError：

```ts
type AppError = {
  code: string;
  message: string;
  detail?: string;
};
```

Rust 側も同等 DTO を返す。

注意：

- panic で落とさない
- user-facing message と debug detail を分ける
- file permission / missing file / export failed を区別する

---

## 6. Toast / Notification

Tauri UI に通知ストアを追加する。

```ts
type Notification = {
  id: string;
  level: "info" | "success" | "warning" | "error";
  message: string;
  detail?: string;
};
```

---

## 7. テスト

Rust：

```text
start_export_creates_job
cancel_export_marks_job_cancelled
export_progress_event_contains_job_id
export_uses_current_edit_recipe
export_does_not_include_overlay
export_error_returns_app_error
```

TypeScript：

```text
export_progress_updates_store
export_failed_shows_notification
cancel_export_calls_bridge
```

---

## 8. docs 更新

更新対象：

```text
docs/architecture.md
docs/ui_architecture_separation.md
```

追記：

- export queue
- progress event
- cancellation
- AppError DTO
- UI は export job の真実を持たない

---

## 9. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test --workspace
npm run build
```

可能なら：

```bash
npm test
npm run tauri dev
```

---

## 10. 最終報告形式

```markdown
## 実装内容

- Export command
- export queue state
- progress events
- cancel command
- ExportPanel
- notification store
- AppError DTO

## 契約

- export は Rust 側で実行
- UI は progress 表示のみ
- recipe/retouch operations を反映
- overlay は export に含めない

## テスト

- ...

## 次に進めるべき Slice

プロジェクト/セッション保存と非破壊レシピ永続化を実装する。
```

---

## GitHub push 用

Title:

```text
feat: add Tauri export queue and progress events
```

Description:

```text
Tauri UIからRust export pipelineを開始・キャンセルできる書き出しキューを追加した。export progress/completed/failed/cancelled events、ExportPanel、通知ストア、AppError DTOを導入し、非破壊recipeを反映した書き出しをUIから管理できるようにした。
```

---

# Slice 17：プロジェクト/セッション保存・非破壊レシピ永続化

## 目的

ここまでで、ImageId、retouch operations、preview、Tauri UI、export まで整ってきた。

Slice 17 では、非破壊編集状態を保存・復元できるプロジェクト/セッション永続化を実装する。

目的は、アプリを閉じても画像一覧・編集パラメータ・retouch operations・export 設定を失わないこと。  
この段階でバージョン付き保存形式を導入し、将来の schema migration に備える。

---

## 今回の到達点

1. project/session file format を定義する
2. schema version を持たせる
3. 画像一覧を保存する
4. EditRecipe を保存する
5. CloneOperation / HealOperation を保存する
6. enabled / order / stroke 情報を保存する
7. export settings を保存する
8. project load を実装する
9. missing file を安全に扱う
10. Tauri commands を追加する
11. docs を更新する

---

## 重要な制約

### やること

- 保存形式に version を入れる
- 永続化 DTO と runtime state を分ける
- load 時に path missing で panic しない
- ImageId の扱いを明確にする
- recipe の互換性を意識する
- 操作は非破壊状態として保存する

### やらないこと

- 独自バイナリ形式は不要
- クラウド同期は不要
- 自動バックアップは最小限でよい
- 画像ファイル本体を project file に埋め込まない

---

## 1. 保存形式

JSON または TOML を推奨。  
まずは JSON でよい。

例：

```json
{
  "schemaVersion": 1,
  "images": [],
  "recipes": {},
  "exportSettings": {},
  "createdAt": "...",
  "updatedAt": "..."
}
```

Rust DTO：

```rust
pub struct ProjectFileV1 {
    pub schema_version: u32,
    pub images: Vec<ProjectImageRecordV1>,
    pub recipes: HashMap<String, ProjectEditRecipeV1>,
    pub export_settings: Option<ProjectExportSettingsV1>,
}
```

注意：

- JSON key に `ImageId` を使う場合は string 化する
- path は保存するが主キーとして過信しない
- 永続 ImageId を session ImageId と同一視するか docs に明記する

---

## 2. ImageId 永続化方針

選択肢：

### 案A：ProjectImageId を導入

```rust
pub struct ProjectImageId(String);
```

project 内で永続。runtime では `ImageId` に map する。

### 案B：ImageId をそのまま保存

単純だが、session 再構築時に ID 衝突や再発行ルールが曖昧になる。

推奨は案A。  
ただし影響が大きい場合、Slice 17 では案Bでもよいが docs に制限を書く。

---

## 3. commands

Tauri commands：

```rust
save_project(path: String) -> Result<(), AppErrorDto>
load_project(path: String) -> Result<ProjectLoadResultDto, AppErrorDto>
new_project() -> Result<(), AppErrorDto>
```

必要なら egui 版にも同等機能を接続する。

---

## 4. missing file handling

load 時に画像ファイルが存在しない場合：

- project load 自体は失敗させない
- image record に missing flag を付ける
- UI で missing 表示にする
- preview request 時は AppError を返す

---

## 5. schema migration

最低限：

```rust
match schema_version {
    1 => load_v1(...),
    other => Err(AppError::unsupported_project_version(other)),
}
```

将来 migration 可能な形にする。

---

## 6. dirty state

project に未保存変更があるか管理する。

```text
is_dirty: bool
last_saved_path: Option<PathBuf>
```

編集操作・retouch 操作・export setting 変更で dirty にする。  
save 成功で false にする。

---

## 7. テスト

```text
save_project_includes_schema_version
save_project_includes_images
save_project_includes_clone_operations
save_project_includes_heal_operations
load_project_restores_recipes
load_project_handles_missing_images
load_unknown_schema_version_returns_error
save_then_load_roundtrip_preserves_retouch_operations
```

---

## 8. docs 更新

更新対象：

```text
docs/architecture.md
docs/ui_architecture_separation.md
```

追記：

- project file format
- schema version
- ProjectImageId / ImageId mapping
- missing file handling
- dirty state
- migration 方針

---

## 9. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test -p silverturn-core project --lib
cargo test --workspace
npm run build
```

---

## 10. 最終報告形式

```markdown
## 実装内容

- ProjectFileV1
- schema version
- save_project/load_project commands
- recipe/retouch operation persistence
- missing file handling
- dirty state

## 永続化契約

- 画像本体は埋め込まない
- 非破壊recipeを保存
- schema versionあり
- missing fileでpanicしない

## テスト

- ...

## 次に進めるべき Slice

品質保証・性能計測・リリース前ハードニングを行う。
```

---

## GitHub push 用

Title:

```text
feat: add project persistence for non-destructive edits
```

Description:

```text
非破壊編集状態を保存・復元するProjectFileV1を追加した。画像一覧、EditRecipe、Clone/Heal operations、export settingsをschema version付きで永続化し、missing fileやunknown schema versionを安全に扱う。
```

---

# Slice 18：品質保証・性能計測・リリース前ハードニング

## 目的

Slice 17 までで、補修、preview、Tauri UI、export、project persistence の主要導線が揃った。

Slice 18 では、新機能追加ではなく、品質保証・性能計測・エラー処理・メモリ使用量・回帰テストを固める。

目的は「動く試作」から「壊れにくい編集ソフト」へ近づけること。  
ここで未整理の panic、unwrap、古い preview 表示、export 差異、project load 失敗を潰す。

---

## 今回の到達点

1. manual benchmark を体系化する
2. preview 性能計測を追加する
3. retouch operations 大量時の性能を測る
4. export と preview の差異をテストする
5. panic / unwrap を削減する
6. AppError を整理する
7. logging を整える
8. memory leak の疑いを確認する
9. CI で実行可能な test set を整理する
10. docs を更新する

---

## 重要な制約

### やること

- 新機能を増やしすぎない
- 既存挙動を壊さない
- 失敗時は panic より AppError を返す
- benchmark は再現可能な形にする
- 重いテストと通常テストを分ける

### やらないこと

- 大規模 UI 改修はしない
- 新しい画像処理アルゴリズムは追加しない
- GPU 化はしない
- パッケージ署名など OS 別配布までは必須にしない

---

## 1. manual benchmark 整理

`docs/manual_benchmarks.md` を構造化する。

項目：

```text
- 起動
- 画像読み込み
- thumbnail scroll
- preview switch
- edit slider
- clone single stamp
- clone continuous stroke
- heal operation
- retouch list enabled/reorder
- undo/redo
- export
- project save/load
```

各項目に以下を書く。

```text
- 手順
- 期待結果
- 計測値
- 許容目安
- 備考
```

---

## 2. benchmark helper

可能なら Rust 側に軽量 benchmark / timing log を追加する。

対象：

- thumbnail generation
- fit preview generation
- full export
- retouch operation apply
- project save/load

本格的な criterion 導入は任意。  
まずは test / debug log でよい。

---

## 3. preview/export consistency

同じ recipe に対して、preview path と export path が大きく乖離しないことをテストする。

候補：

```text
clone_operation_preview_and_export_are_consistent
heal_operation_preview_and_export_are_consistent
disabled_operation_skipped_in_preview_and_export
operation_order_affects_preview_and_export_same_way
```

完全一致が難しい場合は、同じ低解像度条件で比較する。

---

## 4. panic / unwrap audit

以下を検索する。

```text
unwrap()
expect(
panic!
todo!
unimplemented!
```

方針：

- user input / file IO / image decode / export / project load 周辺の unwrap を優先して除去
- test 内 unwrap は許容
- 本当に invariant ならコメントで理由を書く

---

## 5. AppError 整理

AppError code を整理する。

候補：

```text
image_not_found
image_decode_failed
preview_failed
export_failed
export_cancelled
project_load_failed
project_save_failed
unsupported_project_version
invalid_operation
invalid_image_id
io_error
```

Tauri DTO でも同じ code を返す。

---

## 6. logging

既存 logging があれば整理する。  
なければ最小限を追加する。

対象：

- image load
- preview request / accept / reject stale
- export start / progress / complete / failed
- project save/load
- AppError

注意：

- 個人情報やフルパスをログに出しすぎない
- debug detail と user message を分ける

---

## 7. memory / cache 確認

確認項目：

- 画像切り替えで preview texture が増え続けないか
- thumbnail cache が無制限に増えないか
- old preview job result が残り続けないか
- Tauri object URL を使う場合、不要 URL を revoke しているか

必要なら cache limit を導入する。

---

## 8. CI 向け test set

docs に推奨コマンドをまとめる。

通常：

```bash
cargo fmt --all -- --check
cargo test --workspace
npm run build
```

重い確認：

```bash
cargo test --workspace -- --ignored
cargo clippy --workspace --all-targets -- -D warnings
```

clippy は既存警告がある場合、今回増やさない方針にする。

---

## 9. docs 更新

更新対象：

```text
docs/architecture.md
docs/manual_benchmarks.md
docs/ui_architecture_separation.md
```

追記：

- quality gate
- benchmark procedure
- AppError codes
- stale preview rejection contract
- preview/export consistency
- known limitations

---

## 10. 検証コマンド

```bash
cargo fmt --all -- --check
cargo test --workspace
cargo build -p silverturn-ui
npm run build
```

可能なら：

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace -- --ignored
npm test
```

---

## 11. 最終報告形式

```markdown
## 実装内容

- manual benchmark 整理
- preview/export consistency tests
- panic/unwrap audit
- AppError code 整理
- logging 整理
- cache/memory 確認
- CI command 整理

## 品質ゲート

- fmt
- test
- build
- npm build
- optional clippy

## 修正したリスク

- ...

## 残っている制限

- ...

## 次の候補

この後は、配布パッケージ、OS別ショートカット、カラーマネジメント強化、GPU preview高速化のいずれかを別ロードマップで切る。
```

---

## GitHub push 用

Title:

```text
chore: harden preview export and project workflows
```

Description:

```text
主要導線の品質保証として、manual benchmarks、preview/export consistency、AppError整理、panic/unwrap audit、logging、cache/memory確認、CI向け検証コマンドを整備した。新機能追加よりも既存機能の安定性を優先したハードニングを行った。
```
