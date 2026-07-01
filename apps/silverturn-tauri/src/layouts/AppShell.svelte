<script lang="ts">
  import Filmstrip from "../components/Filmstrip.svelte";
  import ThumbnailGrid from "../components/ThumbnailGrid.svelte";
  import EditPanel from "../components/EditPanel.svelte";
  import ExportPanel from "../components/ExportPanel.svelte";
  import GpuStatusPanel from "../components/GpuStatusPanel.svelte";
  import Notifications from "../components/Notifications.svelte";
  import PreviewPane from "../components/PreviewPane.svelte";
  import ProjectPanel from "../components/ProjectPanel.svelte";
  import Preferences from "../components/Preferences.svelte";
  import HistogramPanel from "../components/HistogramPanel.svelte";
  import ReferenceMenu from "../components/reference/ReferenceMenu.svelte";
  import type {
    ColorMixMatrix,
    ExportRequest,
    ImageId,
    ImagePoint,
    ImageRect,
    InversionRegionEditMode,
    PreviewProxyResolution,
    RenderPreset,
    RetouchBrushSettings,
    WbDensityPolicy,
  } from "../types/domain";
  import type { SessionState } from "../stores/session";
  import { retouchOperationsForImage } from "../stores/retouch";
  import { exportProgressPercent } from "../stores/exportQueue";

  let {
    session,
    theme,
    onSetTheme,
    onCreatePreset,
    onOpenImages,
    onOpenFolder,
    onRefreshImages,
    onUndo,
    onRedo,
    onSelectImage,
    onRequestPreview,
    onProxyResolutionInput,
    onExposureInput,
    onNegativeInversionInput,
    onColorMixMatrixInput,
    onRenderPresetInput,
    onWbDensityPolicyInput,
    onInversionRegionsInput,
    onInversionRegionModeInput,
    onInversionRegionRectInput,
    onBrushSettingsInput,
    onSetCloneSource,
    onAddCloneOperation,
    onSelectRetouchOperation,
    onDeleteSelectedRetouchOperation,
    onExportSettingsInput,
    onStartExport,
    onCancelExport,
    onProjectPathInput,
    onSaveProject,
    onLoadProject,
    onNewProject,
    onVisibleThumbnails,
    onGridColumnsChange,
  }: {
    session: SessionState;
    theme: "dark" | "light";
    onSetTheme: (theme: "dark" | "light") => void;
    onCreatePreset: () => void;
    onOpenImages: () => void;
    onOpenFolder: () => void;
    onRefreshImages: () => void;
    onUndo: () => void;
    onRedo: () => void;
    onSelectImage: (imageId: ImageId) => void;
    onRequestPreview: () => void;
    onProxyResolutionInput: (proxyResolution: PreviewProxyResolution) => void;
    onExposureInput: (exposure: number) => void;
    onNegativeInversionInput: (enabled: boolean) => void;
    onColorMixMatrixInput: (matrix: ColorMixMatrix) => void;
    onRenderPresetInput: (preset: RenderPreset) => void;
    onWbDensityPolicyInput: (policy: WbDensityPolicy) => void;
    onInversionRegionsInput: (imageRegion: ImageRect, baseRegion: ImageRect) => void;
    onInversionRegionModeInput: (mode: InversionRegionEditMode) => void;
    onInversionRegionRectInput: (mode: Exclude<InversionRegionEditMode, "none">, rect: ImageRect) => void;
    onBrushSettingsInput: (settings: RetouchBrushSettings) => void;
    onSetCloneSource: (point: ImagePoint) => void;
    onAddCloneOperation: (target: ImagePoint) => void;
    onSelectRetouchOperation: (operationId: number) => void;
    onDeleteSelectedRetouchOperation: () => void;
    onExportSettingsInput: (
      settings: Omit<ExportRequest, "imageIds"> & { scope: "selected" | "all" },
    ) => void;
    onStartExport: () => void;
    onCancelExport: () => void;
    onProjectPathInput: (path: string) => void;
    onSaveProject: () => void;
    onLoadProject: () => void;
    onNewProject: () => void;
    onVisibleThumbnails: (imageIds: ImageId[]) => void;
    onGridColumnsChange: (columns: number) => void;
  } = $props();

  let selectedOperations = $derived(
    retouchOperationsForImage(session.retouchOperationsByImageId, session.selectedImageId),
  );
  let selectedCloneSource = $derived(
    session.selectedImageId === null ? undefined : session.cloneSources[session.selectedImageId],
  );
  let activeExportJob = $derived(
    session.exportQueue.activeJobId === null
      ? undefined
      : session.exportQueue.jobs[session.exportQueue.activeJobId],
  );
  let selectedThumbnailUrl = $derived(
    session.selectedImageId === null ||
      session.thumbnails[session.selectedImageId]?.status !== "ready"
      ? null
      : session.thumbnails[session.selectedImageId]?.url ?? null,
  );
  let workTitle = $derived(
    activeExportJob !== undefined
      ? activeExportJob.status === "cancelling"
        ? "書き出しを停止中"
        : "書き出し中"
      : session.previewStatus === "loading"
        ? "プレビュー生成中"
        : "",
  );
  let workDetail = $derived(
    activeExportJob !== undefined
      ? activeExportJob.message ?? `${activeExportJob.completed} / ${activeExportJob.total}`
      : session.previewStatus === "loading"
        ? session.status
        : "",
  );
  let workProgress = $derived(
    activeExportJob !== undefined ? exportProgressPercent(activeExportJob) : null,
  );
  let showWorkStatus = $derived(workTitle.length > 0);
  let loaderMode: "preview" | "task" = $derived(activeExportJob !== undefined ? "task" : "preview");
  let showLibrary = $state(true);
  let showInspector = $state(true);
  let showFilmstrip = $state(true);
  let previewZoom = $state(1);
  let preferencesOpen = $state(false);

  function folderOf(images: { path: string; missing?: boolean }[]): string {
    const path = images.find((image) => !image.missing)?.path ?? images[0]?.path ?? "";
    if (!path) return "";
    const index = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
    return index > 0 ? path.slice(0, index) : path;
  }
  function folderName(folder: string): string {
    if (!folder) return "";
    const index = Math.max(folder.lastIndexOf("/"), folder.lastIndexOf("\\"));
    return index >= 0 ? folder.slice(index + 1) : folder;
  }
  let currentFolder = $derived(folderOf(session.images));



  function setPreviewZoom(nextZoom: number) {
    previewZoom = Math.min(8, Math.max(1, Number.isFinite(nextZoom) ? nextZoom : 1));
  }

  function zoomOut() {
    setPreviewZoom(previewZoom / 1.25);
  }

  function zoomIn() {
    setPreviewZoom(previewZoom * 1.25);
  }
</script>

<div class="app-shell" class:hide-left={!showLibrary} class:hide-right={!showInspector} class:hide-filmstrip={!showFilmstrip}>
  <header class="app-shell__topbar">
    <div class="app-shell__brand" aria-label="SilverTurn">
      <span aria-hidden="true"></span>
    </div>
    <ReferenceMenu
      canUndo={session.canUndo}
      canRedo={session.canRedo}
      hasSelection={session.selectedImageId !== null}
      hasImages={session.images.length > 0}
      showLibrary={showLibrary}
      showInspector={showInspector}
      showFilmstrip={showFilmstrip}
      onOpenImages={onOpenImages}
      onOpenFolder={onOpenFolder}
      onRefreshImages={onRefreshImages}
      onSaveProject={onSaveProject}
      onLoadProject={onLoadProject}
      onNewProject={onNewProject}
      onUndo={onUndo}
      onRedo={onRedo}
      onCreatePreset={onCreatePreset}
      onOpenPreferences={() => (preferencesOpen = true)}
      onResetZoom={() => setPreviewZoom(1)}
      onRequestPreview={onRequestPreview}
      onToggleLibrary={() => (showLibrary = !showLibrary)}
      onToggleInspector={() => (showInspector = !showInspector)}
      onToggleFilmstrip={() => (showFilmstrip = !showFilmstrip)}
    />
    <div class="app-shell__zoom" aria-label="Preview zoom">
      <button type="button" aria-label="Zoom out" disabled={previewZoom <= 1} onclick={zoomOut}>−</button>
      <span>{Math.round(previewZoom * 100)}%</span>
      <button type="button" aria-label="Zoom in" disabled={previewZoom >= 8} onclick={zoomIn}>＋</button>
    </div>
    <div class="app-shell__actions">
      <button type="button" class="secondary-action" onclick={onRefreshImages}>更新</button>
      <button
        type="button"
        class="secondary-action"
        onclick={onRequestPreview}
        disabled={session.selectedImageId === null}
      >
        プレビュー
      </button>
    </div>
  </header>

  <aside class="app-shell__left">
    <div class="folder-access" aria-label="フォルダ">
      <button type="button" class="folder-access__open" onclick={onOpenFolder}>
        <span class="folder-access__icon" aria-hidden="true">
          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2Z" />
          </svg>
        </span>
        <span class="folder-access__text">
          <strong>フォルダを開く</strong>
          <small>{currentFolder ? folderName(currentFolder) : "フォルダ未選択"}</small>
        </span>
      </button>
      {#if currentFolder}
        <p class="folder-access__path" title={currentFolder}>{currentFolder}</p>
      {/if}
      <div class="folder-access__row">
        <button type="button" class="import-button" aria-label="画像を追加" onclick={onOpenImages}>画像を追加</button>
        <button
          type="button"
          class="import-button"
          aria-label="読み込みを更新"
          disabled={session.images.length === 0}
          onclick={onRefreshImages}
        >更新</button>
      </div>
      <p class="folder-access__count">{session.images.length} 枚の画像</p>
    </div>
    <ThumbnailGrid
      images={session.images}
      selectedImageId={session.selectedImageId}
      thumbnails={session.thumbnails}
      onSelect={onSelectImage}
      onVisibleImages={onVisibleThumbnails}
      onColumnsChange={onGridColumnsChange}
    />
  </aside>

  <main class="app-shell__center">
    <PreviewPane
      preview={session.preview}
      previewStatus={session.previewStatus}
      previewZoom={previewZoom}
      fallbackThumbnailUrl={selectedThumbnailUrl}
      status={session.status}
      showLoader={showWorkStatus}
      loaderTitle={workTitle}
      loaderDetail={workDetail}
      loaderProgress={workProgress}
      loaderMode={loaderMode}
      operations={selectedOperations}
      selectedRetouchOperationId={session.selectedRetouchOperationId}
      cloneSource={selectedCloneSource}
      brushSettings={session.brushSettings}
      imageRegion={session.imageRegion}
      baseRegion={session.baseRegion}
      inversionRegionEditMode={session.inversionRegionEditMode}
      disabled={session.selectedImageId === null}
      onSetCloneSource={onSetCloneSource}
      onAddCloneOperation={onAddCloneOperation}
      onSelectRetouchOperation={onSelectRetouchOperation}
      onInversionRegionRectInput={onInversionRegionRectInput}
    />
  </main>

  <aside class="app-shell__right">
    <div class="app-shell__right-stack">
      <EditPanel
        exposure={session.exposure}
        negativeInversion={session.negativeInversion}
        proxyResolution={session.proxyResolution}
        colorMixMatrix={session.colorMixMatrix}
        renderPreset={session.renderPreset}
        wbDensityPolicy={session.wbDensityPolicy}
        imageRegion={session.imageRegion}
        baseRegion={session.baseRegion}
        inversionRegionEditMode={session.inversionRegionEditMode}
        disabled={session.selectedImageId === null}
        brushSettings={session.brushSettings}
        selectedRetouchOperationId={session.selectedRetouchOperationId}
        onExposureInput={onExposureInput}
        onNegativeInversionInput={onNegativeInversionInput}
        onProxyResolutionInput={onProxyResolutionInput}
        onColorMixMatrixInput={onColorMixMatrixInput}
        onRenderPresetInput={onRenderPresetInput}
        onWbDensityPolicyInput={onWbDensityPolicyInput}
        onInversionRegionsInput={onInversionRegionsInput}
        onInversionRegionModeInput={onInversionRegionModeInput}
        onBrushSettingsInput={onBrushSettingsInput}
        onDeleteSelectedRetouchOperation={onDeleteSelectedRetouchOperation}
      />
      <section class="panel detail-panel" aria-label="Details">
        <header>詳細</header>
        <ProjectPanel
          projectPath={session.projectPath}
          projectDirty={session.projectDirty}
          disabled={false}
          onProjectPathInput={onProjectPathInput}
          onSaveProject={onSaveProject}
          onLoadProject={onLoadProject}
          onNewProject={onNewProject}
        />
        <GpuStatusPanel status={session.gpuStatus} />
        <ExportPanel
          settings={session.exportSettings}
          activeJob={activeExportJob}
          disabled={session.images.length === 0}
          onSettingsInput={onExportSettingsInput}
          onStartExport={onStartExport}
          onCancelExport={onCancelExport}
        />
      </section>
      <HistogramPanel previewUrl={session.preview?.url ?? null} />
    </div>
  </aside>

  <footer class="app-shell__filmstrip">
    <h2>プレビュー一覧</h2>
    <Filmstrip
      images={session.images}
      selectedImageId={session.selectedImageId}
      thumbnails={session.thumbnails}
      status={session.status}
      onSelect={onSelectImage}
    />
  </footer>

  <Notifications notifications={session.notifications} />

  <Preferences
    open={preferencesOpen}
    theme={theme}
    renderPreset={session.renderPreset}
    disabled={session.selectedImageId === null}
    onSetTheme={onSetTheme}
    onRenderPresetInput={onRenderPresetInput}
    onClose={() => (preferencesOpen = false)}
  />
</div>

<style>
  .folder-access {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 10px;
  }
  .folder-access__open {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 12px 14px;
    border-radius: 14px;
    border: 1px solid var(--st-glass-border);
    background: var(--st-glass-bg);
    color: var(--st-text);
    cursor: pointer;
    text-align: left;
    box-shadow: inset 0 1px 1px var(--st-glass-highlight), 0 6px 18px rgba(0, 0, 0, 0.16);
    transition: background 0.25s var(--st-ease), transform 0.1s ease;
  }
  .folder-access__open:hover { background: var(--st-glass-bg-strong); }
  .folder-access__open:active { transform: scale(0.99); }
  .folder-access__icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 36px;
    height: 36px;
    border-radius: 10px;
    color: var(--st-accent);
    background: var(--st-track);
  }
  .folder-access__text { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .folder-access__text strong { font-size: 14px; font-weight: 600; letter-spacing: 0.02em; }
  .folder-access__text small { font-size: 12px; color: var(--st-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .folder-access__path {
    margin: 0;
    font-size: 11px;
    color: var(--st-subtle);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }
  .folder-access__row { display: flex; gap: 8px; }
  .folder-access__row .import-button { flex: 1; }
  .folder-access__count { margin: 0; font-size: 11px; color: var(--st-subtle); }
</style>






