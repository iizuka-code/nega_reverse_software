import { userFacingError } from "./notifications";
import type {
  PendingPreview,
  PreviewCacheMap,
  PreviewFailedEvent,
  PreviewReadyEvent,
} from "../types/domain";

type PreviewIdentity = Pick<
  PreviewReadyEvent,
  "imageId" | "editRevision" | "previewSize" | "proxyResolution"
>;

export function previewIdentityKey(identity: PreviewIdentity): string {
  return [
    identity.imageId,
    identity.editRevision,
    identity.previewSize,
    identity.proxyResolution ?? "auto",
  ].join(":");
}

export function cachedPreviewForIdentity(
  cache: PreviewCacheMap,
  identity: PreviewIdentity,
): PreviewReadyEvent | null {
  return cache[previewIdentityKey(identity)] ?? null;
}

export function storePreviewInCache(
  cache: PreviewCacheMap,
  event: PreviewReadyEvent,
): PreviewCacheMap {
  return {
    ...cache,
    [previewIdentityKey(event)]: event,
  };
}

export function removePreviewCacheForImage(
  cache: PreviewCacheMap,
  imageId: number,
): PreviewCacheMap {
  let changed = false;
  const next: PreviewCacheMap = {};
  for (const [key, value] of Object.entries(cache)) {
    if (value.imageId === imageId) {
      changed = true;
      continue;
    }
    next[key] = value;
  }
  return changed ? next : cache;
}

export function shouldAcceptPreviewEvent(
  pending: PendingPreview | null,
  event: PreviewReadyEvent,
): boolean {
  return (
    pending !== null &&
    event.imageId === pending.imageId &&
    event.editRevision === pending.editRevision &&
    event.previewSize === pending.previewSize &&
    (event.proxyResolution ?? "auto") === (pending.proxyResolution ?? "auto") &&
    event.previewJobId === pending.previewJobId
  );
}

export function previewStatusLabel(
  pending: PendingPreview | null,
  event: PreviewReadyEvent,
): string {
  if (shouldAcceptPreviewEvent(pending, event)) {
    return `Preview ready #${event.imageId}`;
  }
  return `Ignored stale preview #${event.imageId}`;
}

export function shouldAcceptPreviewFailedEvent(
  pending: PendingPreview | null,
  event: PreviewFailedEvent,
): boolean {
  return (
    pending !== null &&
    event.imageId === pending.imageId &&
    event.editRevision === pending.editRevision &&
    event.previewSize === pending.previewSize &&
    (event.proxyResolution ?? "auto") === (pending.proxyResolution ?? "auto") &&
    event.previewJobId === pending.previewJobId
  );
}

export function previewFailedStatusLabel(
  pending: PendingPreview | null,
  event: PreviewFailedEvent,
): string {
  if (shouldAcceptPreviewFailedEvent(pending, event)) {
    return `Preview failed #${event.imageId}: ${userFacingError(event.error).message}`;
  }
  return `Ignored stale preview failure #${event.imageId}`;
}
