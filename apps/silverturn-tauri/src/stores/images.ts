import type { ImageId, ImageRecord } from "../types/domain";

export function isImageAvailable(image: ImageRecord | undefined): boolean {
  return image !== undefined && image.missing !== true;
}

export function firstAvailableImageId(images: ImageRecord[]): ImageId | null {
  return images.find((image) => isImageAvailable(image))?.id ?? null;
}

export function availableImageIds(images: ImageRecord[]): ImageId[] {
  return images.filter(isImageAvailable).map((image) => image.id);
}

export function filterAvailableImageIds(
  images: ImageRecord[],
  imageIds: ImageId[],
): ImageId[] {
  const available = new Set(availableImageIds(images));
  return imageIds.filter((imageId) => available.has(imageId));
}
