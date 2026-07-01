<script lang="ts">
  let { previewUrl }: { previewUrl: string | null } = $props();

  let canvas: HTMLCanvasElement | null = $state(null);
  let statusMessage = $state("画像を選択するとヒストグラムを表示します。");
  let meanPercent = $state<number | null>(null);
  let shadowClip = $state<number | null>(null);
  let highlightClip = $state<number | null>(null);

  const SAMPLE_WIDTH = 256;

  function drawHistogram(image: HTMLImageElement) {
    const visible = canvas;
    if (!visible) return;

    const ratio = image.width > 0 ? image.height / image.width : 1;
    const sw = SAMPLE_WIDTH;
    const sh = Math.max(1, Math.round(sw * ratio));

    const sampler = document.createElement("canvas");
    sampler.width = sw;
    sampler.height = sh;
    const sctx = sampler.getContext("2d", { willReadFrequently: true });
    if (!sctx) return;
    sctx.drawImage(image, 0, 0, sw, sh);

    // getImageData throws if the source tainted the canvas (CORS).
    const data = sctx.getImageData(0, 0, sw, sh).data;

    const r = new Float32Array(256);
    const g = new Float32Array(256);
    const b = new Float32Array(256);
    let lumaSum = 0;
    let dark = 0;
    let bright = 0;
    let count = 0;
    for (let i = 0; i < data.length; i += 4) {
      const rv = data[i];
      const gv = data[i + 1];
      const bv = data[i + 2];
      r[rv] += 1;
      g[gv] += 1;
      b[bv] += 1;
      const luma = 0.2126 * rv + 0.7152 * gv + 0.0722 * bv;
      lumaSum += luma;
      if (luma <= 2) dark += 1;
      if (luma >= 253) bright += 1;
      count += 1;
    }

    let peak = 1;
    for (let i = 1; i < 255; i += 1) {
      peak = Math.max(peak, r[i], g[i], b[i]);
    }

    const dpr = window.devicePixelRatio || 1;
    const cssWidth = visible.clientWidth || 240;
    const cssHeight = 84;
    visible.width = Math.round(cssWidth * dpr);
    visible.height = Math.round(cssHeight * dpr);
    const vctx = visible.getContext("2d");
    if (!vctx) return;
    vctx.scale(dpr, dpr);
    vctx.clearRect(0, 0, cssWidth, cssHeight);

    const drawChannel = (hist: Float32Array, color: string) => {
      vctx.fillStyle = color;
      for (let i = 0; i < 256; i += 1) {
        const h = (hist[i] / peak) * cssHeight;
        if (h <= 0) continue;
        const x = (i / 255) * (cssWidth - 1);
        vctx.fillRect(x, cssHeight - h, Math.max(1, cssWidth / 256), h);
      }
    };
    vctx.globalCompositeOperation = "lighter";
    drawChannel(r, "rgba(255, 80, 80, 0.7)");
    drawChannel(g, "rgba(80, 220, 120, 0.7)");
    drawChannel(b, "rgba(90, 150, 255, 0.7)");
    vctx.globalCompositeOperation = "source-over";

    meanPercent = count > 0 ? Math.round((lumaSum / count / 255) * 100) : null;
    shadowClip = count > 0 ? Math.round((dark / count) * 1000) / 10 : null;
    highlightClip = count > 0 ? Math.round((bright / count) * 1000) / 10 : null;
    statusMessage = "";
  }

  function reset(message: string) {
    meanPercent = null;
    shadowClip = null;
    highlightClip = null;
    statusMessage = message;
    const visible = canvas;
    if (visible) {
      const vctx = visible.getContext("2d");
      vctx?.clearRect(0, 0, visible.width, visible.height);
    }
  }

  $effect(() => {
    const url = previewUrl;
    if (!url) {
      reset("画像を選択するとヒストグラムを表示します。");
      return;
    }
    let cancelled = false;
    const image = new Image();
    image.crossOrigin = "anonymous";
    image.onload = () => {
      if (cancelled) return;
      try {
        drawHistogram(image);
      } catch {
        reset("ヒストグラムを取得できませんでした。");
      }
    };
    image.onerror = () => {
      if (!cancelled) reset("ヒストグラムを取得できませんでした。");
    };
    image.src = url;
    return () => {
      cancelled = true;
    };
  });
</script>

<section class="panel histogram-panel" aria-label="ヒストグラム">
  <header class="histogram-panel__head">
    <span>ヒストグラム</span>
    {#if meanPercent !== null}
      <strong>平均輝度 {meanPercent}%</strong>
    {/if}
  </header>
  <div class="histogram-panel__canvas-wrap">
    <canvas bind:this={canvas} class="histogram-panel__canvas"></canvas>
    {#if statusMessage}
      <p class="histogram-panel__status">{statusMessage}</p>
    {/if}
  </div>
  {#if meanPercent !== null}
    <div class="histogram-panel__stats">
      <span class="clip clip--shadow">黒つぶれ {shadowClip}%</span>
      <span class="clip clip--high">白飛び {highlightClip}%</span>
    </div>
  {/if}
</section>

<style>
  .histogram-panel { gap: 8px; }
  .histogram-panel__head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    font-size: 12px;
    letter-spacing: 0.06em;
    color: var(--st-muted);
  }
  .histogram-panel__head strong {
    font-size: 12px;
    font-weight: 600;
    color: var(--st-text);
    font-variant-numeric: tabular-nums;
  }
  .histogram-panel__canvas-wrap {
    position: relative;
    border-radius: 12px;
    border: 1px solid var(--st-glass-border);
    background: var(--st-workspace);
    box-shadow: inset 0 1px 3px rgba(0, 0, 0, 0.3);
    overflow: hidden;
  }
  .histogram-panel__canvas {
    display: block;
    width: 100%;
    height: 84px;
  }
  .histogram-panel__status {
    position: absolute;
    inset: 0;
    margin: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    text-align: center;
    padding: 0 12px;
    font-size: 11.5px;
    color: var(--st-subtle);
  }
  .histogram-panel__stats {
    display: flex;
    gap: 8px;
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .clip {
    flex: 1;
    padding: 5px 8px;
    border-radius: 8px;
    border: 1px solid var(--st-glass-border);
    background: var(--st-glass-bg);
    color: var(--st-muted);
    text-align: center;
  }
</style>
