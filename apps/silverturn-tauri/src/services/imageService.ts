import { open } from "@tauri-apps/plugin-dialog";
import {
  addCloneOperation,
  cancelExport,
  deleteRetouchOperation,
  listImages,
  listRetouchOperations,
  listExportJobs,
  loadProject,
  newProject,
  redoEditState,
  requestThumbnails,
  requestPreview,
  getGpuStatus,
  selectRetouchOperation,
  selectImage,
  setColorMixMatrix,
  setCloneSource,
  setExposure,
  setImagePaths,
  setImageFolder,
  setInversionRegions,
  setNegativeInversion,
  setNegativeInversionLoadedSet,
  setRenderPreset,
  setWbDensityPolicy,
  setRetouchTool,
  saveProject,
  startExport,
  undoEditState,
} from "../bridge/tauri";
import type {
  AddCloneOperationRequest,
  ColorMixMatrix,
  EditHistoryState,
  EditRevisionUpdate,
  ExportJob,
  ExportJobState,
  ExportRequest,
  GpuStatus,
  ImagePoint,
  ImageRect,
  ImageId,
  ImageRecord,
  PreviewRequestResult,
  RenderPreset,
  PreviewSize,
  PreviewProxyResolution,
  ProjectExportSettings,
  ProjectLoadResult,
  ProjectSaveResult,
  RetouchMutationResult,
  RetouchOperation,
  RetouchTool,
  ThumbnailRequestResult,
  WbDensityPolicy,
} from "../types/domain";

export async function loadImagesFromDialog(): Promise<ImageRecord[]> {
  const selected = await open({
    multiple: true,
    directory: false,
    filters: [
      {
        name: "Images and RAW",
        extensions: [
          "rw2",
          "fff",
          "dng",
          "arw",
          "cr3",
          "cr2",
          "nef",
          "raf",
          "orf",
          "png",
          "jpg",
          "jpeg",
          "tif",
          "tiff",
        ],
      },
    ],
  });
  if (selected === null) {
    return listImages();
  }
  const paths = Array.isArray(selected) ? selected : [selected];
  return setImagePaths(paths);
}
export async function loadImagesFromFolderDialog(): Promise<ImageRecord[]> {
  const selected = await open({
    multiple: false,
    directory: true,
  });
  if (selected === null || Array.isArray(selected)) {
    return listImages();
  }
  return setImageFolder(selected);
}

export async function refreshImageList(): Promise<ImageRecord[]> {
  return listImages();
}

export async function selectImageById(imageId: ImageId): Promise<void> {
  await selectImage(imageId);
}

export async function getImageGpuStatus(): Promise<GpuStatus | null> {
  return getGpuStatus();
}
export async function requestImagePreview(
  imageId: ImageId,
  previewSize: PreviewSize = "fit",
  proxyResolution: PreviewProxyResolution = "auto",
): Promise<PreviewRequestResult> {
  return requestPreview({ imageId, previewSize, proxyResolution });
}

export async function setImageExposure(
  imageId: ImageId,
  exposure: number,
): Promise<number> {
  return setExposure(imageId, exposure);
}

export async function setImageNegativeInversion(
  imageId: ImageId,
  enabled: boolean,
): Promise<number> {
  return setNegativeInversion(imageId, enabled);
}

export async function setLoadedSetNegativeInversion(
  enabled: boolean,
): Promise<EditRevisionUpdate[]> {
  return setNegativeInversionLoadedSet(enabled);
}
export async function setImageRenderPreset(
  imageId: ImageId,
  preset: RenderPreset,
): Promise<number> {
  return setRenderPreset(imageId, preset);
}

export async function setImageWbDensityPolicy(
  imageId: ImageId,
  policy: WbDensityPolicy,
): Promise<number> {
  return setWbDensityPolicy(imageId, policy);
}

export async function setImageColorMixMatrix(
  imageId: ImageId,
  matrix: ColorMixMatrix,
): Promise<number> {
  return setColorMixMatrix(imageId, matrix);
}

export async function setImageInversionRegions(
  imageId: ImageId,
  imageRegion: ImageRect | null,
  baseRegion: ImageRect | null,
): Promise<number> {
  return setInversionRegions(imageId, imageRegion, baseRegion);
}

export async function requestImageThumbnails(
  imageIds: ImageId[],
): Promise<ThumbnailRequestResult[]> {
  if (imageIds.length === 0) {
    return [];
  }
  return requestThumbnails(imageIds);
}

export async function setImageRetouchTool(
  tool: RetouchTool,
): Promise<RetouchTool> {
  return setRetouchTool(tool);
}

export async function setImageCloneSource(
  imageId: ImageId,
  point: ImagePoint,
): Promise<ImagePoint> {
  return setCloneSource(imageId, point);
}

export async function addImageCloneOperation(
  imageId: ImageId,
  request: AddCloneOperationRequest,
): Promise<RetouchMutationResult> {
  return addCloneOperation(imageId, request);
}

export async function listImageRetouchOperations(
  imageId: ImageId,
): Promise<RetouchOperation[]> {
  return listRetouchOperations(imageId);
}

export async function selectImageRetouchOperation(
  imageId: ImageId,
  operationId: number,
): Promise<RetouchOperation> {
  return selectRetouchOperation(imageId, operationId);
}

export async function deleteImageRetouchOperation(
  imageId: ImageId,
  operationId: number,
): Promise<RetouchMutationResult> {
  return deleteRetouchOperation(imageId, operationId);
}

export async function startImageExport(
  request: ExportRequest,
): Promise<ExportJob> {
  return startExport(request);
}

export async function cancelImageExport(jobId: number): Promise<void> {
  await cancelExport(jobId);
}

export async function listImageExportJobs(): Promise<ExportJobState[]> {
  return listExportJobs();
}

export async function saveImageProject(
  path: string,
  exportSettings?: ProjectExportSettings | null,
): Promise<ProjectSaveResult> {
  return saveProject(path, exportSettings);
}

export async function loadImageProject(path: string): Promise<ProjectLoadResult> {
  return loadProject(path);
}

export async function createNewImageProject(): Promise<ProjectLoadResult> {
  return newProject();
}

export async function undoImageEditState(): Promise<EditHistoryState> {
  return undoEditState();
}

export async function redoImageEditState(): Promise<EditHistoryState> {
  return redoEditState();
}






