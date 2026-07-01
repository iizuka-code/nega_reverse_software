import type {
  ImageId,
  ImageRecord,
  ThumbnailMap,
  ThumbnailFailedEvent,
  ThumbnailReadyEvent,
  ThumbnailRequestResult,
  ThumbnailState,
} from "../types/domain";

export function createLoadingThumbnailState(
  request: ThumbnailRequestResult,
): ThumbnailState {
  return {
    status: "loading",
    editRevision: request.editRevision,
    thumbnailJobId: request.thumbnailJobId,
  };
}

export function shouldAcceptThumbnailEvent(
  images: ImageRecord[],
  thumbnails: ThumbnailMap,
  event: ThumbnailReadyEvent,
): boolean {
  if (!images.some((image) => image.id === event.imageId)) {
    return false;
  }
  const state = thumbnails[event.imageId];
  return (
    state?.status === "loading" &&
    state.editRevision === event.editRevision &&
    state.thumbnailJobId === event.thumbnailJobId
  );
}

export function applyThumbnailReadyEvent(
  images: ImageRecord[],
  thumbnails: ThumbnailMap,
  event: ThumbnailReadyEvent,
): ThumbnailMap {
  if (!shouldAcceptThumbnailEvent(images, thumbnails, event)) {
    return thumbnails;
  }
  return {
    ...thumbnails,
    [event.imageId]: {
      status: "ready",
      editRevision: event.editRevision,
      thumbnailJobId: event.thumbnailJobId,
      url: event.url,
    },
  };
}

export function shouldAcceptThumbnailFailedEvent(
  images: ImageRecord[],
  thumbnails: ThumbnailMap,
  event: ThumbnailFailedEvent,
): boolean {
  if (!images.some((image) => image.id === event.imageId)) {
    return false;
  }
  const state = thumbnails[event.imageId];
  return (
    state?.status === "loading" &&
    state.editRevision === event.editRevision &&
    state.thumbnailJobId === event.thumbnailJobId
  );
}

export function applyThumbnailFailedEvent(
  images: ImageRecord[],
  thumbnails: ThumbnailMap,
  event: ThumbnailFailedEvent,
): ThumbnailMap {
  if (!shouldAcceptThumbnailFailedEvent(images, thumbnails, event)) {
    return thumbnails;
  }
  return {
    ...thumbnails,
    [event.imageId]: {
      status: "error",
      editRevision: event.editRevision,
      thumbnailJobId: event.thumbnailJobId,
      error: event.error,
    },
  };
}

export function missingThumbnailIds(
  thumbnails: ThumbnailMap,
  imageIds: ImageId[],
): ImageId[] {
  return imageIds.filter((imageId) => {
    const state = thumbnails[imageId];
    return state === undefined || state.status === "idle" || state.status === "error";
  });
}
