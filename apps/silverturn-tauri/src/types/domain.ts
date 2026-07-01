export type ImageId = number;

export type ImageRecord = {
  id: ImageId;
  path: string;
  fileName: string;
  displayName: string;
  originalIndex: number;
  sourceRevision: string;
  missing?: boolean;
};

export type PreviewSize = "thumbnail" | "fit" | "full";

export type PreviewProxyResolution =
  | "auto"
  | "p540"
  | "p720"
  | "p1080"
  | "p1440"
  | "originalRaw";

export type ExportResolutionMode =
  | "low"
  | "medium"
  | "high"
  | "original"
  | "custom";

export type RenderPreset =
  | "neutral"
  | "linear_flat"
  | "linear_deep"
  | "lab_soft"
  | "standard"
  | "lab_hard"
  | "cinematic_flat"
  | "cinematic_rich"
  | "punchy";

export type WbDensityPolicy =
  | "neutral_density"
  | "add_density"
  | "subtract_density";

export const DEFAULT_PREVIEW_PROXY_RESOLUTION: PreviewProxyResolution = "auto";
export const DEFAULT_EXPORT_RESOLUTION_MODE: ExportResolutionMode = "original";
export const DEFAULT_RENDER_PRESET: RenderPreset = "standard";
export const DEFAULT_WB_DENSITY_POLICY: WbDensityPolicy = "neutral_density";

export type PreviewRequest = {
  imageId: ImageId;
  previewSize: PreviewSize;
  proxyResolution?: PreviewProxyResolution;
};

export type PreviewRequestResult = {
  imageId: ImageId;
  editRevision: number;
  previewSize: PreviewSize;
  proxyResolution?: PreviewProxyResolution;
  previewJobId: number;
  cachedUrl?: string | null;
  cachedWidth?: number | null;
  cachedHeight?: number | null;
  cacheHit?: boolean | null;
};

export type PreviewReadyEvent = {
  imageId: ImageId;
  editRevision: number;
  previewSize: PreviewSize;
  proxyResolution?: PreviewProxyResolution;
  previewJobId: number;
  url: string;
  width?: number | null;
  height?: number | null;
};

export type PreviewFailedEvent = {
  imageId: ImageId;
  editRevision: number;
  previewSize: PreviewSize;
  proxyResolution?: PreviewProxyResolution;
  previewJobId: number;
  error: AppError;
};

export type GpuStatus = {
  functionName: string;
  shaderName: string;
  requestedBackend: string;
  actualBackend: string;
  processingBackend: string;
  exportBackend: string;
  displayBackend: string;
  selectedAdapterName?: string | null;
  actualAdapterName?: string | null;
  selectedCudaName?: string | null;
  actualCudaName?: string | null;
  gpuTimestampMs?: number | null;
  realCudaGpuMs?: number | null;
  uploadBytes: number;
  readbackBytes: number;
  kernelCount: number;
  fallbackEntered: boolean;
  fallbackReason?: string | null;
};
export type PreviewStatus = "idle" | "loading" | "ready" | "error";

export type PendingPreview = {
  imageId: ImageId;
  editRevision: number;
  previewSize: PreviewSize;
  proxyResolution?: PreviewProxyResolution;
  previewJobId: number;
};

export type PreviewCacheMap = Record<string, PreviewReadyEvent>;

export type ThumbnailRequestResult = {
  imageId: ImageId;
  editRevision: number;
  thumbnailJobId: number;
};

export type ThumbnailReadyEvent = {
  imageId: ImageId;
  editRevision: number;
  thumbnailJobId: number;
  url: string;
  width?: number | null;
  height?: number | null;
};

export type ThumbnailFailedEvent = {
  imageId: ImageId;
  editRevision: number;
  thumbnailJobId: number;
  error: AppError;
};

export type ThumbnailStatus = "idle" | "loading" | "ready" | "error";

export type ThumbnailState = {
  status: ThumbnailStatus;
  editRevision?: number;
  thumbnailJobId?: number;
  url?: string;
  error?: AppError;
};

export type ThumbnailMap = Record<ImageId, ThumbnailState>;

export type ImagePoint = {
  x: number;
  y: number;
};

export type ColorMixMatrix = [
  [number, number, number],
  [number, number, number],
  [number, number, number],
];

export type ImageRect = {
  x: number;
  y: number;
  width: number;
  height: number;
};


export type InversionRegionEditMode = "none" | "image" | "base";
export type RetouchTool = "clone" | "heal";

export type RetouchOperationKind = "clone" | "heal";

export type AddCloneOperationRequest = {
  source: ImagePoint;
  target: ImagePoint;
  radius: number;
  feather: number;
  opacity: number;
};

export type RetouchOperation = {
  id: number;
  imageId: ImageId;
  kind: RetouchOperationKind;
  source: ImagePoint;
  target: ImagePoint;
  radius: number;
  feather: number;
  opacity: number;
  enabled: boolean;
};

export type RetouchMutationResult = {
  editRevision: number;
  operation?: RetouchOperation | null;
};

export type EditRevisionUpdate = {
  imageId: ImageId;
  editRevision: number;
};
export type RetouchBrushSettings = {
  radius: number;
  feather: number;
  opacity: number;
};

export type RetouchOperationsByImageId = Record<ImageId, RetouchOperation[]>;

export type CloneSourcesByImageId = Record<ImageId, ImagePoint | undefined>;

export type ResizeRequest = {
  width: number;
  height: number;
};

export type ExportRequest = {
  imageIds: ImageId[];
  outputDir: string;
  format: string;
  quality?: number | null;
  resolutionMode?: ExportResolutionMode;
  resize?: ResizeRequest | null;
};

export type ExportJob = {
  jobId: number;
  total: number;
};

export type ExportJobStatus =
  | "queued"
  | "running"
  | "cancelling"
  | "completed"
  | "failed"
  | "cancelled";

export type ExportJobState = {
  jobId: number;
  status: ExportJobStatus;
  completed: number;
  total: number;
  outputDir: string;
  format: string;
  resolutionMode?: ExportResolutionMode;
  resize?: ResizeRequest | null;
  sourceReplay?: boolean;
  currentImageId?: ImageId | null;
  message?: string | null;
  error?: AppError | null;
};

export type ExportProgressEvent = {
  jobId: number;
  completed: number;
  total: number;
  currentImageId?: ImageId | null;
  message?: string | null;
  retouchOperationCount: number;
};

export type ExportCompletedEvent = {
  jobId: number;
  completed: number;
  total: number;
  outputDir: string;
};

export type ExportFailedEvent = {
  jobId: number;
  error: AppError;
};

export type ExportCancelledEvent = {
  jobId: number;
  completed: number;
  total: number;
};

export type ExportJobsById = Record<number, ExportJobState>;

export type ProjectExportSettings = {
  scope: string;
  outputDir: string;
  format: string;
  quality?: number | null;
  resolutionMode?: ExportResolutionMode;
  resize?: ResizeRequest | null;
};

export type ProjectEditRecipe = {
  imageId: ImageId;
  exposure: number;
  negativeInversion: boolean;
  imageRegion?: ImageRect | null;
  baseRegion?: ImageRect | null;
  colorMixMatrix: ColorMixMatrix;
  renderPreset?: RenderPreset;
  wbDensityPolicy?: WbDensityPolicy;
  cloneSource?: ImagePoint | null;
  retouchOperations: RetouchOperation[];
};

export type EditHistoryState = {
  recipes: ProjectEditRecipe[];
  isDirty: boolean;
  canUndo: boolean;
  canRedo: boolean;
};

export type ProjectLoadResult = {
  schemaVersion: number;
  images: ImageRecord[];
  recipes: ProjectEditRecipe[];
  missingImageIds: ImageId[];
  exportSettings?: ProjectExportSettings | null;
  projectPath?: string | null;
  isDirty: boolean;
};

export type ProjectSaveResult = {
  schemaVersion: number;
  imageCount: number;
  recipeCount: number;
  projectPath: string;
  isDirty: boolean;
};

export type NotificationLevel = "info" | "success" | "warning" | "error";

export type AppNotification = {
  id: string;
  level: NotificationLevel;
  message: string;
  detail?: string;
};

export type AppError = {
  code: string;
  message: string;
  detail?: string;
};








