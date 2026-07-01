<script lang="ts">
  import type {
    ImageId,
    ImageRecord,
    ThumbnailMap,
  } from "../types/domain";
  import { filmstripWindow } from "../stores/virtualScroll";

  let {
    images,
    selectedImageId,
    thumbnails,
    status,
    onSelect,
  }: {
    images: ImageRecord[];
    selectedImageId: ImageId | null;
    thumbnails: ThumbnailMap;
    status: string;
    onSelect: (imageId: ImageId) => void;
  } = $props();

  let visibleImages = $derived(filmstripWindow(images, selectedImageId, 14));
</script>

<section class="panel filmstrip" aria-label="Filmstrip">
  <div class="filmstrip__status">{status}</div>
  <div class="filmstrip__items">
    {#each visibleImages as image}
      {@const thumb = thumbnails[image.id]}
      <button
        class:active={image.id === selectedImageId}
        type="button"
        disabled={image.missing === true}
        onclick={() => onSelect(image.id)}
        title={image.path}
      >
        {#if thumb?.status === "ready"}
          <img src={thumb.url} alt="" loading="lazy" />
        {/if}
        <span>{image.originalIndex + 1}</span>
        <small>{image.missing === true ? "missing" : thumb?.status ?? "idle"}</small>
      </button>
    {/each}
  </div>
</section>
