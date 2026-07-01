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

  const ballCount = 120;
  const balls = Array.from({ length: ballCount }, (_, index) => index);
  let tick = $state(0);
  let timer: number | null = null;

  onMount(() => {
    timer = window.setInterval(() => {
      tick += 1;
    }, 1000);
    return () => {
      if (timer !== null) {
        window.clearInterval(timer);
      }
    };
  });

  function ballStyle(index: number): string {
    const phi = 1.61803398875;
    const outerDiameter = 400;
    const innerDiameter = outerDiameter / phi;
    const ballDiameter = innerDiameter / Math.pow(phi, 6);
    const rBall = ballDiameter / 2;
    const cx = outerDiameter / 2;
    const cy = outerDiameter / 2;
    const pseudo = Math.sin((index + 1) * 12.9898 + tick * 0.73) * 43758.5453;
    const pseudo2 = Math.sin((index + 1) * 78.233 + tick * 1.17) * 23454.123;
    const randomA = pseudo - Math.floor(pseudo);
    const randomB = pseudo2 - Math.floor(pseudo2);
    const progressRatio = done
      ? 1
      : progress === null
        ? Math.min(0.82, 0.18 + ((tick % 7) / 8))
        : Math.min(0.96, Math.max(0.1, progress / 100));
    const easeProgress = Math.pow(progressRatio, 1.5);
    const targetRadius = 35;
    const currentMaxR = (outerDiameter / 2) - ((outerDiameter / 2) - targetRadius) * easeProgress;
    const r = Math.sqrt(randomA * Math.pow(currentMaxR, 2));
    const theta = randomB * 2 * Math.PI;
    const x = cx + r * Math.cos(theta) - rBall;
    const y = cy + r * Math.sin(theta) - rBall;
    const duration = 500 + ((index * 53 + tick * 97) % 1000);
    const delay = (index * 29) % 500;
    return `width: ${ballDiameter}px; height: ${ballDiameter}px; left: ${x}px; top: ${y}px; transition: left ${duration}ms ease-in-out ${delay}ms, top ${duration}ms ease-in-out ${delay}ms;`;
  }
</script>

<div class="fade-wrapper">
  <div class="loader-container" id="loader-container">
    <div class="checkmark" class:active={done} id="checkmark">
      <svg width="60" height="60" viewBox="0 0 89 89">
        <path class="checkmark-path" d="M28 46 l 10 10 l 22 -22" />
      </svg>
    </div>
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
    transition: opacity 1.5s ease, transform 1.5s ease;
  }

  .loader-container {
    position: relative;
    width: 400px;
    height: 400px;
  }

  .ball {
    position: absolute;
    border-radius: 100%;
    background: var(--st-text, #f2f3f5);
    box-shadow: 0 2px 6px rgba(0, 0, 0, 0.25);
    z-index: 5;
  }

  .checkmark {
    position: absolute;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: 60px;
    height: 60px;
    z-index: 10;
    display: flex;
    justify-content: center;
    align-items: center;
    pointer-events: none;
    opacity: 0;
  }

  .checkmark.active {
    opacity: 1;
  }

  .checkmark-path {
    fill: none;
    stroke: #ffffff;
    stroke-width: 6;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-dasharray: 60;
    stroke-dashoffset: 60;
  }

  .checkmark.active .checkmark-path {
    animation: drawCheck 0.5s ease-out forwards;
  }

  @keyframes drawCheck {
    to {
      stroke-dashoffset: 0;
    }
  }

  .loader-caption {
    position: absolute;
    left: 50%;
    bottom: 34px;
    transform: translateX(-50%);
    display: grid;
    gap: 8px;
    min-width: 233px;
    padding: 21px 34px;
    border-radius: 55px;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.15);
    backdrop-filter: blur(34px) saturate(120%);
    -webkit-backdrop-filter: blur(34px) saturate(120%);
    box-shadow:
      inset 0px 1px 1px rgba(255, 255, 255, 0.4),
      inset 0px -1px 1px rgba(255, 255, 255, 0.05),
      0 12px 32px rgba(0, 0, 0, 0.1);
    color: rgba(255, 255, 255, 0.95);
    text-align: center;
    font-size: 21px;
    font-weight: 700;
  }

  .loader-caption small {
    color: rgba(255, 255, 255, 0.75);
    font-size: 13px;
    font-weight: 500;
  }
</style>
