import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AddCloneOperationRequest,
  ColorMixMatrix,
  EditHistoryState,
  EditRevisionUpdate,
  ExportCancelledEvent,
  ExportCompletedEvent,
  ExportFailedEvent,
  ExportJob,
  ExportJobState,
  ExportProgressEvent,
  ExportRequest,
  GpuStatus,
  ImagePoint,
  ImageRect,
  ImageId,
  ImageRecord,
  PreviewFailedEvent,
  PreviewReadyEvent,
  PreviewRequest,
  PreviewRequestResult,
  RenderPreset,
  ProjectExportSettings,
  ProjectLoadResult,
  ProjectSaveResult,
  RetouchMutationResult,
  RetouchOperation,
  RetouchTool,
  ThumbnailReadyEvent,
  ThumbnailFailedEvent,
  ThumbnailRequestResult,
  WbDensityPolicy,
} from "../types/domain";

export async function listImages(): Promise<ImageRecord[]> {
  return invoke<ImageRecord[]>("list_images");
}

export async function setImagePaths(paths: string[]): Promise<ImageRecord[]> {
  return invoke<ImageRecord[]>("set_image_paths", { paths });
}
export async function setImageFolder(path: string): Promise<ImageRecord[]> {
  return invoke<ImageRecord[]>("set_image_folder", { path });
}

export async function selectImage(imageId: ImageId): Promise<void> {
  await invoke("select_image", { imageId });
}

export async function getGpuStatus(): Promise<GpuStatus | null> {
  return invoke<GpuStatus | null>("get_gpu_status");
}
export async function requestPreview(
  request: PreviewRequest,
): Promise<PreviewRequestResult> {
  const result = await invoke<PreviewRequestResult>("request_preview", request);
  return result.cachedUrl === undefined || result.cachedUrl === null
    ? result
    : { ...result, cachedUrl: toAssetUrl(result.cachedUrl) };
}

export async function setExposure(
  imageId: ImageId,
  exposure: number,
): Promise<number> {
  return invoke<number>("set_exposure", { imageId, exposure });
}

export async function setNegativeInversion(
  imageId: ImageId,
  enabled: boolean,
): Promise<number> {
  return invoke<number>("set_negative_inversion", { imageId, enabled });
}

export async function setNegativeInversionLoadedSet(
  enabled: boolean,
): Promise<EditRevisionUpdate[]> {
  return invoke<EditRevisionUpdate[]>("set_negative_inversion_loaded_set", { enabled });
}
export async function setRenderPreset(
  imageId: ImageId,
  preset: RenderPreset,
): Promise<number> {
  return invoke<number>("set_render_preset", { imageId, preset });
}

export async function setWbDensityPolicy(
  imageId: ImageId,
  policy: WbDensityPolicy,
): Promise<number> {
  return invoke<number>("set_wb_density_policy", { imageId, policy });
}

export async function setColorMixMatrix(
  imageId: ImageId,
  matrix: ColorMixMatrix,
): Promise<number> {
  return invoke<number>("set_color_mix_matrix", { imageId, matrix });
}

export async function setInversionRegions(
  imageId: ImageId,
  imageRegion: ImageRect | null,
  baseRegion: ImageRect | null,
): Promise<number> {
  return invoke<number>("set_inversion_regions", { imageId, imageRegion, baseRegion });
}

export async function requestThumbnail(
  imageId: ImageId,
): Promise<ThumbnailRequestResult> {
  return invoke<ThumbnailRequestResult>("request_thumbnail", { imageId });
}

export async function requestThumbnails(
  imageIds: ImageId[],
): Promise<ThumbnailRequestResult[]> {
  return invoke<ThumbnailRequestResult[]>("request_thumbnails", { imageIds });
}

export async function setRetouchTool(
  tool: RetouchTool,
): Promise<RetouchTool> {
  return invoke<RetouchTool>("set_retouch_tool", { tool });
}

export async function setCloneSource(
  imageId: ImageId,
  point: ImagePoint,
): Promise<ImagePoint> {
  return invoke<ImagePoint>("set_clone_source", { imageId, point });
}

export async function addCloneOperation(
  imageId: ImageId,
  request: AddCloneOperationRequest,
): Promise<RetouchMutationResult> {
  return invoke<RetouchMutationResult>("add_clone_operation", {
    imageId,
    request,
  });
}

export async function listRetouchOperations(
  imageId: ImageId,
): Promise<RetouchOperation[]> {
  return invoke<RetouchOperation[]>("list_retouch_operations", { imageId });
}

export async function selectRetouchOperation(
  imageId: ImageId,
  operationId: number,
): Promise<RetouchOperation> {
  return invoke<RetouchOperation>("select_retouch_operation", {
    imageId,
    operationId,
  });
}

export async function deleteRetouchOperation(
  imageId: ImageId,
  operationId: number,
): Promise<RetouchMutationResult> {
  return invoke<RetouchMutationResult>("delete_retouch_operation", {
    imageId,
    operationId,
  });
}

export async function startExport(request: ExportRequest): Promise<ExportJob> {
  return invoke<ExportJob>("start_export", { request });
}

export async function cancelExport(jobId: number): Promise<void> {
  await invoke("cancel_export", { jobId });
}

export async function listExportJobs(): Promise<ExportJobState[]> {
  return invoke<ExportJobState[]>("list_export_jobs");
}

export async function saveProject(
  path: string,
  exportSettings?: ProjectExportSettings | null,
): Promise<ProjectSaveResult> {
  return invoke<ProjectSaveResult>("save_project", { path, exportSettings });
}

export async function loadProject(path: string): Promise<ProjectLoadResult> {
  return invoke<ProjectLoadResult>("load_project", { path });
}

export async function newProject(): Promise<ProjectLoadResult> {
  return invoke<ProjectLoadResult>("new_project");
}

export async function undoEditState(): Promise<EditHistoryState> {
  return invoke<EditHistoryState>("undo_edit_state");
}

export async function redoEditState(): Promise<EditHistoryState> {
  return invoke<EditHistoryState>("redo_edit_state");
}

function toAssetUrl(url: string): string {
  if (
    url.startsWith("asset://") ||
    url.startsWith("http://") ||
    url.startsWith("https://") ||
    url.startsWith("data:")
  ) {
    return url;
  }
  return convertFileSrc(url);
}

function previewWithAssetUrl(event: PreviewReadyEvent): PreviewReadyEvent {
  return { ...event, url: toAssetUrl(event.url) };
}

function thumbnailWithAssetUrl(event: ThumbnailReadyEvent): ThumbnailReadyEvent {
  return { ...event, url: toAssetUrl(event.url) };
}

export function onPreviewReady(
  handler: (event: PreviewReadyEvent) => void,
): Promise<UnlistenFn> {
  return listen<PreviewReadyEvent>("preview://ready", (event) => {
    handler(previewWithAssetUrl(event.payload));
  });
}

export function onPreviewFailed(
  handler: (event: PreviewFailedEvent) => void,
): Promise<UnlistenFn> {
  return listen<PreviewFailedEvent>("preview://failed", (event) => {
    handler(event.payload);
  });
}

export function onThumbnailReady(
  handler: (event: ThumbnailReadyEvent) => void,
): Promise<UnlistenFn> {
  return listen<ThumbnailReadyEvent>("thumbnail://ready", (event) => {
    handler(thumbnailWithAssetUrl(event.payload));
  });
}

export function onThumbnailFailed(
  handler: (event: ThumbnailFailedEvent) => void,
): Promise<UnlistenFn> {
  return listen<ThumbnailFailedEvent>("thumbnail://failed", (event) => {
    handler(event.payload);
  });
}
export function onExportStarted(
  handler: (event: ExportJobState) => void,
): Promise<UnlistenFn> {
  return listen<ExportJobState>("export://started", (event) => {
    handler(event.payload);
  });
}

export function onExportProgress(
  handler: (event: ExportProgressEvent) => void,
): Promise<UnlistenFn> {
  return listen<ExportProgressEvent>("export://progress", (event) => {
    handler(event.payload);
  });
}

export function onExportCompleted(
  handler: (event: ExportCompletedEvent) => void,
): Promise<UnlistenFn> {
  return listen<ExportCompletedEvent>("export://completed", (event) => {
    handler(event.payload);
  });
}

export function onExportFailed(
  handler: (event: ExportFailedEvent) => void,
): Promise<UnlistenFn> {
  return listen<ExportFailedEvent>("export://failed", (event) => {
    handler(event.payload);
  });
}

export function onExportCancelled(
  handler: (event: ExportCancelledEvent) => void,
): Promise<UnlistenFn> {
  return listen<ExportCancelledEvent>("export://cancelled", (event) => {
    handler(event.payload);
  });
}









