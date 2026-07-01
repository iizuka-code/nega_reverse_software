<script lang="ts">
  import { onMount } from "svelte";
  import AppShell from "./layouts/AppShell.svelte";
  import {
    createClearedRuntimeWorkState,
    createInitialEditRevisionMap,
    createInitialSession,
    reconcileEditRevisionMap,
    type SessionState,
  } from "./stores/session";
  import {
    cachedPreviewForIdentity,
    previewFailedStatusLabel,
    previewStatusLabel,
    removePreviewCacheForImage,
    shouldAcceptPreviewEvent,
    shouldAcceptPreviewFailedEvent,
    storePreviewInCache,
  } from "./stores/preview";
  import {
    onExportCancelled,
    onExportCompleted,
    onExportFailed,
    onExportProgress,
    onExportStarted,
    onPreviewFailed,
    onPreviewReady,
    onThumbnailFailed,
    onThumbnailReady,
  } from "./bridge/tauri";
  import {
    DEFAULT_RENDER_PRESET,
    DEFAULT_WB_DENSITY_POLICY,
  } from "./types/domain";
  import {
    addImageCloneOperation,
    cancelImageExport,
    createNewImageProject,
    deleteImageRetouchOperation,
    getImageGpuStatus,
    listImageRetouchOperations,
    loadImageProject,
    loadImagesFromDialog,
    loadImagesFromFolderDialog,
    refreshImageList,
    requestImageThumbnails,
    requestImagePreview,
    selectImageRetouchOperation,
    selectImageById,
    setImageCloneSource,
    setImageColorMixMatrix,
    setImageExposure,
    setImageInversionRegions,
    setLoadedSetNegativeInversion,
    setImageRenderPreset,
    setImageWbDensityPolicy,
    saveImageProject,
    redoImageEditState,
    startImageExport,
    undoImageEditState,
  } from "./services/imageService";
  import {
    applyThumbnailFailedEvent,
    applyThumbnailReadyEvent,
    createLoadingThumbnailState,
    missingThumbnailIds,
  } from "./stores/thumbnails";
  import {
    applyExportCancelled,
    applyExportCancelRequested,
    applyExportCompleted,
    applyExportFailed,
    applyExportProgress,
    applyExportStarted,
    createQueuedExportJobState,
  } from "./stores/exportQueue";
  import {
    createNotification,
    notificationFromError,
    pushNotification,
  } from "./stores/notifications";
  import {
    projectExportSettingsToSession,
    projectRecipesToMaps,
    sessionExportSettingsToProject,
  } from "./stores/project";
  import {
    filterAvailableImageIds,
    firstAvailableImageId,
    isImageAvailable,
  } from "./stores/images";
  import { removeOperation, replaceOperation } from "./stores/retouch";
  import { selectImageForKey } from "./stores/virtualScroll";
  import type {
    ColorMixMatrix,
    EditHistoryState,
    ExportRequest,
    ImageId,
    ImagePoint,
    ImageRect,
    InversionRegionEditMode,
    PreviewFailedEvent,
    PreviewProxyResolution,
    PreviewReadyEvent,
    RenderPreset,
    RetouchBrushSettings,
    WbDensityPolicy,
  } from "./types/domain";
  import {
    createDefaultBaseRegion,
    createDefaultImageRegion,
    createIdentityColorMixMatrix,
  } from "./stores/session";

  let session: SessionState = $state(createInitialSession());

  function resolveInitialTheme(): "dark" | "light" {
    try {
      const saved = localStorage.getItem("st-theme");
      if (saved === "dark" || saved === "light") {
        return saved;
      }
    } catch {
      // localStorage may be unavailable; fall back to system preference.
    }
    if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
      return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
    }
    return "dark";
  }
  let theme = $state<"dark" | "light">(resolveInitialTheme());
  $effect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.style.colorScheme = theme;
    try {
      localStorage.setItem("st-theme", theme);
    } catch {
      // Persistence is best-effort.
    }
  });
  function handleSetTheme(next: "dark" | "light") {
    theme = next;
  }
  function handleCreatePreset() {
    session = {
      ...session,
      notifications: pushNotification(
        session.notifications,
        createNotification("info", "プリセットの作成", "プリセット作成機能は準備中です。"),
      ),
    };
  }

  let exposureDebounce: ReturnType<typeof setTimeout> | null = null;
  let backgroundPreviewQueue: ImageId[] = [];
  let backgroundPreviewActive: ImageId | null = null;
  let backgroundPreviewAfterCurrentImageId: ImageId | null = null;
  let backgroundPreviewGeneration = 0;

  function stopBackgroundPreviewQueue() {
    backgroundPreviewGeneration += 1;
    backgroundPreviewQueue = [];
    backgroundPreviewActive = null;
    backgroundPreviewAfterCurrentImageId = null;
  }

  function previewEventMatchesCurrentIdentity(event: PreviewReadyEvent | PreviewFailedEvent) {
    return (
      event.editRevision === (session.editRevisionByImageId[event.imageId] ?? 1) &&
      event.previewSize === "fit" &&
      (event.proxyResolution ?? "auto") === session.proxyResolution
    );
  }

  function enqueueBackgroundProcessedPreviews(seedImageId: ImageId) {
    backgroundPreviewGeneration += 1;
    const generation = backgroundPreviewGeneration;
    backgroundPreviewActive = null;
    backgroundPreviewQueue = filterAvailableImageIds(
      session.images,
      session.images.map((image) => image.id),
    ).filter(
      (imageId) =>
        imageId !== seedImageId && (session.negativeInversionByImageId[imageId] ?? false),
    );
    void requestNextBackgroundProcessedPreview(generation);
  }

  async function requestNextBackgroundProcessedPreview(generation = backgroundPreviewGeneration) {
    if (generation !== backgroundPreviewGeneration || backgroundPreviewActive !== null) {
      return;
    }
    while (backgroundPreviewQueue.length > 0) {
      const imageId = backgroundPreviewQueue.shift() ?? null;
      if (imageId === null) {
        return;
      }
      if (cachedPreviewForImage(imageId) !== null) {
        continue;
      }
      backgroundPreviewActive = imageId;
      try {
        const request = await requestImagePreview(imageId, "fit", session.proxyResolution);
        if (generation !== backgroundPreviewGeneration) {
          return;
        }
        session = {
          ...session,
          editRevisionByImageId: {
            ...session.editRevisionByImageId,
            [imageId]: request.editRevision,
          },
          status: `Background preview queued #${imageId}`,
        };
      } catch (error) {
        if (generation !== backgroundPreviewGeneration) {
          return;
        }
        backgroundPreviewActive = null;
        session = { ...session, status: String(error) };
        continue;
      }
      return;
    }
  }

  function finishBackgroundPreviewIfActive(imageId: ImageId) {
    if (backgroundPreviewActive !== imageId) {
      return;
    }
    backgroundPreviewActive = null;
    void requestNextBackgroundProcessedPreview(backgroundPreviewGeneration);
  }

  async function refreshGpuStatus() {
    try {
      const gpuStatus = await getImageGpuStatus();
      session = { ...session, gpuStatus };
    } catch {
      // GPU diagnostics must never block preview/export UI updates.
    }
  }

  function cachedPreviewForImage(imageId: ImageId) {
    return cachedPreviewForIdentity(session.previewCache, {
      imageId,
      editRevision: session.editRevisionByImageId[imageId] ?? 1,
      previewSize: "fit",
      proxyResolution: session.proxyResolution,
    });
  }

  function previewCacheInvalidatedForImage(imageId: ImageId) {
    return removePreviewCacheForImage(session.previewCache, imageId);
  }
  async function openImages() {
    stopBackgroundPreviewQueue();
    try {
      const images = await loadImagesFromDialog();
      const selectedImageId = firstAvailableImageId(images);
      session = {
        ...session,
        images,
        selectedImageId,
        ...createClearedRuntimeWorkState(),
        currentEditRevision: 1,
        editRevisionByImageId: createInitialEditRevisionMap(images),
        exposureByImageId: {},
        negativeInversionByImageId: {},
        negativeInversion: false,
        imageRegionByImageId: {},
        imageRegion: createDefaultImageRegion(),
        baseRegionByImageId: {},
        baseRegion: createDefaultBaseRegion(),
        inversionRegionEditMode: "none",
        renderPreset: DEFAULT_RENDER_PRESET,
        renderPresetByImageId: {},
        wbDensityPolicy: DEFAULT_WB_DENSITY_POLICY,
        wbDensityPolicyByImageId: {},
        colorMixMatrixByImageId: {},
        colorMixMatrix: createIdentityColorMixMatrix(),
        cloneSources: {},
        retouchOperationsByImageId: {},
        selectedRetouchOperationId: null,
        projectDirty: true,
        canUndo: false,
        canRedo: false,
        status: `Images: ${images.length}`,
      };
      if (selectedImageId !== null) {
        await handleSelectImage(selectedImageId);
      }
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }


  async function openImageFolder() {
    stopBackgroundPreviewQueue();
    try {
      const images = await loadImagesFromFolderDialog();
      const selectedImageId = firstAvailableImageId(images);
      session = {
        ...session,
        images,
        selectedImageId,
        ...createClearedRuntimeWorkState(),
        currentEditRevision: 1,
        editRevisionByImageId: createInitialEditRevisionMap(images),
        exposureByImageId: {},
        negativeInversionByImageId: {},
        negativeInversion: false,
        imageRegionByImageId: {},
        imageRegion: createDefaultImageRegion(),
        baseRegionByImageId: {},
        baseRegion: createDefaultBaseRegion(),
        inversionRegionEditMode: "none",
        renderPreset: DEFAULT_RENDER_PRESET,
        renderPresetByImageId: {},
        wbDensityPolicy: DEFAULT_WB_DENSITY_POLICY,
        wbDensityPolicyByImageId: {},
        colorMixMatrixByImageId: {},
        colorMixMatrix: createIdentityColorMixMatrix(),
        cloneSources: {},
        retouchOperationsByImageId: {},
        selectedRetouchOperationId: null,
        projectDirty: true,
        canUndo: false,
        canRedo: false,
        status: `Folder images: ${images.length}`,
      };
      if (selectedImageId !== null) {
        await handleSelectImage(selectedImageId);
      }
    } catch (error) {
      session = {
        ...session,
        previewStatus: "error",
        status: String(error),
        notifications: pushNotification(
          session.notifications,
          typeof error === "object" && error !== null && "message" in error
            ? notificationFromError(error as { code: string; message: string; detail?: string })
            : createNotification("error", String(error)),
        ),
      };
    }
  }
  async function refreshImages() {
    stopBackgroundPreviewQueue();
    try {
      const images = await refreshImageList();
      const selectedImageId =
        session.selectedImageId !== null &&
        images.some(
          (image) => image.id === session.selectedImageId && isImageAvailable(image),
        )
          ? session.selectedImageId
          : firstAvailableImageId(images);
      session = {
        ...session,
        images,
        selectedImageId,
        previewStatus: "idle",
        editRevisionByImageId: reconcileEditRevisionMap(images, session.editRevisionByImageId),
        previewCache: {},
        status: `Images: ${images.length}`,
      };
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  async function handleSelectImage(imageId: ImageId) {
    try {
      const image = session.images.find((record) => record.id === imageId);
      if (!isImageAvailable(image)) {
        session = {
          ...session,
          selectedImageId: imageId,
          preview: null,
          pendingPreview: null,
          previewStatus: "error",
          status: `Image #${imageId} is missing`,
        };
        return;
      }
      await selectImageById(imageId);
      const cachedPreview = cachedPreviewForImage(imageId);
      session = {
        ...session,
        selectedImageId: imageId,
        preview: cachedPreview,
        pendingPreview: null,
        previewStatus: cachedPreview === null ? "idle" : "ready",
        exposure: session.exposureByImageId[imageId] ?? 0,
        negativeInversion: session.negativeInversionByImageId[imageId] ?? false,
        imageRegion: session.imageRegionByImageId[imageId] ?? createDefaultImageRegion(),
        baseRegion: session.baseRegionByImageId[imageId] ?? createDefaultBaseRegion(),
        renderPreset: session.renderPresetByImageId[imageId] ?? DEFAULT_RENDER_PRESET,
        wbDensityPolicy: session.wbDensityPolicyByImageId[imageId] ?? DEFAULT_WB_DENSITY_POLICY,
        colorMixMatrix:
          session.colorMixMatrixByImageId[imageId] ?? createIdentityColorMixMatrix(),
        selectedRetouchOperationId: null,
        status: cachedPreview === null ? `Selected #${imageId}` : `Cached preview #${imageId}`,
      };

      // Keep the current preview on the fastest path. Retouch metadata and
      // thumbnails can arrive after the visible preview request has started.
      if (cachedPreview === null) {
        await handleRequestPreview();
      }
      void listImageRetouchOperations(imageId)
        .then((operations) => {
          if (session.selectedImageId !== imageId) {
            return;
          }
          session = {
            ...session,
            retouchOperationsByImageId: {
              ...session.retouchOperationsByImageId,
              [imageId]: operations,
            },
          };
        })
        .catch((error) => {
          if (session.selectedImageId === imageId) {
            session = { ...session, status: String(error) };
          }
        });

      void requestVisibleThumbnails([imageId]);
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }
  async function handleRequestPreview() {
    const imageId = session.selectedImageId;
    if (imageId === null) {
      return;
    }
    const cachedPreview = cachedPreviewForImage(imageId);
    if (cachedPreview !== null) {
      session = {
        ...session,
        preview: cachedPreview,
        pendingPreview: null,
        previewStatus: "ready",
        status: `Cached preview #${imageId}`,
      };
      return;
    }
    try {
      const request = await requestImagePreview(imageId, "fit", session.proxyResolution);
      if (request.cachedUrl !== undefined && request.cachedUrl !== null) {
        const preview: PreviewReadyEvent = {
          imageId: request.imageId,
          editRevision: request.editRevision,
          previewSize: request.previewSize,
          proxyResolution: request.proxyResolution,
          previewJobId: request.previewJobId,
          url: request.cachedUrl,
          width: request.cachedWidth ?? null,
          height: request.cachedHeight ?? null,
        };
        session = {
          ...session,
          currentEditRevision: request.editRevision,
          editRevisionByImageId: {
            ...session.editRevisionByImageId,
            [imageId]: request.editRevision,
          },
          preview,
          pendingPreview: null,
          previewCache: storePreviewInCache(session.previewCache, preview),
          previewStatus: "ready",
          status: `Preview cache hit #${imageId}`,
        };
        if (backgroundPreviewAfterCurrentImageId === imageId) {
          backgroundPreviewAfterCurrentImageId = null;
          enqueueBackgroundProcessedPreviews(imageId);
        }
        finishBackgroundPreviewIfActive(imageId);
        return;
      }
      session = {
        ...session,
        currentEditRevision: request.editRevision,
        editRevisionByImageId: {
          ...session.editRevisionByImageId,
          [imageId]: request.editRevision,
        },
        pendingPreview: request,
        previewStatus: "loading",
        status: `Preview requested job ${request.previewJobId}`,
      };
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }
  async function handleProxyResolutionInput(proxyResolution: PreviewProxyResolution) {
    stopBackgroundPreviewQueue();
    const selectedImageId = session.selectedImageId;
    session = {
      ...session,
      proxyResolution,
      previewStatus: selectedImageId === null ? "idle" : "loading",
      status: `Preview proxy ${proxyResolution}`,
    };
    if (selectedImageId !== null) {
      backgroundPreviewAfterCurrentImageId = session.negativeInversion ? selectedImageId : null;
      await handleRequestPreview();
    }
  }

  async function applyEditHistoryState(history: EditHistoryState, status: string) {
    stopBackgroundPreviewQueue();
    const maps = projectRecipesToMaps(history.recipes);
    const selectedImageId = session.selectedImageId;
    const exposure = selectedImageId === null ? 0 : maps.exposureByImageId[selectedImageId] ?? 0;
    const negativeInversion =
      selectedImageId === null ? false : maps.negativeInversionByImageId[selectedImageId] ?? false;
    const imageRegion =
      selectedImageId === null
        ? createDefaultImageRegion()
        : maps.imageRegionByImageId[selectedImageId] ?? createDefaultImageRegion();
    const baseRegion =
      selectedImageId === null
        ? createDefaultBaseRegion()
        : maps.baseRegionByImageId[selectedImageId] ?? createDefaultBaseRegion();
    const renderPreset =
      selectedImageId === null
        ? DEFAULT_RENDER_PRESET
        : maps.renderPresetByImageId[selectedImageId] ?? DEFAULT_RENDER_PRESET;
    const wbDensityPolicy =
      selectedImageId === null
        ? DEFAULT_WB_DENSITY_POLICY
        : maps.wbDensityPolicyByImageId[selectedImageId] ?? DEFAULT_WB_DENSITY_POLICY;
    const colorMixMatrix =
      selectedImageId === null
        ? createIdentityColorMixMatrix()
        : maps.colorMixMatrixByImageId[selectedImageId] ?? createIdentityColorMixMatrix();

    session = {
      ...session,
      exposureByImageId: maps.exposureByImageId,
      exposure,
      negativeInversionByImageId: maps.negativeInversionByImageId,
      negativeInversion,
      imageRegionByImageId: maps.imageRegionByImageId,
      imageRegion,
      baseRegionByImageId: maps.baseRegionByImageId,
      baseRegion,
      renderPresetByImageId: maps.renderPresetByImageId,
      renderPreset,
      wbDensityPolicyByImageId: maps.wbDensityPolicyByImageId,
      wbDensityPolicy,
      colorMixMatrixByImageId: maps.colorMixMatrixByImageId,
      colorMixMatrix,
      cloneSources: maps.cloneSources,
      retouchOperationsByImageId: maps.retouchOperationsByImageId,
      selectedRetouchOperationId: null,
      thumbnails: {},
      previewCache: {},
      preview: null,
      pendingPreview: null,
      previewStatus: selectedImageId === null ? "idle" : "loading",
      projectDirty: history.isDirty,
      canUndo: history.canUndo,
      canRedo: history.canRedo,
      status,
    };

    if (selectedImageId !== null) {
      await handleRequestPreview();
      await requestVisibleThumbnails([selectedImageId]);
    }
  }

  async function handleUndoEditState() {
    try {
      const history = await undoImageEditState();
      await applyEditHistoryState(history, "Undo applied");
    } catch (error) {
      session = { ...session, status: String(error) };
    }
  }

  async function handleRedoEditState() {
    try {
      const history = await redoImageEditState();
      await applyEditHistoryState(history, "Redo applied");
    } catch (error) {
      session = { ...session, status: String(error) };
    }
  }
  function handleExposureInput(exposure: number) {
    session = { ...session, exposure, status: `Exposure ${exposure.toFixed(2)}` };
    if (exposureDebounce !== null) {
      clearTimeout(exposureDebounce);
    }
    exposureDebounce = setTimeout(async () => {
      const imageId = session.selectedImageId;
      if (imageId === null) {
        return;
      }
    try {
      const editRevision = await setImageExposure(imageId, exposure);
      session = {
        ...session,
        currentEditRevision: editRevision,
        editRevisionByImageId: {
          ...session.editRevisionByImageId,
          [imageId]: editRevision,
        },
        previewCache: previewCacheInvalidatedForImage(imageId),
        exposureByImageId: {
          ...session.exposureByImageId,
          [imageId]: exposure,
        },
        previewStatus: "loading",
          thumbnails: {
            ...session.thumbnails,
            [imageId]: { status: "idle", editRevision },
        },
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        status: `Exposure applied rev ${editRevision}`,
      };
        await handleRequestPreview();
        await requestVisibleThumbnails([imageId]);
      } catch (error) {
        session = { ...session, previewStatus: "error", status: String(error) };
      }
    }, 160);
  }

  async function handleNegativeInversionInput(enabled: boolean) {
    const imageId = session.selectedImageId;
    if (imageId === null) {
      return;
    }
    try {
      stopBackgroundPreviewQueue();
      const updates = await setLoadedSetNegativeInversion(enabled);
      const editRevisionByImageId = { ...session.editRevisionByImageId };
      const negativeInversionByImageId = { ...session.negativeInversionByImageId };
      const thumbnails = { ...session.thumbnails };
      for (const update of updates) {
        editRevisionByImageId[update.imageId] = update.editRevision;
        negativeInversionByImageId[update.imageId] = enabled;
        thumbnails[update.imageId] = { status: "idle", editRevision: update.editRevision };
      }
      const currentEditRevision = editRevisionByImageId[imageId] ?? session.currentEditRevision;
      backgroundPreviewAfterCurrentImageId = enabled ? imageId : null;
      session = {
        ...session,
        currentEditRevision,
        editRevisionByImageId,
        previewCache: {},
        negativeInversion: enabled,
        negativeInversionByImageId,
        thumbnails,
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        previewStatus: "loading",
        status: enabled
          ? `Negative inversion queued for ${updates.length} images`
          : `Negative inversion disabled for ${updates.length} images`,
      };
      await handleRequestPreview();
      await requestVisibleThumbnails([imageId]);
    } catch (error) {
      stopBackgroundPreviewQueue();
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  async function handleRenderPresetInput(preset: RenderPreset) {
    const imageId = session.selectedImageId;
    if (imageId === null) {
      return;
    }
    try {
      const editRevision = await setImageRenderPreset(imageId, preset);
      session = {
        ...session,
        currentEditRevision: editRevision,
        editRevisionByImageId: {
          ...session.editRevisionByImageId,
          [imageId]: editRevision,
        },
        previewCache: previewCacheInvalidatedForImage(imageId),
        renderPreset: preset,
        renderPresetByImageId: {
          ...session.renderPresetByImageId,
          [imageId]: preset,
        },
        thumbnails: {
          ...session.thumbnails,
          [imageId]: { status: "idle", editRevision },
        },
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        previewStatus: "loading",
        status: `Render preset applied rev ${editRevision}`,
      };
      await handleRequestPreview();
      await requestVisibleThumbnails([imageId]);
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  async function handleWbDensityPolicyInput(policy: WbDensityPolicy) {
    const imageId = session.selectedImageId;
    if (imageId === null) {
      return;
    }
    try {
      const editRevision = await setImageWbDensityPolicy(imageId, policy);
      session = {
        ...session,
        currentEditRevision: editRevision,
        editRevisionByImageId: {
          ...session.editRevisionByImageId,
          [imageId]: editRevision,
        },
        previewCache: previewCacheInvalidatedForImage(imageId),
        wbDensityPolicy: policy,
        wbDensityPolicyByImageId: {
          ...session.wbDensityPolicyByImageId,
          [imageId]: policy,
        },
        thumbnails: {
          ...session.thumbnails,
          [imageId]: { status: "idle", editRevision },
        },
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        previewStatus: "loading",
        status: `WB density policy applied rev ${editRevision}`,
      };
      await handleRequestPreview();
      await requestVisibleThumbnails([imageId]);
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }
  async function handleColorMixMatrixInput(matrix: ColorMixMatrix) {
    const imageId = session.selectedImageId;
    if (imageId === null) {
      return;
    }
    try {
      const editRevision = await setImageColorMixMatrix(imageId, matrix);
      session = {
        ...session,
        currentEditRevision: editRevision,
        editRevisionByImageId: {
          ...session.editRevisionByImageId,
          [imageId]: editRevision,
        },
        previewCache: previewCacheInvalidatedForImage(imageId),
        colorMixMatrix: matrix,
        colorMixMatrixByImageId: {
          ...session.colorMixMatrixByImageId,
          [imageId]: matrix,
        },
        thumbnails: {
          ...session.thumbnails,
          [imageId]: { status: "idle", editRevision },
        },
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        previewStatus: "loading",
        status: `Color mix applied rev ${editRevision}`,
      };
      await handleRequestPreview();
      await requestVisibleThumbnails([imageId]);
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  async function handleInversionRegionsInput(imageRegion: ImageRect, baseRegion: ImageRect) {
    const imageId = session.selectedImageId;
    if (imageId === null) {
      return;
    }
    try {
      const editRevision = await setImageInversionRegions(imageId, imageRegion, baseRegion);
      session = {
        ...session,
        currentEditRevision: editRevision,
        editRevisionByImageId: {
          ...session.editRevisionByImageId,
          [imageId]: editRevision,
        },
        previewCache: previewCacheInvalidatedForImage(imageId),
        imageRegion,
        imageRegionByImageId: {
          ...session.imageRegionByImageId,
          [imageId]: imageRegion,
        },
        baseRegion,
        baseRegionByImageId: {
          ...session.baseRegionByImageId,
          [imageId]: baseRegion,
        },
        thumbnails: {
          ...session.thumbnails,
          [imageId]: { status: "idle", editRevision },
        },
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        previewStatus: "loading",
        status: `Inversion regions applied rev ${editRevision}`,
      };
      await handleRequestPreview();
      await requestVisibleThumbnails([imageId]);
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  function handleInversionRegionModeInput(mode: InversionRegionEditMode) {
    session = { ...session, inversionRegionEditMode: mode };
  }

  async function handleInversionRegionRectInput(
    mode: Exclude<InversionRegionEditMode, "none">,
    rect: ImageRect,
  ) {
    const nextImageRegion = mode === "image" ? rect : session.imageRegion;
    const nextBaseRegion = mode === "base" ? rect : session.baseRegion;
    await handleInversionRegionsInput(nextImageRegion, nextBaseRegion);
  }
  function handleBrushSettingsInput(brushSettings: RetouchBrushSettings) {
    session = { ...session, brushSettings };
  }

  async function handleSetCloneSource(point: ImagePoint) {
    const imageId = session.selectedImageId;
    if (imageId === null) {
      return;
    }
    try {
      const cloneSource = await setImageCloneSource(imageId, point);
      session = {
        ...session,
        cloneSources: {
          ...session.cloneSources,
          [imageId]: cloneSource,
        },
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        status: `Clone source set #${imageId}`,
      };
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  async function handleAddCloneOperation(target: ImagePoint) {
    const imageId = session.selectedImageId;
    const source = imageId === null ? undefined : session.cloneSources[imageId];
    if (imageId === null || source === undefined) {
      session = { ...session, status: "Alt-click a clone source first." };
      return;
    }
    try {
      const result = await addImageCloneOperation(imageId, {
        source,
        target,
        ...session.brushSettings,
      });
      const operation = result.operation;
      const existing = session.retouchOperationsByImageId[imageId] ?? [];
      session = {
        ...session,
        currentEditRevision: result.editRevision,
        editRevisionByImageId: {
          ...session.editRevisionByImageId,
          [imageId]: result.editRevision,
        },
        previewCache: previewCacheInvalidatedForImage(imageId),
        selectedRetouchOperationId: operation?.id ?? null,
        retouchOperationsByImageId: operation
          ? {
              ...session.retouchOperationsByImageId,
              [imageId]: replaceOperation(existing, operation),
            }
          : session.retouchOperationsByImageId,
        thumbnails: {
          ...session.thumbnails,
          [imageId]: { status: "idle", editRevision: result.editRevision },
        },
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        previewStatus: "loading",
        status: `Clone operation added rev ${result.editRevision}`,
      };
      await handleRequestPreview();
      await requestVisibleThumbnails([imageId]);
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  async function handleSelectRetouchOperation(operationId: number) {
    const imageId = session.selectedImageId;
    if (imageId === null) {
      return;
    }
    try {
      await selectImageRetouchOperation(imageId, operationId);
      session = {
        ...session,
        selectedRetouchOperationId: operationId,
        status: `Selected retouch operation #${operationId}`,
      };
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  async function handleDeleteSelectedRetouchOperation() {
    const imageId = session.selectedImageId;
    const operationId = session.selectedRetouchOperationId;
    if (imageId === null || operationId === null) {
      return;
    }
    try {
      const result = await deleteImageRetouchOperation(imageId, operationId);
      const existing = session.retouchOperationsByImageId[imageId] ?? [];
      session = {
        ...session,
        currentEditRevision: result.editRevision,
        editRevisionByImageId: {
          ...session.editRevisionByImageId,
          [imageId]: result.editRevision,
        },
        previewCache: previewCacheInvalidatedForImage(imageId),
        selectedRetouchOperationId: null,
        retouchOperationsByImageId: {
          ...session.retouchOperationsByImageId,
          [imageId]: removeOperation(existing, operationId),
        },
        thumbnails: {
          ...session.thumbnails,
          [imageId]: { status: "idle", editRevision: result.editRevision },
        },
        projectDirty: true,
        canUndo: true,
        canRedo: false,
        previewStatus: "loading",
        status: `Clone operation deleted rev ${result.editRevision}`,
      };
      await handleRequestPreview();
      await requestVisibleThumbnails([imageId]);
    } catch (error) {
      session = { ...session, previewStatus: "error", status: String(error) };
    }
  }

  async function requestVisibleThumbnails(imageIds: ImageId[]) {
    const availableIds = filterAvailableImageIds(session.images, imageIds);
    const missing = missingThumbnailIds(session.thumbnails, availableIds);
    if (missing.length === 0) {
      return;
    }
    try {
      const requests = await requestImageThumbnails(missing);
      const thumbnails = { ...session.thumbnails };
      for (const request of requests) {
        thumbnails[request.imageId] = createLoadingThumbnailState(request);
      }
      session = {
        ...session,
        thumbnails,
        status: `Thumbnail requests: ${requests.length}`,
      };
    } catch (error) {
      session = { ...session, status: String(error) };
    }
  }

  function handleGridColumnsChange(columns: number) {
    if (session.gridColumns !== columns) {
      session = { ...session, gridColumns: columns };
    }
  }

  function handleExportSettingsInput(
    exportSettings: Omit<ExportRequest, "imageIds"> & { scope: "selected" | "all" },
  ) {
    session = { ...session, exportSettings, projectDirty: true };
  }

  function handleProjectPathInput(projectPath: string) {
    session = { ...session, projectPath };
  }

  async function handleSaveProject() {
    try {
      const result = await saveImageProject(
        session.projectPath,
        sessionExportSettingsToProject(session.exportSettings),
      );
      session = {
        ...session,
        projectDirty: result.isDirty,
        canUndo: false,
        canRedo: false,
        projectSchemaVersion: result.schemaVersion,
        projectPath: result.projectPath,
        notifications: pushNotification(
          session.notifications,
          createNotification("success", "Project saved", result.projectPath),
        ),
        status: `Project saved (${result.imageCount} images)`,
      };
    } catch (error) {
      session = {
        ...session,
        notifications: pushNotification(
          session.notifications,
          typeof error === "object" && error !== null && "message" in error
            ? notificationFromError(error as { code: string; message: string; detail?: string })
            : createNotification("error", String(error)),
        ),
      };
    }
  }

  async function handleLoadProject() {
    try {
      const result = await loadImageProject(session.projectPath);
      const maps = projectRecipesToMaps(result.recipes);
      const selectedImageId = firstAvailableImageId(result.images);
      session = {
        ...session,
        images: result.images,
        selectedImageId,
        projectDirty: result.isDirty,
        canUndo: false,
        canRedo: false,
        projectSchemaVersion: result.schemaVersion,
        projectPath: result.projectPath ?? session.projectPath,
        editRevisionByImageId: createInitialEditRevisionMap(result.images),
        exposureByImageId: maps.exposureByImageId,
        exposure: selectedImageId === null ? 0 : maps.exposureByImageId[selectedImageId] ?? 0,
        negativeInversionByImageId: maps.negativeInversionByImageId,
        negativeInversion:
          selectedImageId === null
            ? false
            : maps.negativeInversionByImageId[selectedImageId] ?? false,
        imageRegionByImageId: maps.imageRegionByImageId,
        imageRegion:
          selectedImageId === null
            ? createDefaultImageRegion()
            : maps.imageRegionByImageId[selectedImageId] ?? createDefaultImageRegion(),
        baseRegionByImageId: maps.baseRegionByImageId,
        baseRegion:
          selectedImageId === null
            ? createDefaultBaseRegion()
            : maps.baseRegionByImageId[selectedImageId] ?? createDefaultBaseRegion(),
        inversionRegionEditMode: "none",
        renderPresetByImageId: maps.renderPresetByImageId,
        renderPreset:
          selectedImageId === null
            ? DEFAULT_RENDER_PRESET
            : maps.renderPresetByImageId[selectedImageId] ?? DEFAULT_RENDER_PRESET,
        wbDensityPolicyByImageId: maps.wbDensityPolicyByImageId,
        wbDensityPolicy:
          selectedImageId === null
            ? DEFAULT_WB_DENSITY_POLICY
            : maps.wbDensityPolicyByImageId[selectedImageId] ?? DEFAULT_WB_DENSITY_POLICY,
        colorMixMatrixByImageId: maps.colorMixMatrixByImageId,
        colorMixMatrix:
          selectedImageId === null
            ? createIdentityColorMixMatrix()
            : maps.colorMixMatrixByImageId[selectedImageId] ?? createIdentityColorMixMatrix(),
        cloneSources: maps.cloneSources,
        retouchOperationsByImageId: maps.retouchOperationsByImageId,
        selectedRetouchOperationId: null,
        exportSettings: projectExportSettingsToSession(
          result.exportSettings,
          session.exportSettings,
        ),
        ...createClearedRuntimeWorkState(),
        notifications:
          result.missingImageIds.length > 0
            ? pushNotification(
                session.notifications,
                createNotification(
                  "warning",
                  "Project loaded with missing images",
                  `${result.missingImageIds.length} missing`,
                ),
              )
            : pushNotification(
                session.notifications,
                createNotification("success", "Project loaded", result.projectPath ?? undefined),
              ),
        status: `Project loaded (${result.images.length} images)`,
      };
      if (selectedImageId !== null) {
        await handleSelectImage(selectedImageId);
      }
    } catch (error) {
      session = {
        ...session,
        notifications: pushNotification(
          session.notifications,
          typeof error === "object" && error !== null && "message" in error
            ? notificationFromError(error as { code: string; message: string; detail?: string })
            : createNotification("error", String(error)),
        ),
      };
    }
  }

  async function handleNewProject() {
    try {
      const result = await createNewImageProject();
      session = {
        ...session,
        images: result.images,
        selectedImageId: null,
        projectDirty: result.isDirty,
        canUndo: false,
        canRedo: false,
        projectSchemaVersion: result.schemaVersion,
        editRevisionByImageId: createInitialEditRevisionMap(result.images),
        exposureByImageId: {},
        exposure: 0,
        negativeInversionByImageId: {},
        negativeInversion: false,
        imageRegionByImageId: {},
        imageRegion: createDefaultImageRegion(),
        baseRegionByImageId: {},
        baseRegion: createDefaultBaseRegion(),
        inversionRegionEditMode: "none",
        renderPreset: DEFAULT_RENDER_PRESET,
        renderPresetByImageId: {},
        wbDensityPolicy: DEFAULT_WB_DENSITY_POLICY,
        wbDensityPolicyByImageId: {},
        colorMixMatrixByImageId: {},
        colorMixMatrix: createIdentityColorMixMatrix(),
        cloneSources: {},
        retouchOperationsByImageId: {},
        selectedRetouchOperationId: null,
        ...createClearedRuntimeWorkState(),
        notifications: pushNotification(
          session.notifications,
          createNotification("info", "New project created"),
        ),
        status: "New project",
      };
    } catch (error) {
      session = {
        ...session,
        notifications: pushNotification(session.notifications, createNotification("error", String(error))),
      };
    }
  }

  function exportImageIds(): ImageId[] {
    if (session.exportSettings.scope === "selected") {
      return session.selectedImageId === null
        ? []
        : filterAvailableImageIds(session.images, [session.selectedImageId]);
    }
    return filterAvailableImageIds(session.images, session.images.map((image) => image.id));
  }

  async function handleStartExport() {
    const imageIds = exportImageIds();
    if (imageIds.length === 0) {
      session = {
        ...session,
        notifications: pushNotification(
          session.notifications,
          createNotification("warning", "No images selected for export."),
        ),
      };
      return;
    }
    try {
      const request = {
        imageIds,
        outputDir: session.exportSettings.outputDir,
        format: session.exportSettings.format,
        quality: session.exportSettings.quality,
        resolutionMode: session.exportSettings.resolutionMode,
        resize: session.exportSettings.resize,
      };
      const job = await startImageExport(request);
      session = {
        ...session,
        exportQueue: applyExportStarted(
          session.exportQueue,
          createQueuedExportJobState(job, request),
        ),
        status: `Export queued job ${job.jobId}`,
      };
    } catch (error) {
      session = {
        ...session,
        notifications: pushNotification(
          session.notifications,
          typeof error === "object" && error !== null && "message" in error
            ? notificationFromError(error as { code: string; message: string; detail?: string })
            : createNotification("error", String(error)),
        ),
        status: String(error),
      };
    }
  }

  async function handleCancelExport() {
    const jobId = session.exportQueue.activeJobId;
    if (jobId === null) {
      return;
    }
    try {
      await cancelImageExport(jobId);
      session = {
        ...session,
        exportQueue: applyExportCancelRequested(session.exportQueue, jobId),
        status: `Cancel requested for export job ${jobId}`,
      };
    } catch (error) {
      session = {
        ...session,
        notifications: pushNotification(session.notifications, createNotification("error", String(error))),
      };
    }
  }

  function isKeyboardShortcutTarget(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) {
      return false;
    }
    const tagName = target.tagName.toLowerCase();
    return tagName === "input" || tagName === "textarea" || target.isContentEditable;
  }

  async function handleKeyboard(event: KeyboardEvent) {
    if (isKeyboardShortcutTarget(event.target)) {
      return;
    }
    const key = event.key.toLowerCase();
    if ((event.ctrlKey || event.metaKey) && key === "z") {
      event.preventDefault();
      if (event.shiftKey) {
        await handleRedoEditState();
      } else {
        await handleUndoEditState();
      }
      return;
    }
    if ((event.ctrlKey || event.metaKey) && key === "y") {
      event.preventDefault();
      await handleRedoEditState();
      return;
    }
    if (
      (event.key === "Delete" || event.key === "Backspace") &&
      session.selectedRetouchOperationId !== null
    ) {
      event.preventDefault();
      await handleDeleteSelectedRetouchOperation();
      return;
    }
    const nextImageId = selectImageForKey(
      session.images,
      session.selectedImageId,
      event.key,
      session.gridColumns,
    );
    if (nextImageId === null || nextImageId === session.selectedImageId) {
      return;
    }
    event.preventDefault();
    await handleSelectImage(nextImageId);
  }

  onMount(() => {
    const previewUnlisten = onPreviewReady((preview) => {
      const accepted = shouldAcceptPreviewEvent(session.pendingPreview, preview);
      const matchesCurrentIdentity = previewEventMatchesCurrentIdentity(preview);
      const shouldDisplay =
        matchesCurrentIdentity &&
        (accepted || preview.imageId === session.selectedImageId);
      const nextPreviewCache = matchesCurrentIdentity
        ? storePreviewInCache(session.previewCache, preview)
        : session.previewCache;
      session = shouldDisplay
        ? {
            ...session,
            preview,
            pendingPreview: accepted ? null : session.pendingPreview,
            previewCache: nextPreviewCache,
            editRevisionByImageId: {
              ...session.editRevisionByImageId,
              [preview.imageId]: preview.editRevision,
            },
            previewStatus: "ready",
            status: accepted
              ? previewStatusLabel(session.pendingPreview, preview)
              : `Background preview cached #${preview.imageId}`,
          }
        : {
            ...session,
            previewCache: nextPreviewCache,
            status: matchesCurrentIdentity
              ? `Background preview cached #${preview.imageId}`
              : previewStatusLabel(session.pendingPreview, preview),
          };
      if (accepted && backgroundPreviewAfterCurrentImageId === preview.imageId) {
        backgroundPreviewAfterCurrentImageId = null;
        enqueueBackgroundProcessedPreviews(preview.imageId);
      }
      finishBackgroundPreviewIfActive(preview.imageId);
      void refreshGpuStatus();
    });
    const previewFailedUnlisten = onPreviewFailed((previewFailure) => {
      const accepted = shouldAcceptPreviewFailedEvent(session.pendingPreview, previewFailure);
      const matchesCurrentIdentity = previewEventMatchesCurrentIdentity(previewFailure);
      session = accepted
        ? {
            ...session,
            preview: null,
            pendingPreview: null,
            previewStatus: "error",
            status: previewFailedStatusLabel(session.pendingPreview, previewFailure),
            notifications: pushNotification(
              session.notifications,
              notificationFromError(previewFailure.error),
            ),
          }
        : {
            ...session,
            status: matchesCurrentIdentity
              ? `Background preview failed #${previewFailure.imageId}: ${previewFailure.error.message}`
              : previewFailedStatusLabel(session.pendingPreview, previewFailure),
          };
      if (accepted && backgroundPreviewAfterCurrentImageId === previewFailure.imageId) {
        backgroundPreviewAfterCurrentImageId = null;
      }
      finishBackgroundPreviewIfActive(previewFailure.imageId);
      void refreshGpuStatus();
    });
    const thumbnailUnlisten = onThumbnailReady((thumbnail) => {
      const thumbnails = applyThumbnailReadyEvent(
        session.images,
        session.thumbnails,
        thumbnail,
      );
      if (thumbnails !== session.thumbnails) {
        session = {
          ...session,
          thumbnails,
          status: `Thumbnail ready #${thumbnail.imageId}`,
        };
      }
    });
    const thumbnailFailedUnlisten = onThumbnailFailed((thumbnailFailure) => {
      const thumbnails = applyThumbnailFailedEvent(
        session.images,
        session.thumbnails,
        thumbnailFailure,
      );
      if (thumbnails !== session.thumbnails) {
        session = {
          ...session,
          thumbnails,
          status: `Thumbnail failed #${thumbnailFailure.imageId}: ${thumbnailFailure.error.message}`,
        };
      }
    });
    const exportStartedUnlisten = onExportStarted((job) => {
      const exportQueue = applyExportStarted(session.exportQueue, job);
      if (exportQueue !== session.exportQueue) {
        session = {
          ...session,
          exportQueue,
          status: `Export started job ${job.jobId}`,
        };
      }
    });
    const exportProgressUnlisten = onExportProgress((progress) => {
      const exportQueue = applyExportProgress(session.exportQueue, progress);
      if (exportQueue !== session.exportQueue) {
        session = {
          ...session,
          exportQueue,
          status: progress.message ?? `Export ${progress.completed} / ${progress.total}`,
        };
        void refreshGpuStatus();
      }
    });
    const exportCompletedUnlisten = onExportCompleted((completed) => {
      const exportQueue = applyExportCompleted(session.exportQueue, completed);
      if (exportQueue !== session.exportQueue) {
        session = {
          ...session,
          exportQueue,
          notifications: pushNotification(
            session.notifications,
            createNotification("success", "Export completed", completed.outputDir),
          ),
          status: `Export completed job ${completed.jobId}`,
        };
        void refreshGpuStatus();
      }
    });
    const exportFailedUnlisten = onExportFailed((failed) => {
      const exportQueue = applyExportFailed(session.exportQueue, failed);
      if (exportQueue !== session.exportQueue) {
        session = {
          ...session,
          exportQueue,
          notifications: pushNotification(session.notifications, notificationFromError(failed.error)),
          status: failed.error.message,
        };
        void refreshGpuStatus();
      }
    });
    const exportCancelledUnlisten = onExportCancelled((cancelled) => {
      const exportQueue = applyExportCancelled(session.exportQueue, cancelled);
      if (exportQueue !== session.exportQueue) {
        session = {
          ...session,
          exportQueue,
          notifications: pushNotification(
            session.notifications,
            createNotification("warning", "Export cancelled"),
          ),
          status: `Export cancelled job ${cancelled.jobId}`,
        };
      }
    });
    void refreshGpuStatus();
    const keydown = (event: KeyboardEvent) => {
      void handleKeyboard(event);
    };
    window.addEventListener("keydown", keydown);
    return () => {
      if (exposureDebounce !== null) {
        clearTimeout(exposureDebounce);
      }
      window.removeEventListener("keydown", keydown);
      void previewUnlisten.then((dispose) => dispose());
      void previewFailedUnlisten.then((dispose) => dispose());
      void thumbnailUnlisten.then((dispose) => dispose());
      void thumbnailFailedUnlisten.then((dispose) => dispose());
      void exportStartedUnlisten.then((dispose) => dispose());
      void exportProgressUnlisten.then((dispose) => dispose());
      void exportCompletedUnlisten.then((dispose) => dispose());
      void exportFailedUnlisten.then((dispose) => dispose());
      void exportCancelledUnlisten.then((dispose) => dispose());
    };
  });
</script>

<AppShell
  {session}
  theme={theme}
  onSetTheme={handleSetTheme}
  onCreatePreset={handleCreatePreset}
  onOpenImages={openImages}
  onOpenFolder={openImageFolder}
  onRefreshImages={refreshImages}
  onUndo={handleUndoEditState}
  onRedo={handleRedoEditState}
  onSelectImage={handleSelectImage}
  onRequestPreview={handleRequestPreview}
  onProxyResolutionInput={handleProxyResolutionInput}
  onExposureInput={handleExposureInput}
  onNegativeInversionInput={handleNegativeInversionInput}
  onColorMixMatrixInput={handleColorMixMatrixInput}
  onRenderPresetInput={handleRenderPresetInput}
  onWbDensityPolicyInput={handleWbDensityPolicyInput}
  onInversionRegionsInput={handleInversionRegionsInput}
  onInversionRegionModeInput={handleInversionRegionModeInput}
  onInversionRegionRectInput={handleInversionRegionRectInput}
  onBrushSettingsInput={handleBrushSettingsInput}
  onSetCloneSource={handleSetCloneSource}
  onAddCloneOperation={handleAddCloneOperation}
  onSelectRetouchOperation={handleSelectRetouchOperation}
  onDeleteSelectedRetouchOperation={handleDeleteSelectedRetouchOperation}
  onExportSettingsInput={handleExportSettingsInput}
  onStartExport={handleStartExport}
  onCancelExport={handleCancelExport}
  onProjectPathInput={handleProjectPathInput}
  onSaveProject={handleSaveProject}
  onLoadProject={handleLoadProject}
  onNewProject={handleNewProject}
  onVisibleThumbnails={requestVisibleThumbnails}
  onGridColumnsChange={handleGridColumnsChange}
/>












