<script lang="ts">
  let {
    value,
    min = -50,
    max = 50,
    step = 1,
    label = "バランス",
    disabled = false,
    resetValue = 0,
    format = (next: number) => String(Math.round(next)),
    onInput,
  }: {
    value: number;
    min?: number;
    max?: number;
    step?: number;
    label?: string;
    disabled?: boolean;
    resetValue?: number;
    format?: (next: number) => string;
    onInput: (next: number) => void;
  } = $props();

  let resetAnimating = $state(false);
  let percent = $derived(((Math.min(max, Math.max(min, value)) - min) / (max - min)) * 100);

  function commit(raw: number) {
    if (!Number.isFinite(raw)) {
      onInput(resetValue);
      return;
    }
    onInput(Math.min(max, Math.max(min, raw)));
  }

  function reset() {
    resetAnimating = false;
    requestAnimationFrame(() => {
      resetAnimating = true;
      commit(resetValue);
      window.setTimeout(() => {
        resetAnimating = false;
      }, 600);
    });
  }
</script>

<div class="slider">
  <span class="slider__name">{label}</span>

  <input
    type="number"
    class="slider__val"
    value={format(value)}
    {min}
    {max}
    {step}
    {disabled}
    oninput={(event) => {
      const raw = event.currentTarget.value;
      if (raw === "" || raw === "-") return;
      const next = Number(raw);
      if (Number.isFinite(next)) commit(next);
    }}
    onchange={(event) => commit(Number(event.currentTarget.value))}
  />

  <div class="slider__track-wrap">
    <div class="slider__track"></div>
    <div class="slider__fill" style={`width: ${percent}%;`}></div>
    <div class="slider__thumb" style={`left: ${percent}%;`}></div>
    <input
      type="range"
      class="slider__range"
      {min}
      {max}
      {step}
      {value}
      {disabled}
      oninput={(event) => commit(Number(event.currentTarget.value))}
    />
  </div>

  <button
    type="button"
    class="reset-btn"
    class:animating={resetAnimating}
    {disabled}
    aria-label={`${label}をリセット`}
    onclick={reset}
  >
    <svg class="reset-icon" viewBox="0 0 24 24" width="13" height="13" stroke="currentColor" stroke-width="2.4" fill="none" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"></path>
      <path d="M3 3v5h5"></path>
    </svg>
  </button>
</div>

<style>
  .slider {
    display: grid;
    grid-template-columns: auto 52px 1fr auto;
    align-items: center;
    gap: 12px;
    width: 100%;
    box-sizing: border-box;
  }
  .slider__name {
    font-size: 12px;
    color: var(--st-muted);
    white-space: nowrap;
  }
  .slider__val {
    height: 30px;
    min-width: 0;
    padding: 0 6px;
    text-align: center;
    font: inherit;
    font-variant-numeric: tabular-nums;
    color: var(--st-text);
    background: var(--st-field, #1a1c1f);
    border: 1px solid var(--st-border);
    border-radius: 8px;
    outline: none;
    -moz-appearance: textfield;
  }
  .slider__val::-webkit-outer-spin-button,
  .slider__val::-webkit-inner-spin-button { -webkit-appearance: none; margin: 0; }
  .slider__val:focus { border-color: var(--st-border-strong); }

  .slider__track-wrap { position: relative; height: 28px; display: flex; align-items: center; min-width: 0; }
  .slider__track { position: absolute; left: 0; right: 0; height: 4px; border-radius: 999px; background: var(--st-track); }
  .slider__fill { position: absolute; left: 0; height: 4px; border-radius: 999px; background: var(--st-accent); }
  .slider__thumb {
    position: absolute;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--st-accent);
    border: 2px solid var(--st-glass-bg, #161719);
    transform: translateX(-50%);
    pointer-events: none;
  }
  .slider__range {
    position: absolute;
    left: 0;
    width: 100%;
    height: 28px;
    margin: 0;
    opacity: 0;
    cursor: pointer;
  }

  .reset-btn {
    width: 30px;
    height: 30px;
    border-radius: 50%;
    border: 1px solid var(--st-border);
    background: var(--st-surface-soft, #212327);
    color: var(--st-muted);
    cursor: pointer;
    display: grid;
    place-items: center;
    transition: background 0.2s ease, color 0.2s ease;
  }
  .reset-btn:hover { background: var(--st-surface-hover, #282b30); color: var(--st-text); }
  .reset-icon { transition: transform 0.55s cubic-bezier(0.34, 1.4, 0.64, 1); }
  .reset-btn.animating .reset-icon { transform: rotate(-360deg); }
</style>
