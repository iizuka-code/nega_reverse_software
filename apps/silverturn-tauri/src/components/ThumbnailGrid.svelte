<script lang="ts">
  import type {
    ImageId,
    ImageRecord,
    ThumbnailMap,
  } from "../types/domain";
  import { calculateVirtualRange } from "../stores/virtualScroll";

  const ITEM_HEIGHT = 118;
  const MIN_ITEM_WIDTH = 104;
  const OVERSCAN_ROWS = 2;

  let {
    images,
    selectedImageId,
    thumbnails,
    onSelect,
    onVisibleImages,
    onColumnsChange,
  }: {
    images: ImageRecord[];
    selectedImageId: ImageId | null;
    thumbnails: ThumbnailMap;
    onSelect: (imageId: ImageId) => void;
    onVisibleImages: (imageIds: ImageId[]) => void;
    onColumnsChange: (columns: number) => void;
  } = $props();

  let scrollTop = $state(0);
  let containerHeight = $state(360);
  let containerWidth = $state(240);

  let columns = $derived(
    Math.max(1, Math.floor(containerWidth / MIN_ITEM_WIDTH)),
  );
  let range = $derived(
    calculateVirtualRange({
      totalItems: images.length,
      columns,
      itemHeight: ITEM_HEIGHT,
      containerHeight,
      scrollTop,
      overscan: OVERSCAN_ROWS,
    }),
  );
  let visibleImages = $derived(images.slice(range.startIndex, range.endIndex));

  $effect(() => {
    onColumnsChange(columns);
  });

  $effect(() => {
    onVisibleImages(visibleImages.map((image) => image.id));
  });
</script>

<section class="panel thumbnail-grid" aria-label="Thumbnail grid">
  <header>ファイル</header>
  {#if images.length === 0}
    <p class="muted">ファイルメニューの「画像を開く」または＋から画像を追加してください。</p>
  {:else}
    <div
      class="thumbnail-grid__viewport"
      bind:clientHeight={containerHeight}
      bind:clientWidth={containerWidth}
      onscroll={(event) => {
        scrollTop = event.currentTarget.scrollTop;
      }}
    >
      <div style={`height: ${range.paddingTop}px`}></div>
      <div
        class="thumbnail-grid__items"
        style={`grid-template-columns: repeat(${range.columns}, minmax(0, 1fr));`}
      >
        {#each visibleImages as image}
          {@const thumb = thumbnails[image.id]}
          <button
            class:active={image.id === selectedImageId}
            type="button"
            disabled={image.missing === true}
            onclick={() => onSelect(image.id)}
            title={image.path}
          >
            <div class="thumbnail-grid__preview">
              {#if image.missing === true}
                <span>missing</span>
              {:else if thumb?.status === "ready"}
                <img src={thumb.url} alt="" loading="lazy" />
              {:else if thumb?.status === "loading"}
                <span>loading</span>
              {:else if thumb?.status === "error"}
                <span>error</span>
              {:else}
                <span>idle</span>
              {/if}
            </div>
            <span>{image.displayName}</span>
            <small>{image.missing === true ? "missing" : `#${image.originalIndex + 1}`}</small>
          </button>
        {/each}
      </div>
      <div style={`height: ${range.paddingBottom}px`}></div>
    </div>
  {/if}
</section>

