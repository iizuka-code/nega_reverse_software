<script lang="ts">
  import ReferenceSlider from "./reference/ReferenceSlider.svelte";
  import type {
    ColorMixMatrix,
    ImageRect,
    InversionRegionEditMode,
    PreviewProxyResolution,
    RenderPreset,
    RetouchBrushSettings,
    WbDensityPolicy,
  } from "../types/domain";

  let {
    exposure,
    negativeInversion,
    proxyResolution,
    colorMixMatrix,
    renderPreset,
    wbDensityPolicy,
    imageRegion,
    baseRegion,
    inversionRegionEditMode,
    disabled,
    brushSettings,
    selectedRetouchOperationId,
    onExposureInput,
    onNegativeInversionInput,
    onProxyResolutionInput,
    onColorMixMatrixInput,
    onRenderPresetInput,
    onWbDensityPolicyInput,
    onInversionRegionsInput,
    onInversionRegionModeInput,
    onBrushSettingsInput,
    onDeleteSelectedRetouchOperation,
  }: {
    exposure: number;
    negativeInversion: boolean;
    proxyResolution: PreviewProxyResolution;
    colorMixMatrix: ColorMixMatrix;
    renderPreset: RenderPreset;
    wbDensityPolicy: WbDensityPolicy;
    imageRegion: ImageRect;
    baseRegion: ImageRect;
    inversionRegionEditMode: InversionRegionEditMode;
    disabled: boolean;
    brushSettings: RetouchBrushSettings;
    selectedRetouchOperationId: number | null;
    onExposureInput: (exposure: number) => void;
    onNegativeInversionInput: (enabled: boolean) => void;
    onProxyResolutionInput: (proxyResolution: PreviewProxyResolution) => void;
    onColorMixMatrixInput: (matrix: ColorMixMatrix) => void;
    onRenderPresetInput: (preset: RenderPreset) => void;
    onWbDensityPolicyInput: (policy: WbDensityPolicy) => void;
    onInversionRegionsInput: (imageRegion: ImageRect, baseRegion: ImageRect) => void;
    onInversionRegionModeInput: (mode: InversionRegionEditMode) => void;
    onBrushSettingsInput: (settings: RetouchBrushSettings) => void;
    onDeleteSelectedRetouchOperation: () => void;
  } = $props();

  const wbDensityPolicyOptions: { value: WbDensityPolicy; label: string }[] = [
    { value: "neutral_density", label: "Neutral density" },
    { value: "add_density", label: "Add density" },
    { value: "subtract_density", label: "Subtract density" },
  ];
  const proxyResolutionOptions: { value: PreviewProxyResolution; label: string }[] = [
    { value: "auto", label: "Auto" },
    { value: "p540", label: "540p" },
    { value: "p720", label: "720p" },
    { value: "p1080", label: "1080p" },
    { value: "p1440", label: "1440p" },
    { value: "originalRaw", label: "Original / No proxy" },
  ];
  const regionFields: (keyof ImageRect)[] = ["x", "y", "width", "height"];

  function clamp(value: number, min: number, max: number): number {
    if (!Number.isFinite(value)) {
      return min;
    }
    return Math.min(max, Math.max(min, value));
  }

  function updateExposure(rawValue: number) {
    onExposureInput(clamp(rawValue, -2, 2));
  }

  function updateBrushSettings(partial: Partial<RetouchBrushSettings>) {
    onBrushSettingsInput({ ...brushSettings, ...partial });
  }

  function updateColorMix(row: number, column: number, rawValue: number) {
    const value = Number.isFinite(rawValue) ? Math.min(0, Math.max(-1, rawValue)) : 0;
    const next = colorMixMatrix.map((matrixRow, rowIndex) =>
      matrixRow.map((cell, columnIndex) => {
        if (rowIndex === columnIndex) {
          return 1;
        }
        return rowIndex === row && columnIndex === column ? value : cell;
      }),
    ) as ColorMixMatrix;
    onColorMixMatrixInput(next);
  }

  function normalizedRect(rect: ImageRect): ImageRect {
    const x = Number.isFinite(rect.x) ? Math.min(1, Math.max(0, rect.x)) : 0;
    const y = Number.isFinite(rect.y) ? Math.min(1, Math.max(0, rect.y)) : 0;
    return {
      x,
      y,
      width: Number.isFinite(rect.width) ? Math.min(1 - x, Math.max(0.01, rect.width)) : 1 - x,
      height: Number.isFinite(rect.height) ? Math.min(1 - y, Math.max(0.01, rect.height)) : 1 - y,
    };
  }

  function updateImageRegion(field: keyof ImageRect, rawValue: number) {
    onInversionRegionsInput(normalizedRect({ ...imageRegion, [field]: rawValue }), baseRegion);
  }

  function updateBaseRegion(field: keyof ImageRect, rawValue: number) {
    onInversionRegionsInput(imageRegion, normalizedRect({ ...baseRegion, [field]: rawValue }));
  }
</script>

<section class="panel edit-panel" aria-label="Inspector">
  <header>反転/編集</header>
  <div class="inversion-primary" aria-label="Negative inversion">
    <button
      type="button"
      class:active={negativeInversion}
      disabled={disabled}
      onclick={() => onNegativeInversionInput(!negativeInversion)}
    >
      {negativeInversion ? "反転を解除" : "写真を反転する"}
    </button>
    <small>{negativeInversion ? "反転後プレビューを表示しています" : "選択中の写真をネガ反転します"}</small>
  </div>

  <button
    type="button"
    class="wb-sample-button"
    class:active={inversionRegionEditMode === "base"}
    style="width: 100%;"
    disabled={disabled}
    title="ベース領域（フィルムベース）をドラッグして白色点を取得します"
    onclick={() => onInversionRegionModeInput(inversionRegionEditMode === "base" ? "none" : "base")}
  >
    {inversionRegionEditMode === "base" ? "WB取得中… 完了でクリック" : "WB取得"}
  </button>

  <ReferenceSlider
    label="露光"
    value={exposure}
    min={-2}
    max={2}
    step={0.05}
    resetValue={0}
    disabled={disabled}
    format={(next) => next.toFixed(2)}
    onInput={updateExposure}
  />

  <div class="density-control" aria-label="Render settings">
    <div class="region-control__header">
      <span>レンダー</span>
      <strong>反転の質感</strong>
    </div>
    <label>
      <span>プレビュー品質</span>
      <select
        value={proxyResolution}
        disabled={disabled}
        onchange={(event) => onProxyResolutionInput(event.currentTarget.value as PreviewProxyResolution)}
      >
        {#each proxyResolutionOptions as option}
          <option value={option.value}>{option.label}</option>
        {/each}
      </select>
    </label>
    <label>
      <span>WB/濃度</span>
      <select
        value={wbDensityPolicy}
        disabled={disabled}
        onchange={(event) => onWbDensityPolicyInput(event.currentTarget.value as WbDensityPolicy)}
      >
        {#each wbDensityPolicyOptions as option}
          <option value={option.value}>{option.label}</option>
        {/each}
      </select>
    </label>
  </div>
  <div class="region-control" aria-label="Inversion regions">
    <div class="region-control__header">
      <span>領域選択</span>
      <strong>{inversionRegionEditMode === "none" ? "Off" : inversionRegionEditMode}</strong>
    </div>
    <div class="region-tools" aria-label="Region selection mode">
      <button
        type="button"
        class:active={inversionRegionEditMode === "image"}
        disabled={disabled}
        onclick={() => onInversionRegionModeInput(inversionRegionEditMode === "image" ? "none" : "image")}
      >
        像領域
      </button>
      <button
        type="button"
        class:active={inversionRegionEditMode === "base"}
        disabled={disabled}
        onclick={() => onInversionRegionModeInput(inversionRegionEditMode === "base" ? "none" : "base")}
      >
        ベース
      </button>
      <button
        type="button"
        disabled={disabled || inversionRegionEditMode === "none"}
        onclick={() => onInversionRegionModeInput("none")}
      >
        完了
      </button>
    </div>

    <div class="region-control__header">
      <span>像領域</span>
      <strong>0-1</strong>
    </div>
    <div class="region-grid">
      {#each regionFields as field}
        <label>
          <span>{field}</span>
          <input
            type="number"
            min="0"
            max="1"
            step="0.01"
            value={imageRegion[field]}
            disabled={disabled}
            onchange={(event) => updateImageRegion(field, Number(event.currentTarget.value))}
          />
        </label>
      {/each}
    </div>
    <div class="region-control__header">
      <span>ベース</span>
      <strong>0-1</strong>
    </div>
    <div class="region-grid">
      {#each regionFields as field}
        <label>
          <span>{field}</span>
          <input
            type="number"
            min="0"
            max="1"
            step="0.01"
            value={baseRegion[field]}
            disabled={disabled}
            onchange={(event) => updateBaseRegion(field, Number(event.currentTarget.value))}
          />
        </label>
      {/each}
    </div>
  </div>

  <div class="matrix-control" aria-label="Color mix matrix">
    <div class="matrix-control__header">
      <span>混色補正</span>
      <strong>RGB 3x3</strong>
    </div>
    <div class="matrix-grid">
      {#each colorMixMatrix as row, rowIndex}
        {#each row as cell, columnIndex}
          {#if rowIndex === columnIndex}
            <input
              aria-label={`Color mix ${rowIndex + 1},${columnIndex + 1}`}
              type="number"
              value="1"
              disabled
            />
          {:else}
            <input
              aria-label={`Color mix ${rowIndex + 1},${columnIndex + 1}`}
              type="number"
              min="-1"
              max="0"
              step="0.01"
              value={cell}
              disabled={disabled}
              onchange={(event) =>
                updateColorMix(rowIndex, columnIndex, Number(event.currentTarget.value))}
            />
          {/if}
        {/each}
      {/each}
    </div>
  </div>

  <hr />

  <header>補修</header>
  <p class="muted">Alt-clickで複製元を指定し、プレビュー上をクリックして補修します。</p>

  <ReferenceSlider
    label="半径"
    value={brushSettings.radius}
    min={0.01}
    max={0.22}
    step={0.005}
    resetValue={0.06}
    disabled={disabled}
    format={(next) => next.toFixed(3)}
    onInput={(next) => updateBrushSettings({ radius: next })}
  />

  <ReferenceSlider
    label="ぼかし"
    value={brushSettings.feather}
    min={0}
    max={1}
    step={0.01}
    resetValue={0.35}
    disabled={disabled}
    format={(next) => next.toFixed(2)}
    onInput={(next) => updateBrushSettings({ feather: next })}
  />

  <ReferenceSlider
    label="不透明度"
    value={brushSettings.opacity}
    min={0}
    max={1}
    step={0.01}
    resetValue={1}
    disabled={disabled}
    format={(next) => next.toFixed(2)}
    onInput={(next) => updateBrushSettings({ opacity: next })}
  />

  <button
    type="button"
    disabled={disabled || selectedRetouchOperationId === null}
    onclick={onDeleteSelectedRetouchOperation}
  >
    選択した補修を削除
  </button>

  {#if selectedRetouchOperationId !== null}
    <p class="muted">選択中の補修 #{selectedRetouchOperationId}</p>
  {:else}
    <p class="muted">補修は選択されていません。</p>
  {/if}
</section>
