import { describe, expect, it } from "vitest";
import {
  containImageRect,
  createPreviewTransform,
  imageRadiusToScreenRadius,
  imageRectFromPoints,
  imageRectToScreenRect,
  imageToScreenPoint,
  normalizeImageRect,
  screenToImagePoint,
} from "./previewTransform";

describe("preview transform", () => {
  it("contains a 3:2 image in a wider frame", () => {
    const rect = containImageRect({ left: 10, top: 20, width: 600, height: 200 }, 3, 2);

    expect(rect.width).toBe(300);
    expect(rect.height).toBe(200);
    expect(rect.left).toBe(160);
    expect(rect.top).toBe(20);
  });

  it("round-trips normalized image points", () => {
    const transform = createPreviewTransform({ left: 0, top: 0, width: 600, height: 400 }, 3, 2);
    const screen = imageToScreenPoint(transform, { x: 0.25, y: 0.75 });
    const image = screenToImagePoint(transform, screen);

    expect(image.x).toBeCloseTo(0.25);
    expect(image.y).toBeCloseTo(0.75);
  });

  it("clamps screen points outside the image", () => {
    const transform = createPreviewTransform({ left: 0, top: 0, width: 300, height: 200 }, 3, 2);

    expect(screenToImagePoint(transform, { x: -20, y: 240 })).toEqual({ x: 0, y: 1 });
  });

  it("converts image-space radius to screen pixels", () => {
    const transform = createPreviewTransform({ left: 0, top: 0, width: 300, height: 200 }, 3, 2);

    expect(imageRadiusToScreenRadius(transform, 0.1)).toBe(20);
  });

  it("builds normalized image rects from drag endpoints", () => {
    expect(imageRectFromPoints({ x: 0.8, y: 0.7 }, { x: 0.2, y: 0.1 })).toEqual({
      x: 0.2,
      y: 0.1,
      width: 0.6000000000000001,
      height: 0.6,
    });
  });

  it("keeps image rects inside the image bounds", () => {
    expect(normalizeImageRect({ x: 0.95, y: -1, width: 0.5, height: 2 })).toEqual({
      x: 0.95,
      y: 0,
      width: 0.050000000000000044,
      height: 1,
    });
  });

  it("converts image rects to screen rects", () => {
    const transform = createPreviewTransform({ left: 0, top: 0, width: 600, height: 400 }, 3, 2);

    expect(imageRectToScreenRect(transform, { x: 0.25, y: 0.5, width: 0.5, height: 0.25 })).toEqual({
      left: 150,
      top: 200,
      width: 300,
      height: 100,
    });
  });

  it("scales the fitted image around the frame center", () => {
    const transform = createPreviewTransform({ left: 0, top: 0, width: 300, height: 200 }, 3, 2, 2);

    expect(transform.image.width).toBe(600);
    expect(transform.image.height).toBe(400);
    expect(transform.image.left).toBe(-150);
    expect(transform.image.top).toBe(-100);
    expect(screenToImagePoint(transform, { x: 150, y: 100 })).toEqual({ x: 0.5, y: 0.5 });
  });
});
