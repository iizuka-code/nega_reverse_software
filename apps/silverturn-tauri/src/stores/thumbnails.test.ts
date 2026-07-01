import { describe, expect, it } from "vitest";
import {
  applyThumbnailFailedEvent,
  applyThumbnailReadyEvent,
  createLoadingThumbnailState,
  missingThumbnailIds,
  shouldAcceptThumbnailEvent,
} from "./thumbnails";
import type { ImageRecord, ThumbnailMap } from "../types/domain";

const images: ImageRecord[] = [
  {
    id: 1,
    path: "a.rw2",
    fileName: "a.rw2",
    displayName: "a.rw2",
    originalIndex: 0,
    sourceRevision: "1",
  },
  {
    id: 2,
    path: "b.rw2",
    fileName: "b.rw2",
    displayName: "b.rw2",
    originalIndex: 1,
    sourceRevision: "1",
  },
];

describe("thumbnail event validation", () => {
  it("updates matching thumbnail events", () => {
    const thumbnails: ThumbnailMap = {
      1: createLoadingThumbnailState({
        imageId: 1,
        editRevision: 3,
        thumbnailJobId: 9,
      }),
    };

    const updated = applyThumbnailReadyEvent(images, thumbnails, {
      imageId: 1,
      editRevision: 3,
      thumbnailJobId: 9,
      url: "silverturn://thumbnail/1/3",
    });

    expect(updated[1]).toEqual({
      status: "ready",
      editRevision: 3,
      thumbnailJobId: 9,
      url: "silverturn://thumbnail/1/3",
    });
  });

  it("ignores stale thumbnail revisions", () => {
    const thumbnails: ThumbnailMap = {
      1: createLoadingThumbnailState({
        imageId: 1,
        editRevision: 3,
        thumbnailJobId: 9,
      }),
    };

    expect(
      shouldAcceptThumbnailEvent(images, thumbnails, {
        imageId: 1,
        editRevision: 2,
        thumbnailJobId: 9,
        url: "silverturn://thumbnail/1/2",
      }),
    ).toBe(false);
  });

  it("ignores stale thumbnail jobs with the same revision", () => {
    const thumbnails: ThumbnailMap = {
      1: createLoadingThumbnailState({
        imageId: 1,
        editRevision: 3,
        thumbnailJobId: 9,
      }),
    };

    expect(
      shouldAcceptThumbnailEvent(images, thumbnails, {
        imageId: 1,
        editRevision: 3,
        thumbnailJobId: 8,
        url: "silverturn://thumbnail/1/3/old",
      }),
    ).toBe(false);
  });

  it("requests only missing or errored thumbnails", () => {
    const thumbnails: ThumbnailMap = {
      1: { status: "ready", editRevision: 1, thumbnailJobId: 1, url: "thumb://1" },
      2: { status: "error", editRevision: 1, thumbnailJobId: 2 },
    };

    expect(missingThumbnailIds(thumbnails, [1, 2, 3])).toEqual([2, 3]);
  });

  it("marks matching thumbnail failures as retryable errors", () => {
    const thumbnails: ThumbnailMap = {
      1: createLoadingThumbnailState({
        imageId: 1,
        editRevision: 3,
        thumbnailJobId: 9,
      }),
    };

    const updated = applyThumbnailFailedEvent(images, thumbnails, {
      imageId: 1,
      editRevision: 3,
      thumbnailJobId: 9,
      error: {
        code: "exportFailed",
        message: "Thumbnail failed",
      },
    });

    expect(updated[1]).toEqual({
      status: "error",
      editRevision: 3,
      thumbnailJobId: 9,
      error: {
        code: "exportFailed",
        message: "Thumbnail failed",
      },
    });
    expect(missingThumbnailIds(updated, [1])).toEqual([1]);
  });
});