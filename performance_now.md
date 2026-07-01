# SilverTurn performance_now: silverturn-ui-raw-20260527-fullframe-cuda.exe

対象:

```text
C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\silverturn-ui-raw-20260527-fullframe-cuda.exe
```

この文書は、対象 exe へ書き込みを行わず、ファイルメタデータ、SHA256、バイナリ内文字列、既存 docs の記録から処理構造を整理したもの。

## 1. Binary Identity

- file size: `11942723` bytes
- last modified: `2026-05-27 13:23:14`
- SHA256:

```text
AAD37586A8FAD21ADA5DDECF34394604315CB269D251869D45BCD05A54A80B0E
```

この exe は `2026-05-27: Full-frame region inversion and basic CUDA processing` の内容を含むビルドと判断できる。

## 2. High-Level Summary

この版は、`silverturn-ui-raw-latest.exe` と比べると、単に軽いプレビューを出すだけの版ではなく、次の後続機能をかなり多く含む。

- source preview と processed preview の分離
- 全ファイル source proxy preload
- processed preview memory cache
- export resolution
- startup GPU probe
- D3D12 selected/actual adapter proof
- lifecycle state machine
- full-frame region inversion
- basic CUDA production routing

したがって、`silverturn-ui-raw-latest.exe` より安全性・状態管理・診断機能は強いが、そのぶん UI スケジューリングとバックグラウンド処理は重い。

## 3. Startup / GPU Selection

起動時には GPU 優先の環境準備を行う。

バイナリ内には以下の UI/状態文字列が含まれている。

```text
silverturn
Preparing the GPU-first film workspace
GPU優先のフィルム処理環境を準備中
GPUメモリ予算を確認中...
starting
startup_preparing
ready_no_session
```

Windows では D3D12 adapter を列挙し、shared memory によって内蔵GPUが過大評価されないよう、available memory を dedicated VRAM で cap する設計が入っている。D3D12 の production device は selected adapter と actual adapter の LUID を照合する。

この版には CUDA backend も含まれている。ただし役割は D3D12 と完全に置き換わるものではない。

```text
CUDA processing enabled for region-density inversion preview/export.
D3D12 remains available for RAW proxy/display where CUDA kernels are not wired.
```

つまり、この版の GPU 方針は次の混成構成。

- region-density inversion: CUDA を使える場合は CUDA production 経路
- RAW proxy generation: D3D12 または CPU fallback
- display/output sRGB: D3D12 または CPU fallback
- neutral-density crop-and-invert: D3D12 または CPU fallback
- decode / base estimation / percentile setup / diagnostics / encode: CPU

## 4. Import / Source Preview

読み込み直後は source preview を表示する。反転や補正はこの段階では走らない。

確認できた文字列:

```text
OpenSourcePreview
Preparing source preview
source preview decode
sourcePreviewCreated
Viewing source preview. No inversion or correction is applied.
```

この構造は `silverturn-ui-raw-latest.exe` の速さの核と同じで、読み込み直後に processed render を走らせない。

ただし、この版では lifecycle state machine と all-source proxy preload も入っている。

```text
building_all_source_proxies
waiting for all source proxies
source preview prefetch queued
Generating in-memory proxies
```

そのため、初期表示そのものは source preview 優先だが、裏側では読み込み対象全体の proxy / thumbnail / source preview 管理がより強くなっている。

## 5. RAW Proxy / Display Path

RAW preview では、可能な場合に D3D12 Bayer sensor proxy を使う。

主な構造:

```text
raw_sensor_proxy_bayer_d3d12
D3D12 production Bayer proxy generation
bayer_sensor_proxy
```

処理の意味:

1. LibRaw は RAW mosaic の unpack を担当する。
2. 通常サイズの preview では、重い cooked RGB demosaic を避ける。
3. D3D12 が使える場合、Bayer 2x2 sensor proxy kernel で 0.5x RGB proxy を作る。
4. D3D12 が失敗した場合、同等の sensor-proxy math を CPU fallback する。
5. unsupported RAW layout では LibRaw cooked RGB fallback へ戻る。

display/output sRGB も D3D12 側に経路がある。

```text
run_display_srgb_production
D3D12 production display sRGB transform
display_srgb
```

この display path は Linear Rec.2020 -> linear sRGB matrix を含み、単純な sRGB encode だけではない。以前の紫/マゼンタ寄り問題の原因になり得た「working color space と display transform の混同」を避ける設計である。

## 6. Inversion Path

この版の重要な修正は、像領域を選択しても、その外側を自動で白く潰さないこと。

docs の該当記録では次の方針になっている。

```text
the selected image region is used for statistics and density range selection,
but the inversion result is applied to the full frame by default
```

つまり:

- 選択した像領域: density statistics / range selection に使う
- 実際の反転適用範囲: full frame
- 像領域外を白くする挙動: `NeutralWhite` policy を明示した場合のみ

バイナリ内にも次の文字列がある。

```text
simple inversion requested
Simple inversion transform is running for render diagnostics.
crop and invert loaded set
neutral inversion requested
```

反転経路は大きく3つに分かれる。

### 6.1 Region-Density Inversion

領域指定の density inversion は、この版で CUDA production routing が入っている。

CUDA が担当する接続済み範囲:

```text
normalize/base/log -> density mapping -> noise reduction -> render
```

ただし、CPU が依然として持つ処理がある。

- source decode
- base estimation
- percentile setup
- diagnostics
- file encoding

そのため、CUDA が有効でも全工程が CUDA になるわけではない。

### 6.2 Neutral-Density Crop-And-Invert

通常の crop-and-invert / neutral negative workflow は D3D12 production kernel を持つ。

```text
neutral_density_pipeline_production
D3D12 production neutral-density pipeline
```

この path は CPU で base/range/neutral parameter を推定し、D3D12 が full image の per-pixel density normalization / neutral gains / tone curve を実行する。

CUDA はこの neutral-density path にはまだ全面接続されていない。

### 6.3 Simple Inversion Diagnostic

`単純変換` は診断用で、film base / density 補正をしない。

```text
Simple inversion mode is a rendering diagnostic and does not compensate film base or density.
```

これは表示、texture upload、display transform の問題と、反転モデルの問題を切り分けるための経路で、本番の推奨反転ではない。

## 7. Processed Preview Cache

この版には processed preview memory cache が入っている。

確認できた文字列:

```text
processed cache already complete
processed loaded-set refresh
store_processed_preview_cache
invalidate_processed_preview_cache
```

意図:

- 反転済み画像へ戻った時に、毎回 processed render をやり直さない
- processed working image / texture / render summary を path ごとに保持する
- recipe、crop、proxy resolution、GPU backend、inversion setting が変わった時だけ invalidate する
- processed loaded-set refresh では、すでに cache 済みの path を skip する

この仕組みは、ユーザーが「戻るたびに反転が走るのはもったいない」と指摘した問題への対応である。

## 8. Lifecycle State Machine

この exe には UI の状態機械が入っている。

確認できた状態:

```text
starting
startup_preparing
ready_no_session
importing_sources
building_all_source_proxies
source_ready
waiting_for_region_and_base_selection
processing_loaded_set
processed_ready
editing_current_image
applying_current_edit_to_all
exporting
shutting_down
error
```

目的:

- 読み込み、source proxy 生成、反転、編集、全適用、書き出し、終了処理を混同しない
- sourceImage / sourcePreview / processedImage / processedPreview を混ぜない
- 読み込み時の自動反転を禁止する
- 書き出しや終了時に中途半端な状態を残さない

この状態機械は安定性を上げる一方、`silverturn-ui-raw-latest.exe` のような軽い操作感からは遠くなる可能性がある。

## 9. Navigation During Processing

この版では、処理中でもユーザー操作へ最低限反応する修正が入っている。
`ProcessingLoadedSet` と `ApplyingCurrentEditToAll` では navigation / cancel / shutdown を許可し、
open / edit / apply-all / export は状態破壊を避けるため禁止する。

docs の記録:

```text
Navigation is allowed during processing/apply-all/editing,
and the main preview can fall back to cached processed previews,
source previews, or thumbnails without cancelling the running job.
```

つまり、重い反転ジョブや apply-all が走っていても、UI は次の順で表示可能なものを探す。

1. identity が一致する cached processed preview
2. current source preview
3. source thumbnail
4. loading preview

これは「処理中です」とだけ出て無反応になる問題を緩和するための構造である。
ただし、処理中の navigation は表示切替だけを許可するものであり、編集中のパラメータ変更や
書き出し開始を並行許可するものではない。
処理中の進捗パネルは表示されるが、全画面クリックブロッカーとしては扱わず、navigation は
`AppLifecycleState::allows()` と backend request priority で安全に通す。

## 10. Export Path

この版には export resolution が入っている。

```text
Export resolution set to
original
original_raw
no_proxy
540
720
1080
1440
```

書き出しは proxy を最終出力として使う設計ではなく、元ソースを再openして full-resolution replay する方針が保持されている。

ただし、CPU が持つ処理はまだ多い。

- RAW / FFF decode
- full-resolution source open
- base / percentile setup
- final encode
- sidecar / file write

GPU が効くのは、選択 backend と workflow が接続済み production path に入った場合の per-pixel inversion/render/display である。

## 11. GPU Proof / Diagnostics

この exe は D3D12 actual adapter proof と GPU require diagnostics を含む。

確認できた文字列:

```text
selected_d3d12_identity
actual D3D12 device adapter
WARNING: selected/actual D3D12 LUID mismatch
Last GPU runtime proof
SILVERTURN_GPU_TRACE
SILVERTURN_GPU_REQUIRE
gpu_timestamp_ms
QueryVideoMemoryInfo
```

診断モード:

- `SILVERTURN_GPU_TRACE=1`
  - selected / actual adapter
  - backend config
  - upload/default/readback bytes
  - CPU upload/submit/readback timing
  - GPU timestamp
  - local VRAM usage
  - fallback reason

- `SILVERTURN_GPU_REQUIRE=1`
  - GPU失敗時に silent CPU fallback しない
  - adapter mismatch / dispatch failure / readback failure などを明示エラーにする

通常モードでは CPU fallback は維持される。したがって、見た目だけ成功している場合でも、GPUが実際に使われたかは GPU tab / trace で確認する必要がある。

## 12. Why This Build May Feel Slower Than silverturn-ui-raw-latest.exe

`silverturn-ui-raw-latest.exe` は `20260523-fffsource` と同一で、非常に軽い source preview first の構造だった。

この `20260527-fullframe-cuda` 版は、その後に次を追加している。

- startup GPU probe
- all-source proxy state tracking
- processed-preview memory cache
- explicit loaded-set processing
- apply-all state
- export resolution
- shutdown cleanup
- D3D12 selected/actual proof
- CUDA production routing
- richer GPU diagnostics

そのため、単発の「開いてすぐ見える」体感では `latest` の方が速く感じやすい。

一方、この版は次の問題に強い。

- 反転済み画像へ戻った時の再処理抑制
- 像領域外が勝手に白くなる問題
- 処理中でも cache/source/thumbnail を使った navigation
- D3D12 が本当に選択GPUで動いたかの証明
- CUDA が region-density path に入ったかの証跡

## 13. Important Caveats

この版の CUDA は「全処理CUDA」ではない。

CUDA に接続されているのは、基本的に region-density inversion の production chain である。

まだ CUDA ではない、または CPU/D3D12 の処理:

- RAW proxy generation
- display/output sRGB
- neutral-density crop-and-invert
- source decode
- FFF/TIFF decode
- base estimation
- percentile setup
- diagnostics
- file encoding

そのため、ユーザーが使っている操作が neutral-density path や source preview path の場合、CUDA使用率は上がらない。D3D12 または CPU fallback の trace を見る必要がある。

また、docs 上ではこの CUDA path を isolated に測った Criterion benchmark はまだない。

```text
no Criterion run isolates the CUDA path yet
```

現時点では、速度評価は実RAW/FFFファイルで `SILVERTURN_GPU_TRACE=1` を有効化し、実際にどの production function がどの backend に入ったかを見るのが正しい。

## 14. Practical Reading

この exe の処理構造を一言で言うと:

```text
source preview は軽く分離したまま、
状態管理とキャッシュを強化し、
D3D12 を RAW proxy / display / neutral-density に使い、
CUDA を region-density inversion に部分接続した版。
```

`silverturn-ui-raw-latest.exe` の爆速感を取り戻したい場合は、この版の機能をすべて捨てるのではなく、次を守るのが重要。

1. 初期表示は source preview first のままにする。
2. source proxy preload を UI 表示の前提条件にしすぎない。
3. 処理中 navigation は cached processed/source/thumbnail を即表示する。
4. CUDA は region-density に限定される前提で UI 表示する。
5. neutral-density / source preview / export encode が CPU/D3D12 に残ることを trace で明示する。
6. GPU proof logging は必要時だけ詳細化し、通常UIの体感を邪魔しない。

## 15. Current Stabilization Status After GUI Slices 0-10

2026-06-11時点の現行ソースでは、上記 `20260527-fullframe-cuda` 版の安全性を土台に、
GUI安定化スライスで次の点を固定した。

- Undo は編集状態・セッション状態だけを復元し、画像バッファや texture handle は保存しない。
- source thumbnail と processed thumbnail は別mapに保持し、processed表示時のsource fallbackは表示だけに限定する。
- processed preview cache は path だけでは再利用せず、loaded content generation / recipe / roll profile / preview spec / proxy resolution が一致する場合のみ使う。
- processed preview cache は概算byte数で上限管理し、current image と近傍を優先して保持する。
- Ctrl+Z、メニュー操作、遅延編集レンダー後も repaint/poll が継続する。
- current preview request は batch thumbnail / processed prefetch より優先される。
- `ProcessingLoadedSet` / `ApplyingCurrentEditToAll` 中も navigation は許可し、open/edit/apply-all/export は拒否する。
- processed render cancel は render stage/tile boundary で止まる足場が入った。
- export controls fallback は現在表示中の controls と一致し、region-density validation 失敗は controls を汚さない。

残る性能・安定性評価は、`docs/manual_benchmarks.md` の固定総合回帰手順に従い、10枚・30枚・
100枚相当の実RAWセットで測る必要がある。特に、decode/proxy generation/GPU dispatchの
API境界キャンセル、GPU texture memoryの実測、OriginalRaw processed cache policy、watch
folder連携、full-resolution exportの色/速度は未完了の手動検証項目である。

## 16. Source References

調査で参照した主な既存記録:

- `docs/performance.md`
- `docs/gpu_pipeline.md`
- `docs/current_color_inversion_algorithm.md`

バイナリ内で確認できた主な識別文字列:

- `Full-frame region inversion and basic CUDA processing`
- `CUDA processing enabled for region-density inversion preview/export`
- `D3D12 remains available for RAW proxy/display`
- `raw_sensor_proxy_bayer_d3d12`
- `neutral_density_pipeline_production`
- `processed loaded-set refresh`
- `processed cache already complete`
- `WARNING: selected/actual D3D12 LUID mismatch`
- `SILVERTURN_GPU_TRACE`
- `SILVERTURN_GPU_REQUIRE`
