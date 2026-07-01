<script lang="ts">
  import type { GpuStatus } from "../types/domain";

  let { status }: { status: GpuStatus | null } = $props();

  const backendLabel = (value: string | null | undefined) => {
    if (value === null || value === undefined || value.length === 0) {
      return "unknown";
    }
    return value.toUpperCase();
  };

  const bytesLabel = (bytes: number) => {
    if (!Number.isFinite(bytes) || bytes <= 0) {
      return "0 MB";
    }
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  };

  const timeLabel = (value: number | null | undefined) => {
    if (value === null || value === undefined) {
      return "n/a";
    }
    return `${value.toFixed(2)} ms`;
  };
</script>

<section class="gpu-status" aria-label="GPU status">
  <div class="gpu-status__header">
    <span>GPU</span>
    <strong class:fallback={status?.fallbackEntered === true}>
      {status === null ? "未計測" : backendLabel(status.actualBackend)}
    </strong>
  </div>

  {#if status === null}
    <p>まだGPU処理の記録がありません。</p>
  {:else}
    <dl>
      <div>
        <dt>要求</dt>
        <dd>{backendLabel(status.requestedBackend)}</dd>
      </div>
      <div>
        <dt>実行</dt>
        <dd>{backendLabel(status.actualBackend)}</dd>
      </div>
      <div>
        <dt>関数</dt>
        <dd>{status.functionName || "n/a"}</dd>
      </div>
      <div>
        <dt>GPU時間</dt>
        <dd>{timeLabel(status.realCudaGpuMs ?? status.gpuTimestampMs)}</dd>
      </div>
      <div>
        <dt>転送</dt>
        <dd>{bytesLabel(status.uploadBytes)} / {bytesLabel(status.readbackBytes)}</dd>
      </div>
      <div>
        <dt>Adapter</dt>
        <dd>{status.actualAdapterName ?? status.actualCudaName ?? status.selectedAdapterName ?? status.selectedCudaName ?? "n/a"}</dd>
      </div>
    </dl>
    {#if status.fallbackEntered}
      <p class="gpu-status__warning">CPU fallback: {status.fallbackReason ?? "reason unavailable"}</p>
    {:else if status.actualBackend === "cuda"}
      <p>CUDAは実験的な処理経路です。未接続の経路はD3D12/CPUを使います。</p>
    {:else if status.actualBackend === "d3d12"}
      <p>D3D12 production path の記録です。</p>
    {:else}
      <p>この処理では専用GPU dispatchの記録はありません。</p>
    {/if}
  {/if}
</section>