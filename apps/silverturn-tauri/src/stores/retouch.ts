import type { ImageId, ImagePoint, RetouchOperation, RetouchOperationsByImageId } from "../types/domain";

function distance(a: ImagePoint, b: ImagePoint): number {
  const dx = a.x - b.x;
  const dy = a.y - b.y;
  return Math.sqrt(dx * dx + dy * dy);
}

export function retouchOperationsForImage(
  operationsByImageId: RetouchOperationsByImageId,
  imageId: ImageId | null,
): RetouchOperation[] {
  if (imageId === null) {
    return [];
  }
  return operationsByImageId[imageId] ?? [];
}

export function hitTestRetouchOperation(
  operations: RetouchOperation[],
  point: ImagePoint,
  tolerance = 0.035,
): RetouchOperation | null {
  const sorted = [...operations].reverse();
  for (const operation of sorted) {
    if (!operation.enabled) {
      continue;
    }
    const radius = Math.max(operation.radius, tolerance);
    if (distance(operation.target, point) <= radius) {
      return operation;
    }
  }
  return null;
}

export function replaceOperation(
  operations: RetouchOperation[],
  operation: RetouchOperation,
): RetouchOperation[] {
  const next = operations.filter((item) => item.id !== operation.id);
  next.push(operation);
  return next;
}

export function removeOperation(
  operations: RetouchOperation[],
  operationId: number,
): RetouchOperation[] {
  return operations.filter((operation) => operation.id !== operationId);
}
