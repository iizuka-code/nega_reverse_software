import type {
  ExportCancelledEvent,
  ExportCompletedEvent,
  ExportFailedEvent,
  ExportJob,
  ExportJobState,
  ExportJobsById,
  ExportProgressEvent,
  ExportRequest,
} from "../types/domain";

export type ExportQueueState = {
  jobs: ExportJobsById;
  activeJobId: number | null;
};

export const createInitialExportQueue = (): ExportQueueState => ({
  jobs: {},
  activeJobId: null,
});

export function createQueuedExportJobState(
  job: ExportJob,
  request: Omit<ExportRequest, "imageIds">,
): ExportJobState {
  return {
    jobId: job.jobId,
    status: "queued",
    completed: 0,
    total: job.total,
    outputDir: request.outputDir,
    format: request.format,
    resolutionMode: request.resolutionMode ?? "original",
    resize: request.resize ?? null,
    sourceReplay: true,
    currentImageId: null,
    message: "Export queued",
    error: null,
  };
}

export function applyExportStarted(
  state: ExportQueueState,
  job: ExportJobState,
): ExportQueueState {
  const current = state.jobs[job.jobId];
  if (current?.status === "cancelling" || current?.status === "cancelled") {
    return state;
  }
  return {
    jobs: {
      ...state.jobs,
      [job.jobId]: job,
    },
    activeJobId: job.jobId,
  };
}

export function applyExportCancelRequested(
  state: ExportQueueState,
  jobId: number,
): ExportQueueState {
  const current = state.jobs[jobId];
  if (
    !current ||
    current.status === "completed" ||
    current.status === "failed" ||
    current.status === "cancelled"
  ) {
    return state;
  }
  return {
    jobs: {
      ...state.jobs,
      [jobId]: {
        ...current,
        status: "cancelling",
        message: "Cancelling after the current image finishes",
        error: null,
      },
    },
    activeJobId: jobId,
  };
}

export function applyExportProgress(
  state: ExportQueueState,
  event: ExportProgressEvent,
): ExportQueueState {
  const current = state.jobs[event.jobId];
  if (!current || current.status === "cancelling" || current.status === "cancelled") {
    return state;
  }
  const next: ExportJobState = {
    ...current,
    jobId: event.jobId,
    status: "running",
    completed: event.completed,
    total: event.total,
    currentImageId: event.currentImageId ?? null,
    outputDir: current.outputDir,
    format: current.format,
    message: event.message ?? `Exporting ${event.completed} / ${event.total}`,
    error: null,
  };
  return {
    jobs: {
      ...state.jobs,
      [event.jobId]: next,
    },
    activeJobId: event.jobId,
  };
}

export function applyExportCompleted(
  state: ExportQueueState,
  event: ExportCompletedEvent,
): ExportQueueState {
  const current = state.jobs[event.jobId];
  if (!current || current.status === "cancelling" || current.status === "cancelled") {
    return state;
  }
  return {
    jobs: {
      ...state.jobs,
      [event.jobId]: {
        ...current,
        jobId: event.jobId,
        status: "completed",
        completed: event.completed,
        total: event.total,
        currentImageId: null,
        outputDir: event.outputDir,
        format: current.format,
        message: "Export completed",
        error: null,
      },
    },
    activeJobId: state.activeJobId === event.jobId ? null : state.activeJobId,
  };
}

export function applyExportFailed(
  state: ExportQueueState,
  event: ExportFailedEvent,
): ExportQueueState {
  const current = state.jobs[event.jobId];
  if (!current || current.status === "cancelling" || current.status === "cancelled") {
    return state;
  }
  return {
    jobs: {
      ...state.jobs,
      [event.jobId]: {
        ...current,
        jobId: event.jobId,
        status: "failed",
        completed: current.completed,
        total: current.total,
        currentImageId: current.currentImageId ?? null,
        outputDir: current.outputDir,
        format: current.format,
        message: event.error.message,
        error: event.error,
      },
    },
    activeJobId: state.activeJobId === event.jobId ? null : state.activeJobId,
  };
}

export function applyExportCancelled(
  state: ExportQueueState,
  event: ExportCancelledEvent,
): ExportQueueState {
  const current = state.jobs[event.jobId];
  if (!current || current.status === "cancelled") {
    return state;
  }
  return {
    jobs: {
      ...state.jobs,
      [event.jobId]: {
        ...current,
        jobId: event.jobId,
        status: "cancelled",
        completed: event.completed,
        total: event.total,
        currentImageId: current.currentImageId ?? null,
        outputDir: current.outputDir,
        format: current.format,
        message: "Export cancelled",
        error: null,
      },
    },
    activeJobId: state.activeJobId === event.jobId ? null : state.activeJobId,
  };
}

export function exportProgressPercent(job: ExportJobState | undefined): number {
  if (job === undefined || job.total === 0) {
    return 0;
  }
  return Math.round((job.completed / job.total) * 100);
}
