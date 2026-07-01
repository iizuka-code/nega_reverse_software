import type { ImageId, ImageRecord } from "../types/domain";

export type VirtualRange = {
  startIndex: number;
  endIndex: number;
  paddingTop: number;
  paddingBottom: number;
  columns: number;
  totalRows: number;
};

export function calculateVirtualRange({
  totalItems,
  columns,
  itemHeight,
  containerHeight,
  scrollTop,
  overscan,
}: {
  totalItems: number;
  columns: number;
  itemHeight: number;
  containerHeight: number;
  scrollTop: number;
  overscan: number;
}): VirtualRange {
  const safeColumns = Math.max(1, Math.floor(columns));
  const safeItemHeight = Math.max(1, itemHeight);
  const totalRows = Math.ceil(totalItems / safeColumns);
  const firstVisibleRow = Math.floor(Math.max(0, scrollTop) / safeItemHeight);
  const visibleRows = Math.ceil(Math.max(0, containerHeight) / safeItemHeight);
  const startRow = Math.max(0, firstVisibleRow - overscan);
  const endRow = Math.min(totalRows, firstVisibleRow + visibleRows + overscan + 1);
  const startIndex = Math.min(totalItems, startRow * safeColumns);
  const endIndex = Math.min(totalItems, endRow * safeColumns);

  return {
    startIndex,
    endIndex,
    paddingTop: startRow * safeItemHeight,
    paddingBottom: Math.max(0, (totalRows - endRow) * safeItemHeight),
    columns: safeColumns,
    totalRows,
  };
}

export function selectImageForKey(
  images: ImageRecord[],
  selectedImageId: ImageId | null,
  key: string,
  columns: number,
): ImageId | null {
  if (images.length === 0) {
    return null;
  }
  const currentIndex = Math.max(
    0,
    images.findIndex((image) => image.id === selectedImageId),
  );
  const safeColumns = Math.max(1, Math.floor(columns));
  let nextIndex = currentIndex;

  switch (key) {
    case "ArrowLeft":
      nextIndex = currentIndex - 1;
      break;
    case "ArrowRight":
      nextIndex = currentIndex + 1;
      break;
    case "ArrowUp":
      nextIndex = currentIndex - safeColumns;
      break;
    case "ArrowDown":
      nextIndex = currentIndex + safeColumns;
      break;
    case "Home":
      nextIndex = 0;
      break;
    case "End":
      nextIndex = images.length - 1;
      break;
    default:
      return selectedImageId;
  }

  const clamped = Math.max(0, Math.min(images.length - 1, nextIndex));
  return images[clamped]?.id ?? null;
}

export function filmstripWindow(
  images: ImageRecord[],
  selectedImageId: ImageId | null,
  radius = 12,
): ImageRecord[] {
  if (images.length === 0) {
    return [];
  }
  const selectedIndex = Math.max(
    0,
    images.findIndex((image) => image.id === selectedImageId),
  );
  const start = Math.max(0, selectedIndex - radius);
  const end = Math.min(images.length, selectedIndex + radius + 1);
  return images.slice(start, end);
}
