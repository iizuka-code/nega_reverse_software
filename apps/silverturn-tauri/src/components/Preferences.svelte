<script lang="ts">
  import type { RenderPreset } from "../types/domain";

  let {
    open,
    theme,
    renderPreset,
    disabled = false,
    onSetTheme,
    onRenderPresetInput,
    onClose,
  }: {
    open: boolean;
    theme: "dark" | "light";
    renderPreset: RenderPreset;
    disabled?: boolean;
    onSetTheme: (theme: "dark" | "light") => void;
    onRenderPresetInput: (preset: RenderPreset) => void;
    onClose: () => void;
  } = $props();

  const renderPresetOptions: { value: RenderPreset; label: string }[] = [
    { value: "neutral", label: "Neutral" },
    { value: "linear_flat", label: "Linear flat" },
    { value: "linear_deep", label: "Linear deep" },
    { value: "lab_soft", label: "Lab soft" },
    { value: "standard", label: "Standard" },
    { value: "lab_hard", label: "Lab hard" },
    { value: "cinematic_flat", label: "Cinematic flat" },
    { value: "cinematic_rich", label: "Cinematic rich" },
    { value: "punchy", label: "Punchy" },
  ];
</script>

{#if open}
  <div
    class="prefs-overlay"
    role="presentation"
    onclick={(event) => {
      if (event.target === event.currentTarget) onClose();
    }}
  >
    <div class="prefs-dialog" role="dialog" aria-modal="true" aria-label="環境設定">
      <header class="prefs-header">
        <h2>環境設定</h2>
        <button type="button" class="prefs-close" aria-label="閉じる" onclick={onClose}>×</button>
      </header>

      <section class="prefs-section">
        <span class="prefs-label">テーマ</span>
        <div class="prefs-segmented" role="group" aria-label="テーマ">
          <button
            type="button"
            class:active={theme === "light"}
            onclick={() => onSetTheme("light")}
          >ライト</button>
          <button
            type="button"
            class:active={theme === "dark"}
            onclick={() => onSetTheme("dark")}
          >ダーク</button>
        </div>
        <p class="prefs-hint">ウィンドウ全体の配色を切り替えます。設定は保存されます。</p>
      </section>

      <section class="prefs-section">
        <span class="prefs-label">プリセット</span>
        <select
          class="prefs-select"
          value={renderPreset}
          disabled={disabled}
          onchange={(event) => onRenderPresetInput(event.currentTarget.value as RenderPreset)}
        >
          {#each renderPresetOptions as option}
            <option value={option.value}>{option.label}</option>
          {/each}
        </select>
        <p class="prefs-hint">
          {disabled
            ? "画像を選択するとプリセットを適用できます。"
            : "選択中の画像にレンダープリセットを適用します。"}
        </p>
      </section>
    </div>
  </div>
{/if}

<style>
  .prefs-overlay {
    position: fixed;
    inset: 0;
    z-index: 1000;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(8, 10, 16, 0.45);
    -webkit-backdrop-filter: blur(6px);
    backdrop-filter: blur(6px);
  }
  .prefs-dialog {
    width: 420px;
    max-width: calc(100vw - 48px);
    padding: 22px;
    border-radius: 22px;
    border: 1px solid var(--st-glass-border);
    background: var(--st-glass-bg-strong);
    color: var(--st-text);
    box-shadow:
      inset 0 1px 1px var(--st-glass-highlight),
      inset 0 -1px 1px rgba(255, 255, 255, 0.06),
      var(--st-glass-shadow);
    -webkit-backdrop-filter: blur(34px) saturate(125%);
    backdrop-filter: blur(34px) saturate(125%);
  }
  .prefs-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 18px;
  }
  .prefs-header h2 {
    margin: 0;
    font-size: 17px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }
  .prefs-close {
    width: 30px;
    height: 30px;
    border-radius: 50%;
    border: 1px solid var(--st-glass-border);
    background: var(--st-glass-bg);
    color: var(--st-text);
    font-size: 18px;
    line-height: 1;
    cursor: pointer;
    transition: background 0.2s ease, transform 0.1s ease;
  }
  .prefs-close:hover { background: var(--st-glass-bg-strong); }
  .prefs-close:active { transform: scale(0.92); }
  .prefs-section { margin-bottom: 18px; }
  .prefs-label {
    display: block;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--st-muted);
    margin-bottom: 8px;
  }
  .prefs-segmented {
    display: inline-flex;
    padding: 3px;
    gap: 3px;
    border-radius: 999px;
    background: var(--st-track);
    border: 1px solid var(--st-glass-border);
  }
  .prefs-segmented button {
    appearance: none;
    border: 0;
    background: transparent;
    color: var(--st-muted);
    font-size: 13px;
    font-weight: 600;
    letter-spacing: 0.02em;
    padding: 7px 20px;
    border-radius: 999px;
    cursor: pointer;
    transition: background 0.25s var(--st-ease), color 0.25s ease;
  }
  .prefs-segmented button.active {
    background: var(--st-glass-bg-strong);
    color: var(--st-text);
    box-shadow: inset 0 1px 1px var(--st-glass-highlight), 0 2px 8px rgba(0, 0, 0, 0.18);
  }
  .prefs-select {
    width: 100%;
    height: 38px;
    padding: 0 12px;
    border-radius: 12px;
    border: 1px solid var(--st-glass-border);
    background: var(--st-glass-bg);
    color: var(--st-text);
    font-size: 13px;
  }
  .prefs-hint {
    margin: 8px 0 0;
    font-size: 12px;
    line-height: 1.5;
    color: var(--st-subtle);
  }
</style>
