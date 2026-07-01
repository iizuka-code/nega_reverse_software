<script lang="ts">
  import type {
    ImagePoint,
    ImageRect,
    InversionRegionEditMode,
    PreviewReadyEvent,
    RetouchBrushSettings,
    RetouchOperation,
  } from "../types/domain";
  import {
    createPreviewTransform,
    imageRadiusToScreenRadius,
    imageRectFromPoints,
    imageRectToScreenRect,
    imageToScreenPoint,
    screenToImagePoint,
  } from "../stores/previewTransform";
  import { hitTestRetouchOperation } from "../stores/retouch";
  import ReferenceLoader7 from "./reference/ReferenceLoader7.svelte";
  import ReferenceLoader3 from "./reference/ReferenceLoader3.svelte";

  let {
    preview,
    previewStatus,
    previewZoom,
    fallbackThumbnailUrl,
    status,
    showLoader = false,
    loaderTitle = "読み込み中",
    loaderDetail = "",
    loaderProgress = null,
    loaderMode = "preview",
    operations,
    selectedRetouchOperationId,
    cloneSource,
    brushSettings,
    imageRegion,
    baseRegion,
    inversionRegionEditMode,
    disabled,
    onSetCloneSource,
    onAddCloneOperation,
    onSelectRetouchOperation,
    onInversionRegionRectInput,
  }: {
    preview: PreviewReadyEvent | null;
    previewStatus: "idle" | "loading" | "ready" | "error";
    previewZoom: number;
    fallbackThumbnailUrl: string | null;
    status: string;
    showLoader?: boolean;
    loaderTitle?: string;
    loaderDetail?: string;
    loaderProgress?: number | null;
    loaderMode?: "preview" | "task";
    operations: RetouchOperation[];
    selectedRetouchOperationId: number | null;
    cloneSource: ImagePoint | undefined;
    brushSettings: RetouchBrushSettings;
    imageRegion: ImageRect;
    baseRegion: ImageRect;
    inversionRegionEditMode: InversionRegionEditMode;
    disabled: boolean;
    onSetCloneSource: (point: ImagePoint) => void | Promise<void>;
    onAddCloneOperation: (target: ImagePoint) => void | Promise<void>;
    onSelectRetouchOperation: (operationId: number) => void | Promise<void>;
    onInversionRegionRectInput: (
      mode: Exclude<InversionRegionEditMode, "none">,
      rect: ImageRect,
    ) => void | Promise<void>;
  } = $props();

  let frameElement: HTMLDivElement | null = $state(null);
  let frameWidth = $state(0);
  let frameHeight = $state(0);
  let cursorPoint: ImagePoint | null = $state(null);
  let regionDragStart: ImagePoint | null = $state(null);
  let regionDragCurrent: ImagePoint | null = $state(null);

  // Loader lifecycle: keep the loader on screen briefly after work finishes so
  // its completion (checkmark) motion can play before it fades out.
  let loaderPhase = $state<"idle" | "loading" | "done">("idle");
  let loaderActiveMode = $state<"preview" | "task">("preview");
  let prevShowLoader = false;
  let doneTimer: number | null = null;
  $effect(() => {
    const loading = showLoader;
    const mode = loaderMode;
    const currentStatus = previewStatus;
    if (loading && !prevShowLoader) {
      if (doneTimer !== null) {
        clearTimeout(doneTimer);
        doneTimer = null;
      }
      loaderActiveMode = mode;
      loaderPhase = "loading";
    } else if (loading) {
      loaderActiveMode = mode;
    } else if (!loading && prevShowLoader) {
      if (currentStatus === "error") {
        loaderPhase = "idle";
      } else {
        loaderPhase = "done";
        if (doneTimer !== null) {
          clearTimeout(doneTimer);
        }
        doneTimer = window.setTimeout(() => {
          loaderPhase = "idle";
          doneTimer = null;
        }, 1300);
      }
    }
    prevShowLoader = loading;
  });
  let loaderVisible = $derived(loaderPhase !== "idle");

  let naturalWidth = $derived(Math.max(1, preview?.width ?? 3));
  let naturalHeight = $derived(Math.max(1, preview?.height ?? 2));
  let isRegionMode = $derived(inversionRegionEditMode !== "none");

  let transform = $derived(
    createPreviewTransform(
      {
        left: 0,
        top: 0,
        width: Math.max(1, frameWidth),
        height: Math.max(1, frameHeight),
      },
      naturalWidth,
      naturalHeight,
      previewZoom,
    ),
  );

  let imageStyle = $derived(
    `left: ${transform.image.left}px; top: ${transform.image.top}px; width: ${transform.image.width}px; height: ${transform.image.height}px;`,
  );

  let regionDraftRect = $derived(
    regionDragStart && regionDragCurrent
      ? imageRectFromPoints(regionDragStart, regionDragCurrent)
      : null,
  );

  function pointerToImagePoint(event: PointerEvent): ImagePoint {
    const rect = frameElement?.getBoundingClientRect();
    const point = rect
      ? { x: event.clientX - rect.left, y: event.clientY - rect.top }
      : { x: event.offsetX, y: event.offsetY };
    return screenToImagePoint(transform, point);
  }

  async function commitRegionDrag(event: PointerEvent) {
    if (!regionDragStart || inversionRegionEditMode === "none") {
      return;
    }
    const rect = imageRectFromPoints(regionDragStart, pointerToImagePoint(event));
    regionDragStart = null;
    regionDragCurrent = null;
    cursorPoint = null;
    await onInversionRegionRectInput(inversionRegionEditMode, rect);
  }

  async function handlePointerDown(event: PointerEvent) {
    if (disabled || event.button !== 0) {
      return;
    }
    const point = pointerToImagePoint(event);
    event.preventDefault();
    if (isRegionMode) {
      regionDragStart = point;
      regionDragCurrent = point;
      cursorPoint = null;
      frameElement?.setPointerCapture(event.pointerId);
      return;
    }
    if (event.altKey) {
      await onSetCloneSource(point);
      return;
    }
    const hit = hitTestRetouchOperation(operations, point);
    if (hit !== null) {
      await onSelectRetouchOperation(hit.id);
      return;
    }
    if (cloneSource !== undefined) {
      await onAddCloneOperation(point);
    }
  }

  function handlePointerMove(event: PointerEvent) {
    if (disabled) {
      cursorPoint = null;
      regionDragStart = null;
      regionDragCurrent = null;
      return;
    }
    const point = pointerToImagePoint(event);
    if (regionDragStart) {
      regionDragCurrent = point;
      return;
    }
    cursorPoint = isRegionMode ? null : point;
  }
</script>

<section class="preview-pane" aria-label="Preview">
  <div
    class="preview-pane__frame"
    class:region-mode={isRegionMode}
    role="application"
    aria-label={isRegionMode ? "Inversion region preview canvas" : "Retouch preview canvas"}
    bind:this={frameElement}
    bind:clientWidth={frameWidth}
    bind:clientHeight={frameHeight}
    onpointerdown={handlePointerDown}
    onpointermove={handlePointerMove}
    onpointerup={commitRegionDrag}
    onpointercancel={() => {
      regionDragStart = null;
      regionDragCurrent = null;
    }}
    onpointerleave={() => {
      if (!regionDragStart) {
        cursorPoint = null;
      }
    }}
  >
    <div class="preview-pane__image" style={imageStyle}>
      {#if preview}
        <div class="preview-pane__asset">
          <img src={preview.url} alt="Preview" />
        </div>
      {:else if fallbackThumbnailUrl}
        <div class="preview-pane__asset preview-pane__asset--fallback">
          <img src={fallbackThumbnailUrl} alt="Thumbnail fallback" />
          <div class:error={previewStatus === "error"} class="preview-pane__fallback-status">
            {#if previewStatus === "loading"}
              高品質プレビュー生成中
            {:else if previewStatus === "error"}
              プレビュー生成に失敗しました
            {:else}
              サムネイルを表示中
            {/if}
            <small>{status}</small>
          </div>
        </div>
      {:else}
        <div class:error={previewStatus === "error"} class="preview-pane__empty">
          {#if previewStatus === "loading"}
            プレビュー生成中
          {:else if previewStatus === "error"}
            プレビュー生成に失敗しました
            <small>{status}</small>
          {:else}
            写真
          {/if}
        </div>
      {/if}
    </div>

    <svg class="preview-pane__overlay" width={frameWidth} height={frameHeight} aria-hidden="true">
      {#if isRegionMode}
        {@const imageRect = imageRectToScreenRect(transform, imageRegion)}
        {@const baseRect = imageRectToScreenRect(transform, baseRegion)}
        <g class="region-overlay region-overlay--image" class:active={inversionRegionEditMode === "image"}>
          <rect x={imageRect.left} y={imageRect.top} width={imageRect.width} height={imageRect.height} />
          <text x={imageRect.left + 8} y={imageRect.top + 18}>像領域</text>
        </g>
        <g class="region-overlay region-overlay--base" class:active={inversionRegionEditMode === "base"}>
          <rect x={baseRect.left} y={baseRect.top} width={baseRect.width} height={baseRect.height} />
          <text x={baseRect.left + 8} y={baseRect.top + 18}>ベース</text>
        </g>
        {#if regionDraftRect}
          {@const draftRect = imageRectToScreenRect(transform, regionDraftRect)}
          <g class="region-overlay region-overlay--draft">
            <rect x={draftRect.left} y={draftRect.top} width={draftRect.width} height={draftRect.height} />
          </g>
        {/if}
      {/if}

      {#if !isRegionMode && cloneSource}
        {@const source = imageToScreenPoint(transform, cloneSource)}
        <g class="retouch-marker retouch-marker--source">
          <circle cx={source.x} cy={source.y} r="6" />
          <path d={`M ${source.x - 10} ${source.y} H ${source.x + 10} M ${source.x} ${source.y - 10} V ${source.y + 10}`} />
        </g>
      {/if}

      {#if !isRegionMode}
        {#each operations as operation}
          {@const source = imageToScreenPoint(transform, operation.source)}
          {@const target = imageToScreenPoint(transform, operation.target)}
          {@const radius = imageRadiusToScreenRadius(transform, operation.radius)}
          <g
            class:selected={operation.id === selectedRetouchOperationId}
            class:disabled-operation={!operation.enabled}
            class="retouch-operation"
          >
            <line x1={source.x} y1={source.y} x2={target.x} y2={target.y} />
            <circle class="retouch-operation__source" cx={source.x} cy={source.y} r="4" />
            <circle class="retouch-operation__target" cx={target.x} cy={target.y} r={radius} />
            <circle class="retouch-operation__center" cx={target.x} cy={target.y} r="3" />
          </g>
        {/each}
      {/if}

      {#if cursorPoint}
        {@const cursor = imageToScreenPoint(transform, cursorPoint)}
        {@const cursorRadius = imageRadiusToScreenRadius(transform, brushSettings.radius)}
        <g class="retouch-cursor">
          <circle cx={cursor.x} cy={cursor.y} r={cursorRadius} />
        </g>
      {/if}
    </svg>
    {#if loaderVisible}
      <div class="preview-loader-overlay" aria-live="polite" aria-label={loaderTitle}>
        {#if loaderActiveMode === "task"}
          <ReferenceLoader3
            title={loaderTitle}
            description={loaderDetail || status}
            progress={loaderProgress}
            done={loaderPhase === "done"}
          />
        {:else}
          <ReferenceLoader7
            title={loaderTitle}
            description={loaderDetail || status}
            progress={loaderProgress}
            done={loaderPhase === "done"}
          />
        {/if}
      </div>
    {/if}
  </div>
</section>
