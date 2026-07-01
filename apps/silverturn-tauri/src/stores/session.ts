import {
  DEFAULT_EXPORT_RESOLUTION_MODE,
  DEFAULT_PREVIEW_PROXY_RESOLUTION,
  DEFAULT_RENDER_PRESET,
  DEFAULT_WB_DENSITY_POLICY,
} from "../types/domain";
import type {
  AppNotification,
  CloneSourcesByImageId,
  ColorMixMatrix,
  ExportRequest,
  GpuStatus,
  ExportResolutionMode,
  ImageId,
  ImageRecord,
  ImageRect,
  InversionRegionEditMode,
  PendingPreview,
  PreviewCacheMap,
  PreviewProxyResolution,
  PreviewReadyEvent,
  PreviewStatus,
  RenderPreset,
  RetouchBrushSettings,
  RetouchOperationsByImageId,
  RetouchTool,
  ThumbnailMap,
  WbDensityPolicy,
} from "../types/domain";
import { createInitialExportQueue, type ExportQueueState } from "./exportQueue";

export type SessionState = {
  images: ImageRecord[];
  selectedImageId: ImageId | null;
  projectPath: string;
  projectDirty: boolean;
  projectSchemaVersion: number | null;
  canUndo: boolean;
  canRedo: boolean;
  preview: PreviewReadyEvent | null;
  pendingPreview: PendingPreview | null;
  previewCache: PreviewCacheMap;
  currentEditRevision: number;
  editRevisionByImageId: Record<ImageId, number>;
  previewStatus: PreviewStatus;
  thumbnails: ThumbnailMap;
  proxyResolution: PreviewProxyResolution;
  exposure: number;
  exposureByImageId: Record<ImageId, number>;
  negativeInversion: boolean;
  negativeInversionByImageId: Record<ImageId, boolean>;
  imageRegion: ImageRect;
  imageRegionByImageId: Record<ImageId, ImageRect>;
  baseRegion: ImageRect;
  baseRegionByImageId: Record<ImageId, ImageRect>;
  inversionRegionEditMode: InversionRegionEditMode;
  renderPreset: RenderPreset;
  renderPresetByImageId: Record<ImageId, RenderPreset>;
  wbDensityPolicy: WbDensityPolicy;
  wbDensityPolicyByImageId: Record<ImageId, WbDensityPolicy>;
  colorMixMatrix: ColorMixMatrix;
  colorMixMatrixByImageId: Record<ImageId, ColorMixMatrix>;
  retouchTool: RetouchTool;
  brushSettings: RetouchBrushSettings;
  cloneSources: CloneSourcesByImageId;
  retouchOperationsByImageId: RetouchOperationsByImageId;
  selectedRetouchOperationId: number | null;
  hoveredRetouchOperationId: number | null;
  exportQueue: ExportQueueState;
  exportResolution: ExportResolutionMode;
  exportSettings: Omit<ExportRequest, "imageIds"> & {
    scope: "selected" | "all";
  };
  notifications: AppNotification[];
  gpuStatus: GpuStatus | null;
  status: string;
  gridColumns: number;
};

export const createIdentityColorMixMatrix = (): ColorMixMatrix => [
  [1, 0, 0],
  [0, 1, 0],
  [0, 0, 1],
];

export const createDefaultImageRegion = (): ImageRect => ({ x: 0, y: 0, width: 1, height: 1 });

export const createDefaultBaseRegion = (): ImageRect => ({ x: 0, y: 0, width: 0.12, height: 1 });

export function createClearedRuntimeWorkState(): Pick<
  SessionState,
  | "preview"
  | "pendingPreview"
  | "previewCache"
  | "previewStatus"
  | "thumbnails"
  | "exportQueue"
  | "gpuStatus"
> {
  return {
    preview: null,
    pendingPreview: null,
    previewCache: {},
    previewStatus: "idle",
    thumbnails: {},
    gpuStatus: null,
    exportQueue: createInitialExportQueue(),
  };
}

export function createInitialEditRevisionMap(
  images: ImageRecord[],
): Record<ImageId, number> {
  return Object.fromEntries(images.map((image) => [image.id, 1]));
}

export function reconcileEditRevisionMap(
  images: ImageRecord[],
  existing: Record<ImageId, number>,
): Record<ImageId, number> {
  return Object.fromEntries(images.map((image) => [image.id, existing[image.id] ?? 1]));
}

export const createInitialSession = (): SessionState => ({
  images: [],
  selectedImageId: null,
  projectPath: "silverturn-project.json",
  projectDirty: false,
  projectSchemaVersion: null,
  canUndo: false,
  canRedo: false,
  ...createClearedRuntimeWorkState(),
  currentEditRevision: 1,
  editRevisionByImageId: {},
  proxyResolution: DEFAULT_PREVIEW_PROXY_RESOLUTION,
  exposure: 0,
  exposureByImageId: {},
  negativeInversion: false,
  negativeInversionByImageId: {},
  imageRegion: createDefaultImageRegion(),
  imageRegionByImageId: {},
  baseRegion: createDefaultBaseRegion(),
  baseRegionByImageId: {},
  inversionRegionEditMode: "none",
  renderPreset: DEFAULT_RENDER_PRESET,
  renderPresetByImageId: {},
  wbDensityPolicy: DEFAULT_WB_DENSITY_POLICY,
  wbDensityPolicyByImageId: {},
  colorMixMatrix: createIdentityColorMixMatrix(),
  colorMixMatrixByImageId: {},
  retouchTool: "clone",
  brushSettings: {
    radius: 0.06,
    feather: 0.35,
    opacity: 1,
  },
  cloneSources: {},
  retouchOperationsByImageId: {},
  selectedRetouchOperationId: null,
  hoveredRetouchOperationId: null,
  exportResolution: DEFAULT_EXPORT_RESOLUTION_MODE,
  exportSettings: {
    scope: "all",
    outputDir: "exports",
    format: "png",
    quality: 90,
    resolutionMode: DEFAULT_EXPORT_RESOLUTION_MODE,
    resize: null,
  },
  notifications: [],
  status: "Bridge ready",
  gridColumns: 3,
});