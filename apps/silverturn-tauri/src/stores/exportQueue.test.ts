import { describe, expect, it } from "vitest";
import {
  applyExportCancelled,
  applyExportCancelRequested,
  applyExportCompleted,
  applyExportFailed,
  applyExportProgress,
  applyExportStarted,
  createQueuedExportJobState,
  createInitialExportQueue,
  exportProgressPercent,
} from "./exportQueue";

describe("export queue store", () => {

  it("creates a queued job from the start export response and current request", () => {
    const queuedJob = createQueuedExportJobState(
      { jobId: 21, total: 6 },
      {
        outputDir: "exports",
        format: "jpg",
        quality: 88,
        resolutionMode: "custom",
        resize: { width: 1600, height: 1200 },
      },
    );
    const state = applyExportStarted(createInitialExportQueue(), queuedJob);

    expect(queuedJob.status).toBe("queued");
    expect(queuedJob.completed).toBe(0);
    expect(queuedJob.total).toBe(6);
    expect(queuedJob.outputDir).toBe("exports");
    expect(queuedJob.format).toBe("jpg");
    expect(queuedJob.resolutionMode).toBe("custom");
    expect(queuedJob.resize).toEqual({ width: 1600, height: 1200 });
    expect(queuedJob.sourceReplay).toBe(true);
    expect(state.activeJobId).toBe(21);
  });
  it("updates progress for a running export", () => {
    const started = applyExportStarted(createInitialExportQueue(), {
      jobId: 4,
      status: "queued",
      completed: 0,
      total: 5,
      outputDir: "exports",
      format: "png",
      currentImageId: null,
      message: "queued",
      error: null,
    });

    const next = applyExportProgress(started, {
      jobId: 4,
      completed: 2,
      total: 5,
      currentImageId: 9,
      message: "Exporting image #9",
      retouchOperationCount: 3,
    });

    expect(next.jobs[4].status).toBe("running");
    expect(next.jobs[4].currentImageId).toBe(9);
    expect(exportProgressPercent(next.jobs[4])).toBe(40);
  });

  it("marks completion and clears active job", () => {
    const started = applyExportStarted(createInitialExportQueue(), {
      jobId: 2,
      status: "running",
      completed: 1,
      total: 2,
      outputDir: "exports",
      format: "jpg",
      currentImageId: 1,
      message: null,
      error: null,
    });

    const completed = applyExportCompleted(started, {
      jobId: 2,
      completed: 2,
      total: 2,
      outputDir: "exports",
    });

    expect(completed.jobs[2].status).toBe("completed");
    expect(completed.activeJobId).toBeNull();
  });

  it("marks failed export and keeps normalized error", () => {
    const started = applyExportStarted(createInitialExportQueue(), {
      jobId: 7,
      status: "running",
      completed: 1,
      total: 3,
      outputDir: "exports",
      format: "jpg",
      currentImageId: 2,
      message: "running",
      error: null,
    });
    const failed = applyExportFailed(started, {
      jobId: 7,
      error: {
        code: "exportFailed",
        message: "Export failed",
        detail: "denied",
      },
    });

    expect(failed.jobs[7].status).toBe("failed");
    expect(failed.jobs[7].completed).toBe(1);
    expect(failed.jobs[7].error?.code).toBe("exportFailed");
    expect(failed.activeJobId).toBeNull();
  });

  it("marks cancelled export", () => {
    const started = applyExportStarted(createInitialExportQueue(), {
      jobId: 8,
      status: "running",
      completed: 1,
      total: 3,
      outputDir: "exports",
      format: "png",
      currentImageId: 4,
      message: "running",
      error: null,
    });
    const cancelled = applyExportCancelled(started, {
      jobId: 8,
      completed: 1,
      total: 3,
    });

    expect(cancelled.jobs[8].status).toBe("cancelled");
    expect(cancelled.jobs[8].completed).toBe(1);
    expect(cancelled.activeJobId).toBeNull();
  });
  it("keeps cancelling exports active and ignores late progress", () => {
    const started = applyExportStarted(createInitialExportQueue(), {
      jobId: 12,
      status: "running",
      completed: 1,
      total: 4,
      outputDir: "exports",
      format: "png",
      currentImageId: 2,
      message: "running",
      error: null,
    });

    const cancelling = applyExportCancelRequested(started, 12);
    const lateProgress = applyExportProgress(cancelling, {
      jobId: 12,
      completed: 2,
      total: 4,
      currentImageId: 3,
      message: "Exported late image",
      retouchOperationCount: 0,
    });
    const cancelled = applyExportCancelled(lateProgress, {
      jobId: 12,
      completed: 1,
      total: 4,
    });

    expect(cancelling.jobs[12].status).toBe("cancelling");
    expect(cancelling.activeJobId).toBe(12);
    expect(lateProgress.jobs[12].status).toBe("cancelling");
    expect(lateProgress.jobs[12].completed).toBe(1);
    expect(cancelled.jobs[12].status).toBe("cancelled");
    expect(cancelled.activeJobId).toBeNull();
  });

  it("does not let completion overwrite a cancelling export", () => {
    const started = applyExportStarted(createInitialExportQueue(), {
      jobId: 13,
      status: "running",
      completed: 0,
      total: 1,
      outputDir: "exports",
      format: "jpg",
      currentImageId: 1,
      message: null,
      error: null,
    });

    const cancelling = applyExportCancelRequested(started, 13);
    const completed = applyExportCompleted(cancelling, {
      jobId: 13,
      completed: 1,
      total: 1,
      outputDir: "exports",
    });

    expect(completed.jobs[13].status).toBe("cancelling");
    expect(completed.activeJobId).toBe(13);
  });

  it("does not let a late started event overwrite a cancelling export", () => {
    const started = applyExportStarted(createInitialExportQueue(), {
      jobId: 14,
      status: "queued",
      completed: 0,
      total: 3,
      outputDir: "exports",
      format: "jpg",
      currentImageId: null,
      message: "Export queued",
      error: null,
    });

    const cancelling = applyExportCancelRequested(started, 14);
    const lateStarted = applyExportStarted(cancelling, {
      jobId: 14,
      status: "running",
      completed: 0,
      total: 3,
      outputDir: "exports",
      format: "jpg",
      currentImageId: null,
      message: "Export started late",
      error: null,
    });

    expect(lateStarted.jobs[14].status).toBe("cancelling");
    expect(lateStarted.jobs[14].message).toBe(
      "Cancelling after the current image finishes",
    );
    expect(lateStarted.activeJobId).toBe(14);
  });

  it("does not let a late started event overwrite a cancelled export", () => {
    const started = applyExportStarted(createInitialExportQueue(), {
      jobId: 15,
      status: "queued",
      completed: 0,
      total: 2,
      outputDir: "exports",
      format: "png",
      currentImageId: null,
      message: "Export queued",
      error: null,
    });
    const cancelled = applyExportCancelled(started, {
      jobId: 15,
      completed: 0,
      total: 2,
    });

    const lateStarted = applyExportStarted(cancelled, {
      jobId: 15,
      status: "running",
      completed: 1,
      total: 2,
      outputDir: "exports",
      format: "png",
      currentImageId: 7,
      message: "Export started late",
      error: null,
    });

    expect(lateStarted.jobs[15].status).toBe("cancelled");
    expect(lateStarted.jobs[15].completed).toBe(0);
    expect(lateStarted.activeJobId).toBeNull();
  });

  it("ignores progress completion failure and cancellation for unknown jobs", () => {
    const state = createInitialExportQueue();
    const progress = applyExportProgress(state, {
      jobId: 404,
      completed: 1,
      total: 2,
      currentImageId: 1,
      message: "stale progress",
      retouchOperationCount: 0,
    });
    const completed = applyExportCompleted(state, {
      jobId: 404,
      completed: 2,
      total: 2,
      outputDir: "exports",
    });
    const failed = applyExportFailed(state, {
      jobId: 404,
      error: {
        code: "exportFailed",
        message: "stale failure",
      },
    });
    const cancelled = applyExportCancelled(state, {
      jobId: 404,
      completed: 0,
      total: 2,
    });

    expect(progress).toBe(state);
    expect(completed).toBe(state);
    expect(failed).toBe(state);
    expect(cancelled).toBe(state);
    expect(state.jobs[404]).toBeUndefined();
  });
});

