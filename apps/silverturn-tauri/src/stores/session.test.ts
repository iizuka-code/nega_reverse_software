import { describe, expect, it } from "vitest";
import { applyExportStarted } from "./exportQueue";
import { createClearedRuntimeWorkState, createInitialSession } from "./session";

function runningExportQueue() {
  return applyExportStarted(createInitialSession().exportQueue, {
    jobId: 31,
    status: "running",
    completed: 1,
    total: 4,
    outputDir: "exports",
    format: "png",
    currentImageId: 2,
    message: "running",
    error: null,
  });
}

describe("session runtime work state", () => {
  it("initializes sliceB parity settings explicitly", () => {
    const session = createInitialSession();

    expect(session.proxyResolution).toBe("auto");
    expect(session.exportResolution).toBe("original");
    expect(session.renderPreset).toBe("standard");
    expect(session.wbDensityPolicy).toBe("neutral_density");
  });

  it("clears preview thumbnails and export queue for image set replacement", () => {
    const reset = createClearedRuntimeWorkState();

    expect(reset.preview).toBeNull();
    expect(reset.pendingPreview).toBeNull();
    expect(reset.previewStatus).toBe("idle");
    expect(reset.thumbnails).toEqual({});
    expect(reset.exportQueue.activeJobId).toBeNull();
    expect(reset.exportQueue.jobs).toEqual({});
  });

  it("drops an active export queue when applied to an existing session", () => {
    const session = {
      ...createInitialSession(),
      exportQueue: runningExportQueue(),
    };
    const reset = {
      ...session,
      ...createClearedRuntimeWorkState(),
    };

    expect(session.exportQueue.activeJobId).toBe(31);
    expect(reset.exportQueue.activeJobId).toBeNull();
    expect(reset.exportQueue.jobs).toEqual({});
  });
});
