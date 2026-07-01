# SilverTurn UI Architecture Separation Plan

作成日: 2026-06-13

この文書は、現行の Rust + egui UI をすぐ廃止するための計画ではなく、画像処理・編集状態・プレビュー生成・書き出しを UI 層から切り離し、将来の Tauri + Web UI へ移行できる状態にするための技術メモです。

## 0. Tauri Product UI Direction

2026-06-18 の Tauri UI スライスから、製品 UI はユーザー提供の `UI例.png` /
`無題.svg` を視覚基準にした Apple-style shell を目指す。

基本構成:

- 上部: pill 型のアプリメニュー、中央の zoom control、必要最小限の実行ボタン
- 左: `取り込む` と source file / thumbnail list
- 中央: 大きな写真 preview canvas
- 下: `プレビュー一覧` と filmstrip
- 右上: `反転/編集`
- 右下: `詳細` と project/export controls

実装上の制約:

- この見た目変更で画像処理・preview/export replay・RAW decode の責務を UI に戻さない。
- UI は引き続き bridge command と store 更新だけを行う。
- 視覚上は大きな rounded panel を使うが、内部状態は `ImageId` / edit recipe /
  preview event generation を正とする。
- まず layout/theme を合わせ、細かい interaction polish は後続スライスで行う。

## 1. 結論

現行コードはすでに `silverturn-app` の `ProcessingBackend` と `silverturn-core` の `RenderEngine` を中心にした backend-owned architecture へ寄っている。これは維持する。

ただし、`silverturn-ui` はまだ以下を直接所有している。

- `source_image: Option<Arc<ImageBuffer>>`
- `processed_image: Option<Arc<ImageBuffer>>`
- `source_texture: Option<TextureHandle>`
- `processed_texture: Option<TextureHandle>`
- `source_thumbnail_textures`
- `processed_thumbnail_textures`
- `processed_preview_cache`
- `controls`, `per_image_controls`, crop/base/region selection state
- Undo stack

そのため、Tauri + Svelte/React UI へ移行する前に、UI が持つべきものを「表示状態と操作状態」に限定し、画像本体・キャッシュ・履歴・ジョブ進行は backend の application model へ寄せる必要がある。

## 2. 現在の責務分担

### 2.1 すでに良い分離ができている部分

| 領域 | 現在の場所 | 評価 |
|---|---|---|
| RAW/TIFF/raster decode | `silverturn-io` | UI からは直接読まない方向になっている |
| preview/export render math | `silverturn-core/src/render` | egui 非依存で再利用しやすい |
| preview/export worker | `silverturn-app/src/backend.rs` | Tauri command backend として流用可能 |
| backend command/event | `BackendCommand`, `BackendEvent` | Web UI の IPC API 原型になる |
| source/processed thumbnail 分離 | `silverturn-ui/src/app/state.rs` | 最近の安定化で改善済み |
| processed cache identity | `ProcessedPreviewCacheIdentity` | path-only reuse 問題は改善済み |
| Undo snapshot | `UndoSnapshot` | Texture/ImageBuffer を保存しない設計に改善済み |
| stale result guard | request id / content id | 古い backend result の上書き防止が入っている |

### 2.2 まだ UI に残っている処理責務

| 領域 | 代表箇所 | 問題 |
|---|---|---|
| display image / texture 所有 | `SilverTurnUi::source_image`, `processed_image`, `TextureHandle` | Tauri UI では使えない egui 固有 surface |
| processed preview cache | `SilverTurnUi::processed_preview_cache` | 本来は backend/application model が持つべき |
| thumbnail texture cache | `source_thumbnail_textures`, `processed_thumbnail_textures` | Web UI では blob URL / file URL / shared cache API に置換が必要 |
| edit state | `controls`, `per_image_controls` | UI state と editing model が同じ struct に混ざっている |
| command history | `undo_stack` | 現状は改善済みだが、backend-owned history へ移す余地がある |
| render request construction | `request_load_path`, `request_render_current`, `request_*_invert` | UI が recipe/roll_profile/preview_spec を直接組み立てている |
| import/session state | `loaded_files`, `input_path`, `current_index`, `loaded_content_id` | image_store/session_store として分離すべき |

## 3. バグ症状と状態不整合の対応

### 3.1 「写真を押さないと表示されない」

主因は UI polling/repaint と backend result polling の途切れ。Slice 1 で `request_continuation_repaint()` により改善済み。

Tauri 移行後は egui の repaint に依存せず、backend event を push 型で UI に流す。Web UI は store 更新で再描画されるので、この問題は application model 側で event delivery を保証する設計にする。

### 3.2 「一部だけ反転サムネイルになる」

以前は source thumbnail と processed thumbnail が同じ map に入り、片方が片方を上書きしていた。Slice 3 で `source_thumbnail_textures` と `processed_thumbnail_textures` に分離済み。

今後はさらに thumbnail 自体を UI texture ではなく、以下のような backend-owned record として持つ。

```text
ThumbnailRecord {
  image_id,
  variant: Source | Processed,
  cache_identity,
  resolution,
  pixel_format,
  uri_or_blob_id,
  generation,
}
```

### 3.3 「Undo 後に古い表示が残る」

以前は per-image edit state と current controls のズレ、path-only processed cache reuse、クリック待ち repaint が原因になり得た。Slice 1, 2, 4 で大半は改善済み。

今後の最終形では Undo は `command_history` が editing state を戻し、その結果として `preview_cache` が invalidate される。Undo が画像や texture を直接復元してはいけない。

### 3.4 「複数画像で編集状態とキャッシュが混線する」

現行では `processed_preview_cache` に identity check が入っているが、cache 自体は UI が持つ。Tauri 対応では backend へ移し、UI は `image_id + preview_variant + cache_identity` だけを参照する。

## 4. 目標アーキテクチャ

```mermaid
flowchart LR
    UI["egui / Tauri UI"] --> Commands["UI Command API"]
    Commands --> Controller["App Controller"]
    Controller --> ImageStore["image_store"]
    Controller --> EditGraph["edit_graph"]
    Controller --> History["command_history"]
    Controller --> PreviewCache["preview_cache"]
    Controller --> RenderPipeline["render_pipeline"]
    Controller --> ExportPipeline["export_pipeline"]
    RenderPipeline --> Core["silverturn-core"]
    ExportPipeline --> Core
    Core --> IO["silverturn-io"]
    Controller --> Events["UI Event Stream"]
    Events --> UI
```

UI は画像処理を呼ばず、以下だけを行う。

- 操作を command として送る
- backend event を受けて store を更新する
- 表示に必要な preview URI / texture payload / progress を描画する
- crop/base/WB picker の座標など、ユーザー入力を command に変換する

## 5. 分離モジュール案

### 5.1 `image_store`

責務:

- 読み込み対象ファイル一覧
- `ImageId`
- path / revision / metadata / format
- selected image
- source/processed readiness
- source thumbnail / source preview の状態

Tauri 対応のため、path を直接 UI ロジックの主キーにしない。UI には `ImageId` を渡し、path は必要な場面だけ表示する。

### 5.2 `edit_graph`

責務:

- per-image edit recipe
- roll profile
- film base ROI
- image region
- inversion mode
- crop/rotate/flip
- manual clone operations (`CloneOperation`)
- edit parameter hash

UI は slider 値を command として送るだけにする。

例:

```text
SetEditParameter {
  image_id,
  parameter: ExposureEv,
  value,
  request_id,
}
```

Manual clone-brush edits follow the same rule. The UI may collect preview-space clicks, but the
application model stores them as normalized `CloneOperation` commands attached to the selected image's
recipe. The UI must not bake clone pixels into source previews, processed preview cache entries, or
Undo snapshots. Preview and export should replay the same operation list through the render pipeline.
Clone overlays are display-only projections of those commands: brush cursor, source/target markers,
hit-test affordances, and selected-operation detail are UI state derived from the edit graph, not a
separate pixel-editing layer.
Selected-operation adjustment follows the same command model. Inspector sliders and preview handle
drags replace the matching `CloneOperation` by id, then request preview regeneration; they do not
mutate preview pixels in place.
Continuous clone strokes follow the same non-destructive contract. A drag creates several
`CloneOperation` commands that share `CloneStrokeId` metadata and preserve the source-target offset;
the UI overlay may visualize the active stroke, but preview/export correctness comes from replaying
the operation list, not from any overlay pixels.
Stroke-level selection and bulk editing are still edit-graph commands. Shift+click selects a
`CloneStrokeId`, and stroke delete or radius/feather/opacity edits update the matching
`CloneOperation` entries only. The UI may show group highlights and mixed-value labels, but it must
not maintain a separate stroke pixel layer.
The retouch abstraction boundary keeps UI commands separate from pixels. `RetouchTool` is the
tool-family selector, `RetouchOperation` is the future common operation wrapper, and `HealOperation`
is now a lightweight source-based blend command. Current production state still uses explicit
`clone_operations` and `heal_operations` lists in `EditRecipe`; preview and export replay those
lists through the same render stage, while egui and future Tauri UI code can migrate naming and
selection state toward retouch-generic commands.
The retouch operation list is also a UI projection of the edit graph. Selecting, toggling
`enabled`, deleting, or moving an operation changes only the non-destructive operation metadata and
then invalidates processed preview state. Disabled operations remain in the recipe for Undo/Redo and
project-state continuity, but preview/export skip them. Until clone/heal are unified into one
ordered `retouch_operations` list, ordering is per tool: clone entries can be reordered relative to
other clone entries, heal entries relative to other heal entries, and render/export still applies
clone operations before heal operations.
Slice 10 moves retouch operation ownership onto the session image model: egui stores per-image
clone/heal maps by `ImageId`, while `PathBuf` remains only the file location used for decode/export.
This is the bridge contract expected by a future Tauri UI: UI commands should identify the active
image by session id and ask the backend/model for the path only when file I/O is required.

Channel mixing correction is a future edit-graph command, not a UI-only color tweak. The requested
3x3 matrix editor and row-vector math are specified in
[`docs/channel_mixing_correction.md`](channel_mixing_correction.md). It should be added to
`EditRecipe`, recipe/cache identity, and the shared linear preview/export render stage before being
exposed in egui or Tauri UI.

Slice 18 hardening keeps the migration boundary conservative. Project-loaded missing images are
represented in the session model as missing records and remain visible for repair/relink workflows,
but the UI must not send them to preview, thumbnail, or export commands. Retouch preview/export
consistency is tested at matched dimensions, and stable `AppError` codes are treated as part of the
Tauri UI contract.

### 5.3 `command_history`

責務:

- Undo/Redo stack
- command 単位または state diff 単位の履歴
- texture / image buffer を保存しない
- Undo/Redo 後の invalidation event 発行

現在の `UndoSnapshot` は設計としては正しい方向。次は `SilverTurnUi` から `silverturn-app` 側へ移す。

### 5.4 `preview_cache`

責務:

- source thumbnail
- processed thumbnail
- source preview
- processed preview
- cache identity
- memory budget / disk cache
- stale result discard

cache key:

```text
PreviewCacheKey {
  image_id,
  source_revision,
  variant: Source | Processed,
  recipe_hash,
  roll_profile_hash,
  preview_spec_hash,
  proxy_resolution,
  color_space,
  backend_identity,
  generation,
}
```

UI は cache key を作らない。UI は `ImageId` と表示したい variant を要求するだけにする。

Current egui bridge state:

```text
PreviewCacheKey {
  image_id,
  edit_revision,
  preview_size,
}

ProcessedPreviewCacheIdentity {
  loaded_content_id,
  recipe_hash,
  roll_profile_hash,
  preview_spec_hash,
  proxy_resolution,
}
```

Slice 11 moves the processed preview cache away from path-only lookup. `PathBuf` is still used by
backend events and decode/export boundaries, but egui resolves it through `ImageStore` before using a
processed preview cache entry. Current processed preview requests also carry a `PreviewJobId` and the
expected `PreviewCacheKey`; late results for an older edit revision, image id, or preview size are
discarded before texture upload. The final Tauri direction remains backend-owned cache keys, but this
bridge prevents stale async preview results from overwriting the current view.

### 5.5 `render_pipeline`

責務:

- CPU/GPU backend selection
- D3D12/CUDA/Metal/wgpu などの backend abstraction
- preview render
- cancel token
- generation check
- GPU fallback reason

現行の `RenderEngine` と `ProcessingBackend` は流用する。Tauri 化のために event payload を「ImageBuffer そのもの」から「cache handle / encoded preview bytes / shared resource id」へ寄せる。

### 5.6 `export_pipeline`

責務:

- preview とは別の full-resolution replay
- original source reopen
- batch order
- progress
- cancel
- failed file list
- sidecar metadata

現在の `QueueExport` / `export_worker_loop` は基礎として使える。

## 6. Tauri 試作 API の最小形

最初の Tauri 試作は全機能を移植しない。必要最小限は以下。

### Commands

```text
open_folder(path) -> session_id
select_image(session_id, image_id)
set_inversion_enabled(session_id, image_id, enabled)
undo(session_id)
redo(session_id)
request_preview(session_id, image_id, variant, resolution)
cancel_job(job_id)
```

### Events

```text
SessionOpened { session_id, images }
ImageSelected { session_id, image_id }
ThumbnailReady { image_id, variant, cache_identity, preview_uri }
PreviewReady { image_id, variant, cache_identity, preview_uri }
JobProgress { job_id, stage, completed, total }
HistoryChanged { can_undo, can_redo }
PreviewInvalidated { image_id, variant, reason }
Error { scope, message }
```

### UI Store

Web UI 側の store は以下だけを持つ。

- selected image id
- visible thumbnail records
- current preview record
- edit controls draft
- progress list
- can_undo / can_redo
- UI layout state

画像処理結果の正しさは backend が持つ。

## 7. 現行 egui 版で先にやるべきスライス

### Slice A: Application model audit document

この文書。現行コード上で責務境界を固定する。

### Slice B: `ImageId` を導入する

`loaded_files: Vec<PathBuf>` をすぐ消すのではなく、まず `ImageId` と `ImageRecord` を導入して path 主キー依存を減らす。

```text
ImageRecord {
  id,
  path,
  revision,
  format,
  metadata,
}
```

2026-06-13 実装状況:

- `silverturn-app` に `ImageId`, `ImageRecord`, `ImageStore` を追加した。
- `ImageId` は UUID ではなく、読み込みセッション内の連番 newtype とする。新規依存は追加しない。
- `ImageRecord` は `path`, `source_revision`, `session_index`, file size, modified timestamp を持つ。
- `SilverTurnUi` に `image_store: ImageStore` を追加し、単体画像読込、フォルダ読込、Undo復元、ナビゲーション、source preview request 時に `loaded_files/current_index/input_path` と同期する。
- 現行 egui UI の互換性のため、`loaded_files: Vec<PathBuf>` と `current_index` はまだ残す。

このスライス後も意図的に残している `PathBuf` 主キー:

- `per_image_controls: HashMap<PathBuf, EditingControls>`
- `source_thumbnail_textures: HashMap<PathBuf, TextureHandle>`
- `processed_thumbnail_textures: HashMap<PathBuf, TextureHandle>`
- `BackendCommand` / `BackendEvent` の `path: PathBuf`
- export queue の `files: Vec<PathBuf>`
- filmstrip / left panel の表示用 `loaded_files: &[PathBuf]`

これらは次スライス以降で、`ImageId` を主キーにしながら path を file location として残す形へ移行する。

2026-06-15 Slice 11 追記:

- `processed_preview_cache` は `HashMap<PreviewCacheKey, ProcessedPreviewCacheEntry>` へ移行済み。
- `PreviewCacheKey` は `ImageId + EditRevision + PreviewSize` を持ち、path string を cache key にしない。
- `PathBuf` は backend event / decode / export の境界には残るが、processed cache lookup では `ImageStore` を通して現在セッションの `ImageId` に解決する。

### Slice C: edit state を UI struct から分離する

`controls`, `per_image_controls`, `RollProfile` 相当を `EditSessionState` に集約する。egui は `EditSessionState` を直接加工せず、操作関数を通す。

### Slice D: preview cache を backend-owned に寄せる

最初は `ProcessedPreviewCacheEntry` を UI から app layer へ移す。egui は `TextureHandle` のみを持つ。

### Slice E: thumbnail record を texture から分離する

backend は source/processed thumbnail readiness と generation を持つ。egui は描画用 texture cache としてだけ保持する。

### Slice F: command history を app layer へ移す

Undo/Redo を UI から backend-owned history にする。egui/Tauri は同じ command を呼ぶ。

### Slice G: Tauri minimal prototype

`silverturn-tauri` か `apps/silverturn-tauri` を追加し、以下だけ動かす。

- folder open
- thumbnail list
- image select
- inversion on/off
- preview
- Undo/Redo

2026-06-15 Slice 12 実装状況:

- `apps/silverturn-tauri/` を追加し、Tauri v2 + Svelte + TypeScript + Vite の最小構成を置いた。
- `crates/silverturn-tauri-bridge` を追加し、Tauri DTO と最小 session bridge を egui 非依存でテスト可能にした。
- Rust command foundation: `list_images`, `set_image_paths`, `select_image`, `request_preview`。
- Event foundation: `preview://ready` with `{ imageId, editRevision, previewSize, url }` payload。
- Web UI は `src/bridge/tauri.ts` だけが `invoke` / `listen` を呼び、AppShell や components は直接 IPC を知らない。
- Preview payload は URL/reference のみで、Base64 や巨大画像 bytes は送らない。
- この slice では Tauri UI はまだ product UI ではなく、egui production UI を壊さない bridge proof とする。

2026-06-15 Slice 13 実装状況:

- Tauri AppShell を bridge command に接続し、ファイル選択、image list 表示、image selection、
  preview request を UI から実行できるようにした。
- `preview://ready` を Web UI store に接続し、pending request の `imageId`, `editRevision`,
  `previewSize` と一致するイベントだけを current preview として採用する。古いイベントは
  status 表示だけにし、preview を上書きしない。
- `set_exposure` を最初の編集 command として追加した。値は bridge state で clamp され、対象
  image の edit revision を進めてから preview request を再発行する。
- Components は引き続き Tauri `invoke` を直接呼ばず、`src/services/imageService.ts` と
  `src/bridge/tauri.ts` を経由する。
- `src-tauri\target\debug\silverturn-tauri.exe` は dev server 用 binary なので、単体起動では
  `localhost` の `ERR_CONNECTION_REFUSED` が出ることがある。スタンドアロン確認は
  `npm run tauri build` 後の `src-tauri\target\release\silverturn-tauri.exe` を使う。

2026-06-15 Slice 14 実装状況:

- Tauri UI に `ThumbnailGrid` と `Filmstrip` を追加した。
- Rust bridge に `request_thumbnail`, `request_thumbnails`, `thumbnail://ready` を追加した。
- Thumbnail は `ImageId` を key にした store で管理し、path string を主キーにしない。
- Web UI は visible range + overscan の ImageId だけを request する簡易仮想スクロールを使う。
- Filmstrip は selected image 周辺の bounded window だけを DOM に出し、同じ thumbnail store を共有する。
- Keyboard navigation は `ArrowLeft`, `ArrowRight`, `ArrowUp`, `ArrowDown`, `Home`, `End` に対応し、
  input / textarea / contenteditable focus 中は無効化する。
- `thumbnail://ready` は image existence と edit revision が現在の loading state と一致する場合だけ
  accepted とし、古い event は preview/thumbnail を上書きしない。
- 現段階の thumbnail URL は backend-owned resource URL に置き換える前の placeholder であり、Base64
  画像 bytes は IPC に流さない。

2026-06-18 Slice 15 実装状況:

- Tauri UI に補修オーバーレイ MVP を追加した。
- Rust bridge に `set_retouch_tool`, `set_clone_source`, `add_clone_operation`,
  `list_retouch_operations`, `select_retouch_operation`, `delete_retouch_operation` を追加した。
- Retouch state は `ImageId` を key にした bridge-owned state とし、UI は command を発行して
  operation list / selected operation / clone source を表示する。
- 画像座標は 0.0〜1.0 の normalized image-space point とする。Tauri overlay はこの座標を
  screen-space に変換して source marker, target ring, brush cursor, guide line を描く。
- Alt-click で clone source を指定し、通常 click で clone target を追加する。operation ring を
  click すると選択し、Delete / Backspace または Inspector button で削除する。
- operation 追加 / 削除は対象 image の edit revision を進め、preview / thumbnail request を再発行する。
  Web UI は既存の stale event protection により、古い preview event を採用しない。
- この slice はまだ実画像 retouch compositing ではなく、Tauri UI / command / non-destructive operation
  state の土台である。実 preview/export への `CloneOperation` 適用は後続 slice の対象。

2026-06-18 Slice 16 実装状況:

- Tauri bridge に export queue DTO と command を追加した。
- Commands: `start_export`, `cancel_export`, `list_export_jobs`。
- Events: `export://started`, `export://progress`, `export://completed`, `export://failed`,
  `export://cancelled`。
- Export job state は Rust bridge が保持し、Web UI は event payload から表示用 copy を更新する。
- Tauri UI に `ExportPanel` と notification surface を追加した。UI は output dir / format / quality /
  selected-or-all scope / progress / cancel を表示するだけで、job の真実は持たない。
- `AppErrorDto` は export request / job error を `code`, `message`, `detail` の形で返す。
- 現段階の Tauri export worker は queue / progress / cancel / error の基盤実装であり、実画像の
  full-resolution render/write は今後 `silverturn-app` export pipeline に接続する。
- overlay は export event / state に含めず、retouch operations は bridge state として参照される。

2026-06-18 Slice 17 実装状況:

- Tauri bridge に schema version 付き `ProjectFileV1` を追加した。
- Commands: `save_project`, `load_project`, `new_project`。
- 保存対象は画像一覧、露光値、clone source、retouch operations、export settings。
- 画像本体は project JSON に埋め込まない。path は file location として保存し、runtime の主キーは
  load 時に新しい `ImageId` へ再マップする。
- project file 内では `projectImageId` を持たせ、runtime `ImageId` と同一視しない。
- load 時に missing file があっても project load 自体は成功し、`missingImageIds` で UI へ返す。
- unknown schema version は `unsupportedProjectVersion` の `AppErrorDto` として拒否する。
- Web UI に `ProjectPanel` を追加し、project path、dirty state、Save / Load / New を扱えるようにした。
- この slice の永続化対象は Tauri MVP state であり、egui production UI の完全な `EditRecipe` 永続化は
  後続で backend-owned recipe と接続する。

2026-06-21 Slice 28 実装状況:

- Tauri bridge の preview task と export task が同じ `RollProfile` / `EditRecipe` snapshot を使うことを回帰テストで固定した。
- region-density inversion では、preview/export の両方が同じ image region / film-base region、露光、混色行列、retouch operations を受け取る。
- negative inversion が有効で領域が未設定の場合は、preview/export の両方が neutral-density fallback を使うことを固定した。
- `apps/silverturn-tauri/README.md` と `docs/architecture.md` の古い「passthrough-only export」記述を修正した。
- まだ残る差分は UI 操作性、RAW/FFF 実データでの読み込み UX、export resize/quality API、GPU 状態表示、リリース候補検証。
2026-06-21 Slice 30 実装状況:

- Preview ready/failed event に `previewJobId` を追加し、Web UI の受理条件を `imageId + editRevision + previewSize + previewJobId` に強化した。
- Thumbnail ready/failed event に `thumbnailJobId` を追加し、thumbnail fallback も stale job を採用しないようにした。
- 選択変更、再リクエスト、同一 revision の連続 preview request で、古い job result が新しい表示状態を上書きしない契約をテストで固定した。
- Slice 29 の thumbnail fallback は維持しつつ、fallback 画像自体も最新 thumbnail job 由来であることを要求する。
2026-06-21 Slice 31 実装状況:

- `ExportSpec` に `jpeg_quality` を追加し、既定値は既存挙動と同じ 95 にした。
- Tauri export request の `quality` を `ExportSpec.jpeg_quality` へ渡し、JPEG encode が固定 95 ではなく request 値を使うようにした。
- color metadata sidecar に `jpeg_quality` を出力し、どの品質設定で書き出したか追跡できるようにした。
- 残る export MVP 制限は、cancel が画像境界単位であること。

2026-06-21 Slice 32 実装状況:

- `ExportResolution::Custom { width, height }` を追加し、Tauri export request の `resize.width/height` を Low/Medium/High に丸めず正確な寸法として保持するようにした。
- export replay は custom 寸法へ output transform 前の working image を resize し、sidecar には `custom:WIDTHxHEIGHT` を記録する。
- Tauri Export panel に Resize の Original/Custom 切り替えと width/height 入力を追加した。
- bridge validation で 0 寸法と過大 pixel count を拒否し、巨大 resize による事故を抑制した。

2026-06-21 Slice 33 実装状況:

- Tauri Web UI の export job state に `cancelling` を追加し、Cancel ボタン押下直後に UI がキャンセル要求中であることを表示するようにした。
- `cancelling` 中も active job は保持し、旧 worker が安全境界に到達するまで新しい export を開始させない。
- cancel request 後に遅れて届いた progress / completed / failed event が UI 状態を `running` や `completed` に戻さないよう、export queue store で guard する。
- worker から最終 `cancelled` event が届いた時だけ active job を閉じる。
- これは画像境界キャンセルのまま UI 応答性と状態一貫性を改善する Slice であり、decode/render/write の途中停止は今後の別 Slice とする。

2026-06-21 Slice 34 実装状況:

- Tauri Web UI で `start_export` command が戻った直後に queued export job を store へ登録するようにした。
- worker の `export://started` event を待つ短い隙間でも active job が存在するため、進捗枠と Cancel 操作がすぐ表示される。
- queued job は開始時の export request から outputDir / format / total を snapshot し、後続の started/progress event で自然に更新される。
- export queue store に `createQueuedExportJobState()` を追加し、この UI 即時反映契約を単体テストで固定した。

2026-06-21 Slice 35 実装状況:

- Slice 34 の即時 queued job 表示と worker 由来 `export://started` event の競合を固定した。
- export queue store は、既存 job が `cancelling` または `cancelled` の場合、遅れて届いた started/running snapshot で状態を上書きしない。
- これにより、Start 直後に Cancel した時も UI が `running` に戻らず、最終 `cancelled` event までキャンセル要求中として表示される。
- late started event が cancelling/cancelled を破壊しないことを単体テストで固定した。

2026-06-21 Slice 36 実装状況:

- export queue store は、`export://progress` / `completed` / `failed` / `cancelled` が未知の `jobId` を指す場合に UI job を新規作成しない。
- job 登録入口は `start_export` 成功直後の queued snapshot と `export://started` に限定し、古い worker event や project reset 後の stale event が幽霊 job を作らないようにした。
- Svelte 側の export event listener は、store が同一 state を返した場合に status / notification を更新しない。これにより stale failed/cancelled event の通知だけが出る状態も防ぐ。
- unknown progress/completed/failed/cancelled event を無視する単体テストを追加した。

2026-06-21 Slice 37 実装状況:

- 画像セットを置き換える操作 (`openImages`, project load, new project) で runtime work state を明示的に初期化するようにした。
- 初期化対象は preview / pending preview / preview status / thumbnails / export queue。古い export job の表示や active job が次の画像セッションに残らない。
- `createClearedRuntimeWorkState()` を session store に追加し、Tauri App 側のセッション置換処理から利用する。
- active export queue がこの helper で空になることを単体テストで固定した。

2026-06-21 Slice 38 実装状況:

- Tauri top menu の `表示` と `ヘルプ` がクリックしても何も起きない no-op だったため、実際の dropdown menu として実装した。
- `表示` にはライブラリ、編集パネル、プレビュー一覧の表示切替、プレビュー再生成、ファイル一覧更新、ズームリセットを追加した。
- 上部 `- / +` zoom button も no-op だったため、center zoom 100%〜800% を preview transform に接続した。overlay 座標も同じ transform を使う。
- `ヘルプ` には現在の Tauri UI で使える主要機能と、まだ整理中の GPU 設定 / watch folder / 診断画面を明示した。
- `docs/tauri_feature_parity_audit.md` を追加し、旧 UI 相当機能の入口と既知 gap を整理した。
## 8. 現時点のリスク

1. `BackendEvent::PreviewReady` が `ImageBuffer` を UI へ渡している。Tauri では IPC にそのまま載せるには重い。
2. `TextureHandle` は egui 固有なので、cache record と texture surface を分ける必要がある。
3. `processed_preview_cache` が UI にあるため、Web UI と共有できない。
4. UI が `build_recipe()` / `current_roll_profile()` を直接呼んで render request を組み立てている。
5. GPU backend 診断・fallback state は UI 表示と backend 実態がまだ完全には分離されていない。
6. Watch folder / export / shutdown と Tauri event loop の整合性は別途検証が必要。

## 9. 成功条件

- egui 版と Tauri 試作版が同じ `silverturn-app` / `silverturn-core` を呼ぶ。
- UI を触らなくても backend event で preview state が更新される。
- Undo/Redo 後に UI surface ではなく editing state が復元される。
- source/processed thumbnail と preview が混線しない。
- cache reuse は `ImageId + revision + recipe + roll profile + preview spec + backend identity + generation` で判定する。
- export は引き続き original source reopen + full-resolution replay を使う。
- UI を差し替えても preview/export の画像処理結果が変わらない。

2026-06-20 Slice 25 実装状況:

- Tauri bridge に `ImageRectDto` と `set_inversion_regions` command を追加した。
- 像領域とフィルムベース領域は normalized image-space rect (`x`, `y`, `width`, `height`, all 0.0-1.0) として保持する。
- Web UI は Inspector の数値入力から per-image `imageRegion` / `baseRegion` を更新し、preview / thumbnail request を再発行する。
- project JSON は per-image inversion regions を保存/復元する。runtime `ImageId` は load 時に再マップされるため、region state も新しい runtime id に移される。
- negative inversion が有効で両方の region が存在する場合だけ、preview/export は `RollProfile::region_color_negative_from_unexposed` を使う。
- region が未設定の場合は既存の neutral-density inversion に戻し、Tauri 側で勝手に film-base を推測しない。
- これは drag selection ではなく numeric MVP。後続 slice で preview overlay から region を直接指定する。

2026-06-20 Slice 26 実装状況:

- Tauri Web UI に `InversionRegionEditMode` (`none` / `image` / `base`) を追加した。
- Inspector の「像領域」「ベース」ボタンで preview overlay の領域ドラッグモードを切り替える。
- PreviewPane は既存 preview transform を使い、normalized image rect を screen-space に描画する。
- 領域ドラッグ中は retouch click / clone operation 作成を止め、region selection と補修操作を混線させない。
- drag commit は前 slice の `set_inversion_regions` command に渡し、project persistence / preview / export の region-density 契約をそのまま使う。
- Slice 27 で undo/redo は Tauri の edit commands に接続済み。

2026-06-20 Slice 27 実装状況:

- `silverturn-tauri-bridge` に backend-owned edit history snapshot を追加した。
- `undo_edit_state` / `redo_edit_state` command は exposure、negative inversion、region rect、color mix matrix、clone source、retouch operations を復元し、復元後に edit revision を bump する。
- Undo snapshot は image buffer、texture、preview URL、thumbnail URL を保存しない。Web UI は返された recipe list を store へ反映し、current preview / thumbnail を再要求する。
- Edit menu と Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z を Tauri UI に接続した。
- Project load / new / path replacement は edit history を clear し、失敗した retouch delete は undo snapshot を積まない。
