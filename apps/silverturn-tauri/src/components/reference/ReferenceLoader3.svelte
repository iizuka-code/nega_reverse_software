<script lang="ts">
  import { onMount } from "svelte";

  let {
    title = "ローディング中...",
    description = "データを処理しています。",
    progress = null,
    done = false,
  }: {
    title?: string;
    description?: string;
    progress?: number | null;
    done?: boolean;
  } = $props();

  const SIZE = 150;
  const OUTER = 62;
  const INNER = 26;
  const BALL = 8;
  const ballCount = 28;
  const balls = Array.from({ length: ballCount }, (_, index) => index);
  let tick = $state(0);
  let timer: number | null = null;

  onMount(() => {
    timer = window.setInterval(() => {
      tick += 1;
    }, 900);
    return () => {
      if (timer !== null) {
        window.clearInterval(timer);
      }
    };
  });

  function frac(value: number): number {
    return value - Math.floor(value);
  }

  function ballStyle(index: number): string {
    const a = frac(Math.sin((index + 1) * 12.9898 + tick * 0.73) * 43758.5453);
    const b = frac(Math.sin((index + 1) * 78.233 + tick * 1.17) * 23454.123);
    const radius = INNER + a * (OUTER - INNER);
    const theta = b * 2 * Math.PI;
    const x = SIZE / 2 + radius * Math.cos(theta) - BALL / 2;
    const y = SIZE / 2 + radius * Math.sin(theta) - BALL / 2;
    const duration = 600 + ((index * 53 + tick * 97) % 1200);
    const delay = (index * 29) % 500;
    return `width: ${BALL}px; height: ${BALL}px; left: ${x}px; top: ${y}px; transition: left ${duration}ms ease-in-out ${delay}ms, top ${duration}ms ease-in-out ${delay}ms, transform 0.4s ease, opacity 0.4s ease;`;
  }
</script>

<div class="fade-wrapper">
  <div class="loader-container" class:done={done} style={`width: ${SIZE}px; height: ${SIZE}px;`}>
    <div class="checkmark" class:active={done}></div>
    {#each balls as ball}
      <div class="ball" style={ballStyle(ball)}></div>
    {/each}
  </div>
  <div class="loader-caption">
    <div>{done ? "完了" : title}</div>
    <small>{done ? "処理が完了しました。" : description}</small>
    {#if progress !== null && !done}
      <small>{progress}% 完了</small>
    {/if}
  </div>
</div>

<style>
  .fade-wrapper {
    position: relative;
    z-index: 10;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 18px;
  }
  .loader-container {
    position: relative;
  }
  .ball {
    position: absolute;
    border-radius: 50%;
    background: #ffffff;
    box-shadow: 0 0 7px rgba(255, 255, 255, 0.9), 0 0 15px var(--st-liquid-blue, #7db8ff);
    z-index: 5;
  }
  .loader-container.done .ball {
    transform: scale(0);
    opacity: 0;
  }
  .checkmark {
    position: absolute;
    top: 50%;
    left: 50%;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    background: #ffffff;
    box-shadow: 0 4px 18px rgba(255, 255, 255, 0.4);
    transform: translate(-50%, -50%) scale(0);
    opacity: 0;
    transition: all 0.6s cubic-bezier(0.34, 1.56, 0.64, 1);
    z-index: 10;
  }
  .checkmark.active {
    transform: translate(-50%, -50%) scale(1);
    opacity: 1;
  }
  .checkmark::after {
    content: "";
    position: absolute;
    top: 44%;
    left: 50%;
    width: 10px;
    height: 17px;
    border: solid var(--st-accent-strong, #2f8cff);
    border-width: 0 4px 4px 0;
    border-radius: 1px;
    transform: translate(-50%, -50%) rotate(45deg);
  }
  .loader-caption {
    display: grid;
    gap: 6px;
    min-width: 233px;
    padding: 16px 28px;
    border-radius: 44px;
    background: var(--st-glass-bg, rgba(255, 255, 255, 0.06));
    border: 1px solid var(--st-glass-border, rgba(255, 255, 255, 0.16));
    backdrop-filter: blur(34px) saturate(120%);
    -webkit-backdrop-filter: blur(34px) saturate(120%);
    box-shadow:
      inset 0 1px 1px var(--st-glass-highlight, rgba(255, 255, 255, 0.4)),
      0 12px 32px rgba(0, 0, 0, 0.2);
    color: var(--st-text, #eef1f6);
    text-align: center;
    font-size: 19px;
    font-weight: 700;
  }
  .loader-caption small {
    color: var(--st-muted, #a6adba);
    font-size: 13px;
    font-weight: 500;
  }
</style>
