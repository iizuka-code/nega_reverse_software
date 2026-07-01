import type { ImagePoint, ImageRect } from "../types/domain";

export type ScreenRect = {
  left: number;
  top: number;
  width: number;
  height: number;
};

export type PreviewTransform = {
  frame: ScreenRect;
  image: ScreenRect;
  naturalWidth: number;
  naturalHeight: number;
};

function clamp01(value: number): number {
  return Math.min(1, Math.max(0, value));
}

export function normalizeImageRect(rect: ImageRect): ImageRect {
  const x = Number.isFinite(rect.x) ? clamp01(rect.x) : 0;
  const y = Number.isFinite(rect.y) ? clamp01(rect.y) : 0;
  const widthLimit = Math.max(0.01, 1 - x);
  const heightLimit = Math.max(0.01, 1 - y);
  return {
    x,
    y,
    width: Number.isFinite(rect.width) ? Math.min(widthLimit, Math.max(0.01, rect.width)) : widthLimit,
    height: Number.isFinite(rect.height) ? Math.min(heightLimit, Math.max(0.01, rect.height)) : heightLimit,
  };
}

export function imageRectFromPoints(start: ImagePoint, end: ImagePoint): ImageRect {
  const left = Math.min(clamp01(start.x), clamp01(end.x));
  const top = Math.min(clamp01(start.y), clamp01(end.y));
  const right = Math.max(clamp01(start.x), clamp01(end.x));
  const bottom = Math.max(clamp01(start.y), clamp01(end.y));
  return normalizeImageRect({
    x: left,
    y: top,
    width: right - left,
    height: bottom - top,
  });
}

export function containImageRect(
  frame: ScreenRect,
  naturalWidth: number,
  naturalHeight: number,
): ScreenRect {
  const aspect = naturalWidth > 0 && naturalHeight > 0 ? naturalWidth / naturalHeight : 1;
  const frameAspect = frame.width > 0 && frame.height > 0 ? frame.width / frame.height : 1;
  if (frameAspect > aspect) {
    const height = frame.height;
    const width = height * aspect;
    return {
      left: frame.left + (frame.width - width) / 2,
      top: frame.top,
      width,
      height,
    };
  }
  const width = frame.width;
  const height = width / aspect;
  return {
    left: frame.left,
    top: frame.top + (frame.height - height) / 2,
    width,
    height,
  };
}

export function createPreviewTransform(
  frame: ScreenRect,
  naturalWidth = 3,
  naturalHeight = 2,
  zoom = 1,
): PreviewTransform {
  const fitImage = containImageRect(frame, naturalWidth, naturalHeight);
  const safeZoom = Number.isFinite(zoom) ? Math.min(8, Math.max(1, zoom)) : 1;
  const width = fitImage.width * safeZoom;
  const height = fitImage.height * safeZoom;
  return {
    frame,
    image: {
      left: frame.left + (frame.width - width) / 2,
      top: frame.top + (frame.height - height) / 2,
      width,
      height,
    },
    naturalWidth,
    naturalHeight,
  };
}

export function screenToImagePoint(
  transform: PreviewTransform,
  point: ImagePoint,
): ImagePoint {
  return {
    x: clamp01((point.x - transform.image.left) / transform.image.width),
    y: clamp01((point.y - transform.image.top) / transform.image.height),
  };
}

export function imageToScreenPoint(
  transform: PreviewTransform,
  point: ImagePoint,
): ImagePoint {
  return {
    x: transform.image.left + clamp01(point.x) * transform.image.width,
    y: transform.image.top + clamp01(point.y) * transform.image.height,
  };
}

export function imageRectToScreenRect(
  transform: PreviewTransform,
  rect: ImageRect,
): ScreenRect {
  const normalized = normalizeImageRect(rect);
  return {
    left: transform.image.left + normalized.x * transform.image.width,
    top: transform.image.top + normalized.y * transform.image.height,
    width: normalized.width * transform.image.width,
    height: normalized.height * transform.image.height,
  };
}

export function imageRadiusToScreenRadius(
  transform: PreviewTransform,
  radius: number,
): number {
  return Math.max(2, clamp01(radius) * Math.min(transform.image.width, transform.image.height));
}
