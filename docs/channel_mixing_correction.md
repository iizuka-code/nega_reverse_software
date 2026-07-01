# Channel Mixing Correction Plan

作成日: 2026-06-15

この文書は、ユーザー要望の「混色補正」機能を忘れず、後続スライスで preview/export
一貫性を崩さず導入するための仕様メモです。現在の Tauri bridge slice にはまだ実装しない。

## 目的

RAW / フィルム反転結果で RGB 各チャンネルがどの程度混ざっているかを手動で探索できるようにする。
自動推定ではなく、ユーザーが 3x3 行列を直接調整し、最も像がきれいに見える組み合わせを探すための
高度な診断・補正機能とする。

## UI 要件

混色補正欄を追加する。

- 表示名: `混色補正` / `Channel Mixing`
- 3x3 matrix UI
- 対角成分は固定または既定値 `1.0`
  - 左上: `1.0`
  - 中央: `1.0`
  - 右下: `1.0`
- 非対角成分は既定値 `0.0`
- 非対角成分だけ `-1.0 ..= 0.0` を入力可能にする
- `有効` toggle を持つ
- `リセット` button で identity matrix に戻す
- まずは Advanced / 診断寄りの UI に置き、一般ユーザー向けの通常補正とは分ける

推奨レイアウト:

```text
混色補正

           output R'   output G'   output B'
input R      1.00       r_to_g      r_to_b
input G      g_to_r      1.00       g_to_b
input B      b_to_r      b_to_g      1.00
```

## 行列の意味

ユーザー式を正とする。

```text
[R' G' B'] = [R G B] x M
```

したがって、行は入力チャンネル、列は出力チャンネルを表す。

```text
R' = R * M[R,R'] + G * M[G,R'] + B * M[B,R']
G' = R * M[R,G'] + G * M[G,G'] + B * M[B,G']
B' = R * M[R,B'] + G * M[G,B'] + B * M[B,B']
```

既定値は identity:

```text
M = [
  [1, 0, 0],
  [0, 1, 0],
  [0, 0, 1],
]
```

非対角成分は `-1.0 ..= 0.0` に制限する。これは「他チャンネルの混入を差し引く」探索を
主目的にするためで、正方向の channel boost / creative color matrix とは分けて扱う。

## G1 / G2 の扱い

Bayer proxy などで green が `G1` / `G2` に分かれている場合、この混色補正では `G1` を
green channel として採用する。`G2` を平均するか、別途係数を持たせるかは将来検討とする。

ただし通常の render stage では、すでに RGB 画像へ変換済みのことが多い。その場合は通常の
`G` channel を使う。

## 実装方針

導入する場合は、UI だけを先行させず、以下の順序で小さく実装する。

1. `EditRecipe` に非破壊パラメータとして追加する
   - `channel_mixing_enabled: bool`
   - `channel_mixing_matrix: [[f32; 3]; 3]`
2. recipe hash / cache identity に matrix を含める
3. core render stage に linear RGB 用の channel mixing stage を追加する
4. preview と export の両方で同じ stage を通す
5. UI に 3x3 matrix editor を追加する
6. Tauri bridge では command と DTO を追加する

## 推奨 pipeline 位置

まずは film negative inversion の前、かつ source decode / camera transform 後の linear working RGB
stage に置く。

理由:

- display-referred sRGB 後に混色すると、preview/export の数理が崩れやすい
- film negative inversion 前に入れることで、混色補正が濃度変換へ入る前の source signal 補正として働く
- preview と export で同じ `EditRecipe` を replay できる

暫定位置:

```text
RAW decode
→ linearization
→ black/white normalization
→ capture WB
→ camera space -> working linear RGB
→ Channel Mixing Correction
→ film negative inversion
→ tone/local edits
→ display/export transform
```

## 数値処理

- 入力は linear RGB の `f32`
- 出力は `f32`
- matrix 適用後、少なくとも finite check を行う
- clamp は stage 直後に強く行いすぎない
  - 負値が後段で破綻する場合は `0.0` lower clamp を入れる
  - ただし診断のため、clipped count を trace できるとよい
- alpha は変更しない

## 禁止事項

- preview だけに適用し、export に適用しないこと
- sRGB display image に対して UI 側で後処理すること
- source image / RAW / DNG を破壊的に書き換えること
- path だけを key にして matrix 適用済み cache を再利用すること
- WB や film-base estimation の代替として暗黙に使うこと

## テスト案

1. `channel_mixing_identity_is_noop`
   - identity matrix で入力 RGB が変わらないこと
2. `channel_mixing_off_diagonal_subtracts_channel`
   - `G -> R' = -0.25` などで期待通り R' が下がること
3. `channel_mixing_matrix_hash_invalidates_preview`
   - matrix 変更で `EditRecipe` hash / processed preview cache が変わること
4. `channel_mixing_preview_export_consistency`
   - 同じ source / recipe で preview と export の同等縮小結果が近いこと
5. `channel_mixing_rejects_out_of_range_coefficients`
   - 非対角成分が `-1.0 ..= 0.0` に clamp されること

## 導入判断

現在の Tauri prototype はまだ preview URL placeholder 段階なので、この機能を今 UI だけに入れると
「操作できるが実画像には効かない」状態になりやすい。したがって、次に本格導入するなら
`EditRecipe` と core render stage に入れられるスライスで実施する。
