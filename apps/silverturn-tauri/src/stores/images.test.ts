import { describe, expect, it } from "vitest";
import {
  availableImageIds,
  filterAvailableImageIds,
  firstAvailableImageId,
  isImageAvailable,
} from "./images";
import type { ImageRecord } from "../types/domain";

const images: ImageRecord[] = [
  {
    id: 1,
    path: "missing.rw2",
    fileName: "missing.rw2",
    displayName: "missing.rw2",
    originalIndex: 0,
    sourceRevision: "missing",
    missing: true,
  },
  {
    id: 2,
    path: "ok.rw2",
    fileName: "ok.rw2",
    displayName: "ok.rw2",
    originalIndex: 1,
    sourceRevision: "ok",
    missing: false,
  },
];

describe("image availability helpers", () => {
  it("treats missing images as unavailable", () => {
    expect(isImageAvailable(images[0])).toBe(false);
    expect(isImageAvailable(images[1])).toBe(true);
    expect(isImageAvailable(undefined)).toBe(false);
  });

  it("selects the first available image instead of the first missing record", () => {
    expect(firstAvailableImageId(images)).toBe(2);
  });

  it("filters thumbnail/export ids to available images", () => {
    expect(availableImageIds(images)).toEqual([2]);
    expect(filterAvailableImageIds(images, [1, 2, 3])).toEqual([2]);
  });
});
