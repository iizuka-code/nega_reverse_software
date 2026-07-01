<script lang="ts">
  import type { ImageId, ImageRecord } from "../types/domain";

  let {
    images,
    selectedImageId,
    onSelect,
  }: {
    images: ImageRecord[];
    selectedImageId: ImageId | null;
    onSelect: (imageId: ImageId) => void;
  } = $props();
</script>

<section class="panel image-list" aria-label="Image list">
  <header>Images</header>
  {#if images.length === 0}
    <p class="muted">No images loaded in the bridge yet.</p>
  {:else}
    <div class="image-list__rows">
      {#each images as image}
        <button
          class:active={image.id === selectedImageId}
          type="button"
          onclick={() => onSelect(image.id)}
        >
          <span>{image.displayName}</span>
          <small>#{image.originalIndex + 1}</small>
        </button>
      {/each}
    </div>
  {/if}
</section>
