import { describe, expect, it } from "vitest";
import {
  calculateVirtualRange,
  filmstripWindow,
  selectImageForKey,
} from "./virtualScroll";
import type { ImageRecord } from "../types/domain";

function makeImages(count: number): ImageRecord[] {
  return Array.from({ length: count }, (_, index) => ({
    id: index + 1,
    path: `scan_${index + 1}.rw2`,
    fileName: `scan_${index + 1}.rw2`,
    displayName: `scan_${index + 1}.rw2`,
    originalIndex: index,
    sourceRevision: "1",
  }));
}

describe("virtual thumbnail range", () => {
  it("limits rendered items to the visible range plus overscan", () => {
    const range = calculateVirtualRange({
      totalItems: 100,
      columns: 4,
      itemHeight: 100,
      containerHeight: 300,
      scrollTop: 500,
      overscan: 1,
    });

    expect(range.startIndex).toBe(16);
    expect(range.endIndex).toBe(40);
    expect(range.endIndex - range.startIndex).toBeLessThan(100);
  });

  it("includes overscan before the first visible row", () => {
    const range = calculateVirtualRange({
      totalItems: 20,
      columns: 2,
      itemHeight: 100,
      containerHeight: 100,
      scrollTop: 200,
      overscan: 1,
    });

    expect(range.startIndex).toBe(2);
    expect(range.endIndex).toBe(10);
  });
});

describe("keyboard navigation", () => {
  it("selects the next and previous images with arrow keys", () => {
    const images = makeImages(5);

    expect(selectImageForKey(images, 2, "ArrowRight", 3)).toBe(3);
    expect(selectImageForKey(images, 2, "ArrowLeft", 3)).toBe(1);
  });

  it("moves vertically by the current grid columns", () => {
    const images = makeImages(12);

    expect(selectImageForKey(images, 2, "ArrowDown", 4)).toBe(6);
    expect(selectImageForKey(images, 6, "ArrowUp", 4)).toBe(2);
  });

  it("keeps the filmstrip window bounded around the selected image", () => {
    const images = makeImages(30);
    const visible = filmstripWindow(images, 15, 3);

    expect(visible.map((image) => image.id)).toEqual([12, 13, 14, 15, 16, 17, 18]);
  });
});
