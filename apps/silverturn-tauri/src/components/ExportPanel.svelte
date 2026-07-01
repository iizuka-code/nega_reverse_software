<script lang="ts">
  import type { ExportJobState, ExportRequest, ExportResolutionMode, ResizeRequest } from "../types/domain";
  import { exportProgressPercent } from "../stores/exportQueue";

  let {
    settings,
    activeJob,
    disabled,
    onSettingsInput,
    onStartExport,
    onCancelExport,
  }: {
    settings: Omit<ExportRequest, "imageIds"> & { scope: "selected" | "all" };
    activeJob: ExportJobState | undefined;
    disabled: boolean;
    onSettingsInput: (settings: Omit<ExportRequest, "imageIds"> & { scope: "selected" | "all" }) => void;
    onStartExport: () => void;
    onCancelExport: () => void;
  } = $props();

  let percent = $derived(exportProgressPercent(activeJob));
  let running = $derived(
    activeJob?.status === "queued" || activeJob?.status === "running" || activeJob?.status === "cancelling",
  );
  const resolutionOptions: { value: ExportResolutionMode; label: string }[] = [
    { value: "low", label: "低 - 現在の軽量サイズ" },
    { value: "medium", label: "中 - 元RAWの約1/2幅" },
    { value: "high", label: "高 - データ量約1/2" },
    { value: "original", label: "最高 - 元RAWサイズ" },
    { value: "custom", label: "カスタム" },
  ];
  let resizeEnabled = $derived((settings.resolutionMode ?? "original") === "custom");
  let resizeWidth = $derived(settings.resize?.width ?? 4096);
  let resizeHeight = $derived(settings.resize?.height ?? 3072);
  let activeResolutionMode = $derived(activeJob?.resolutionMode ?? settings.resolutionMode ?? "original");
  let activeResize = $derived(activeJob?.resize ?? settings.resize ?? null);
  let exportSizeLabel = $derived(formatResolution(activeResolutionMode, activeResize));
  let sourceReplay = $derived(activeJob?.sourceReplay ?? true);

  function updateSettings(partial: Partial<typeof settings>) {
    onSettingsInput({ ...settings, ...partial });
  }

  function normalizeDimension(value: number): number {
    if (!Number.isFinite(value)) {
      return 1;
    }
    return Math.min(100000, Math.max(1, Math.round(value)));
  }

  function updateResize(partial: Partial<{ width: number; height: number }>) {
    const current = settings.resize ?? { width: 4096, height: 3072 };
    updateSettings({
      resize: {
        width: normalizeDimension(partial.width ?? current.width),
        height: normalizeDimension(partial.height ?? current.height),
      },
    });
  }

  function setResolutionMode(mode: ExportResolutionMode) {
    updateSettings({
      resolutionMode: mode,
      resize:
        mode === "custom"
          ? {
              width: normalizeDimension(settings.resize?.width ?? 4096),
              height: normalizeDimension(settings.resize?.height ?? 3072),
            }
          : null,
    });
  }

  function formatResolution(mode: ExportResolutionMode, resize: ResizeRequest | null | undefined): string {
    if (mode === "custom") {
      return resize === null || resize === undefined ? "カスタム" : `${resize.width} x ${resize.height}`;
    }
    const option = resolutionOptions.find((candidate) => candidate.value === mode);
    return option?.label ?? "最高 - 元RAWサイズ";
  }
</script>

<section class="panel export-panel" aria-label="Export">
  <header>Export</header>

  <label for="export-scope">
    <span>Scope</span>
  </label>
  <select
    id="export-scope"
    value={settings.scope}
    disabled={disabled || running}
    onchange={(event) => updateSettings({ scope: event.currentTarget.value as "selected" | "all" })}
  >
    <option value="all">All images</option>
    <option value="selected">Selected image</option>
  </select>

  <label for="export-output-dir">
    <span>Output folder</span>
  </label>
  <input
    id="export-output-dir"
    type="text"
    value={settings.outputDir}
    disabled={disabled || running}
    oninput={(event) => updateSettings({ outputDir: event.currentTarget.value })}
  />

  <label for="export-format">
    <span>Format</span>
  </label>
  <select
    id="export-format"
    value={settings.format}
    disabled={disabled || running}
    onchange={(event) => updateSettings({ format: event.currentTarget.value })}
  >
    <option value="png">PNG</option>
    <option value="jpg">JPEG</option>
    <option value="tiff">TIFF</option>
  </select>

  <label for="export-quality">
    <span>Quality</span>
    <strong>{settings.quality ?? 90}</strong>
  </label>
  <input
    id="export-quality"
    type="range"
    min="1"
    max="100"
    step="1"
    value={settings.quality ?? 90}
    disabled={disabled || running || settings.format === "png" || settings.format === "tiff"}
    oninput={(event) => updateSettings({ quality: Number(event.currentTarget.value) })}
  />

  <label for="export-resolution-mode">
    <span>Output size</span>
  </label>
  <select
    id="export-resolution-mode"
    value={settings.resolutionMode ?? "original"}
    disabled={disabled || running}
    onchange={(event) => setResolutionMode(event.currentTarget.value as ExportResolutionMode)}
  >
    {#each resolutionOptions as option}
      <option value={option.value}>{option.label}</option>
    {/each}
  </select>

  <div class="export-panel__resize-grid" aria-disabled={!resizeEnabled}>
    <label for="export-resize-width">
      <span>Width</span>
      <input
        id="export-resize-width"
        type="number"
        min="1"
        max="100000"
        step="1"
        value={resizeWidth}
        disabled={disabled || running || !resizeEnabled}
        oninput={(event) => updateResize({ width: Number(event.currentTarget.value) })}
      />
    </label>
    <label for="export-resize-height">
      <span>Height</span>
      <input
        id="export-resize-height"
        type="number"
        min="1"
        max="100000"
        step="1"
        value={resizeHeight}
        disabled={disabled || running || !resizeEnabled}
        oninput={(event) => updateResize({ height: Number(event.currentTarget.value) })}
      />
    </label>
  </div>

  <div class="export-panel__contract">
    <strong>出力サイズ: {exportSizeLabel}</strong>
    <span>{sourceReplay ? "元ソースを再読み込みして書き出し" : "プレビュー由来の書き出し"}</span>
    <small>Preview / proxy は最終出力に使いません。</small>
  </div>

  {#if activeJob}
    <div class="export-panel__progress">
      <div class="export-panel__progressbar" aria-label="Export progress">
        <span style={`width: ${percent}%`}></span>
      </div>
      <small>{activeJob.completed} / {activeJob.total} · {activeJob.status}</small>
      {#if activeJob.message}
        <p class="muted">{activeJob.message}</p>
      {/if}
    </div>
  {:else}
    <p class="muted">No export running.</p>
  {/if}

  <div class="export-panel__actions">
    <button type="button" disabled={disabled || running} onclick={onStartExport}>Start export</button>
    <button type="button" disabled={!running || activeJob?.status === "cancelling"} onclick={onCancelExport}>
      {activeJob?.status === "cancelling" ? "Cancelling..." : "Cancel"}
    </button>
  </div>
</section>

