import { describe, expect, it } from "vitest";
import type { PendingPreview, PreviewReadyEvent } from "../types/domain";
import {
  cachedPreviewForIdentity,
  previewIdentityKey,
  removePreviewCacheForImage,
  shouldAcceptPreviewEvent,
  shouldAcceptPreviewFailedEvent,
  storePreviewInCache,
  previewFailedStatusLabel,
} from "./preview";

const pending: PendingPreview = {
  imageId: 1,
  editRevision: 3,
  previewSize: "fit",
  previewJobId: 10,
};

const matching: PreviewReadyEvent = {
  imageId: 1,
  editRevision: 3,
  previewSize: "fit",
  previewJobId: 10,
  url: "asset://preview/1/3/fit.webp",
};

describe("preview event acceptance", () => {
  it("accepts matching preview event", () => {
    expect(shouldAcceptPreviewEvent(pending, matching)).toBe(true);
  });

  it("rejects stale image event", () => {
    expect(
      shouldAcceptPreviewEvent(pending, { ...matching, imageId: 2 }),
    ).toBe(false);
  });

  it("rejects stale revision event", () => {
    expect(
      shouldAcceptPreviewEvent(pending, { ...matching, editRevision: 2 }),
    ).toBe(false);
  });

  it("rejects stale preview size event", () => {
    expect(
      shouldAcceptPreviewEvent(pending, { ...matching, previewSize: "full" }),
    ).toBe(false);
  });

  it("rejects stale proxy resolution event", () => {
    expect(
      shouldAcceptPreviewEvent(pending, { ...matching, proxyResolution: "p720" }),
    ).toBe(false);
  });

  it("rejects stale preview job events with the same revision", () => {
    expect(
      shouldAcceptPreviewEvent(pending, { ...matching, previewJobId: 9 }),
    ).toBe(false);
  });

  it("accepts only matching preview failure events", () => {
    expect(
      shouldAcceptPreviewFailedEvent(pending, {
        imageId: 1,
        editRevision: 3,
        previewSize: "fit",
        previewJobId: 10,
        error: {
          code: "exportFailed",
          message: "Preview failed",
        },
      }),
    ).toBe(true);
    expect(
      shouldAcceptPreviewFailedEvent(pending, {
        imageId: 1,
        editRevision: 2,
        previewSize: "fit",
        previewJobId: 10,
        error: {
          code: "exportFailed",
          message: "Old preview failed",
        },
      }),
    ).toBe(false);
  });

  it("includes the backend error message in accepted preview failure status", () => {
    expect(
      previewFailedStatusLabel(pending, {
        imageId: 1,
        editRevision: 3,
        previewSize: "fit",
        previewJobId: 10,
        error: {
          code: "decodeFailed",
          message: "Unsupported RAW variant",
        },
      }),
    ).toBe("Preview failed #1: Unsupported RAW variant");
  });


  it("uses friendly RAW preview failure text in accepted status labels", () => {
    expect(
      previewFailedStatusLabel(pending, {
        imageId: 1,
        editRevision: 3,
        previewSize: "fit",
        previewJobId: 10,
        error: {
          code: "previewFailed",
          message: "RAW support not compiled (enable the 'raw' feature)",
        },
      }),
    ).toBe("Preview failed #1: このビルドはRAW読み込みに対応していません。");
  });
  it("builds cache identity from image, revision, size, and proxy", () => {
    expect(previewIdentityKey({ ...matching, proxyResolution: "p1080" })).toBe(
      "1:3:fit:p1080",
    );
  });

  it("returns cached previews only for matching identity", () => {
    const cached = { ...matching, proxyResolution: "p720" as const };
    const cache = storePreviewInCache({}, cached);
    expect(
      cachedPreviewForIdentity(cache, { ...matching, proxyResolution: "p720" }),
    ).toEqual(cached);
    expect(
      cachedPreviewForIdentity(cache, { ...matching, proxyResolution: "p1080" }),
    ).toBeNull();
  });

  it("removes cached previews for one edited image", () => {
    const cache = storePreviewInCache(
      storePreviewInCache({}, { ...matching, proxyResolution: "p720" }),
      { ...matching, imageId: 2, url: "asset://preview/2/3/fit.webp" },
    );
    const next = removePreviewCacheForImage(cache, 1);
    expect(Object.values(next).map((preview) => preview.imageId)).toEqual([2]);
  });
});
