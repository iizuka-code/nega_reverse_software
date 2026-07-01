<script lang="ts">
  let {
    disabled = false,
    canUndo = false,
    canRedo = false,
    hasSelection = false,
    hasImages = false,
    onOpenImages,
    onOpenFolder,
    onRefreshImages,
    onSaveProject,
    onLoadProject,
    onNewProject,
    onUndo,
    onRedo,
    onCreatePreset,
    onOpenPreferences,
    onResetZoom,
    onRequestPreview,
    onToggleLibrary,
    onToggleInspector,
    onToggleFilmstrip,
    showLibrary = true,
    showInspector = true,
    showFilmstrip = true,
  }: {
    disabled?: boolean;
    canUndo?: boolean;
    canRedo?: boolean;
    hasSelection?: boolean;
    hasImages?: boolean;
    onOpenImages: () => void;
    onOpenFolder: () => void;
    onRefreshImages: () => void;
    onSaveProject: () => void;
    onLoadProject: () => void;
    onNewProject: () => void;
    onUndo: () => void;
    onRedo: () => void;
    onCreatePreset: () => void;
    onOpenPreferences: () => void;
    onResetZoom: () => void;
    onRequestPreview: () => void;
    onToggleLibrary: () => void;
    onToggleInspector: () => void;
    onToggleFilmstrip: () => void;
    showLibrary?: boolean;
    showInspector?: boolean;
    showFilmstrip?: boolean;
  } = $props();

  let activeMenu: "file" | "edit" | "view" | "help" | null = $state(null);

  function toggleMenu(menu: "file" | "edit" | "view" | "help") {
    activeMenu = activeMenu === menu ? null : menu;
  }

  function run(action: () => void) {
    activeMenu = null;
    action();
  }
</script>

<nav class="nav-container" aria-label="Application menu">
  <div class="dropdown-wrapper" class:active={activeMenu === "file"}>
    <button class="liquid-btn" disabled={disabled} onclick={() => toggleMenu("file")}>ファイル</button>
    <div class="viscous-thread"></div>
    {#if activeMenu === "file"}
      <div class="dropdown-menu">
        <button type="button" class="dropdown-item" onclick={() => run(onOpenImages)}>画像を開く...</button>
        <button type="button" class="dropdown-item" onclick={() => run(onOpenFolder)}>フォルダを開く...</button>
        <button type="button" class="dropdown-item" disabled={!hasImages} onclick={() => run(onRefreshImages)}>読み込みを更新</button>
        <button type="button" class="dropdown-item" onclick={() => run(onSaveProject)}>プロジェクトを保存</button>
        <button type="button" class="dropdown-item" onclick={() => run(onLoadProject)}>プロジェクトを開く</button>
        <button type="button" class="dropdown-item" onclick={() => run(onNewProject)}>新規プロジェクト</button>
      </div>
    {/if}
  </div>

  <div class="dropdown-wrapper" class:active={activeMenu === "edit"}>
    <button class="liquid-btn" disabled={disabled} onclick={() => toggleMenu("edit")}>編集</button>
    <div class="viscous-thread"></div>
    {#if activeMenu === "edit"}
      <div class="dropdown-menu dropdown-menu--wide">
        <button type="button" class="dropdown-item" disabled={!canUndo} onclick={() => run(onUndo)}>元に戻す</button>
        <button type="button" class="dropdown-item" disabled={!canRedo} onclick={() => run(onRedo)}>やり直す</button>
        <div class="dropdown-divider" role="separator"></div>
        <button type="button" class="dropdown-item" onclick={() => run(onCreatePreset)}>プリセットを作成</button>
        <button type="button" class="dropdown-item" onclick={() => run(onOpenPreferences)}>環境設定...</button>
      </div>
    {/if}
  </div>

  <div class="dropdown-wrapper" class:active={activeMenu === "view"}>
    <button class="liquid-btn" disabled={disabled} onclick={() => toggleMenu("view")}>表示</button>
    <div class="viscous-thread"></div>
    {#if activeMenu === "view"}
      <div class="dropdown-menu dropdown-menu--wide">
        <button type="button" class="dropdown-item" onclick={() => run(onResetZoom)}>拡大率を戻す</button>
        <button type="button" class="dropdown-item" disabled={!hasSelection} onclick={() => run(onRequestPreview)}>プレビューを再生成</button>
        <button type="button" class="dropdown-item" onclick={() => run(onToggleLibrary)}>{showLibrary ? "ライブラリを隠す" : "ライブラリを表示"}</button>
        <button type="button" class="dropdown-item" onclick={() => run(onToggleInspector)}>{showInspector ? "編集パネルを隠す" : "編集パネルを表示"}</button>
        <button type="button" class="dropdown-item" onclick={() => run(onToggleFilmstrip)}>{showFilmstrip ? "プレビュー一覧を隠す" : "プレビュー一覧を表示"}</button>
      </div>
    {/if}
  </div>

  <div class="dropdown-wrapper" class:active={activeMenu === "help"}>
    <button class="liquid-btn" disabled={disabled} onclick={() => toggleMenu("help")}>ヘルプ</button>
    <div class="viscous-thread"></div>
    {#if activeMenu === "help"}
      <div class="dropdown-menu dropdown-menu--wide">
        <div class="dropdown-item dropdown-copy">SilverTurn Tauri</div>
        <div class="dropdown-item dropdown-copy">画像読み込み、プレビュー、反転、補修、Undo/Redo、書き出しを操作します。</div>
      </div>
    {/if}
  </div>
</nav>

<style>
  .nav-container {
    display: flex;
    gap: 11px;
    position: relative;
    z-index: 10;
  }

  .dropdown-wrapper {
    position: relative;
  }

  .liquid-btn {
    position: relative;
    appearance: none;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.15);
    color: rgba(255, 255, 255, 0.85);
    font-weight: 500;
    cursor: pointer;
    letter-spacing: 0.01em;
    font-size: 13px;
    padding: 13px 34px;
    border-radius: 58px;
    backdrop-filter: blur(34px) saturate(120%);
    -webkit-backdrop-filter: blur(34px) saturate(120%);
    box-shadow:
      inset 0px 1px 1px rgba(255, 255, 255, 0.4),
      inset 0px -1px 1px rgba(255, 255, 255, 0.05),
      0 4px 16px rgba(0, 0, 0, 0.1);
    transition: transform 0.3s cubic-bezier(0.2, 0.8, 0.3, 1), background 0.3s ease, box-shadow 0.3s ease;
    z-index: 30;
  }

  .liquid-btn:hover {
    background: rgba(255, 255, 255, 0.06);
    box-shadow:
      inset 0px 1px 2px rgba(255, 255, 255, 0.5),
      inset 0px -1px 1px rgba(255, 255, 255, 0.1),
      0 8px 24px rgba(0, 0, 0, 0.15);
  }

  .liquid-btn:active {
    background: rgba(255, 255, 255, 0.08);
    transform: scale(0.98);
    transition: transform 0.05s ease-out;
  }

  .dropdown-wrapper.active .liquid-btn {
    background: rgba(255, 255, 255, 0.08);
    box-shadow:
      inset 0px 1px 2px rgba(255, 255, 255, 0.6),
      0 4px 12px rgba(0, 0, 0, 0.1);
  }

  .viscous-thread {
    position: absolute;
    top: calc(100% - 2px);
    left: 50%;
    transform: translateX(-50%) scaleY(0) scaleX(1.5);
    transform-origin: top center;
    width: 73px;
    height: 17px;
    background: rgba(255, 255, 255, 0.04);
    border-left: 1px solid rgba(255, 255, 255, 0.15);
    border-right: 1px solid rgba(255, 255, 255, 0.15);
    backdrop-filter: blur(34px) saturate(120%);
    -webkit-backdrop-filter: blur(34px) saturate(120%);
    border-radius: 8px;
    opacity: 0;
    transition: transform 0.3s cubic-bezier(0.2, 0.8, 0.3, 1), opacity 0.2s ease;
    z-index: 20;
  }

  .dropdown-wrapper.active .viscous-thread {
    opacity: 1;
    transform: translateX(-50%) scaleY(1) scaleX(1);
  }

  .dropdown-menu {
    position: absolute;
    top: calc(100% + 8px);
    left: 50%;
    transform: translateX(-50%) translateY(0) scale(1);
    min-width: 140px;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.15);
    padding: 8px;
    border-radius: 21px;
    backdrop-filter: blur(34px) saturate(120%);
    -webkit-backdrop-filter: blur(34px) saturate(120%);
    box-shadow:
      inset 0px 1px 1px rgba(255, 255, 255, 0.4),
      inset 0px -1px 1px rgba(255, 255, 255, 0.05),
      0 12px 32px rgba(0, 0, 0, 0.15);
    opacity: 1;
    visibility: visible;
    transform-origin: top center;
    transition: transform 0.3s cubic-bezier(0.2, 0.8, 0.3, 1), opacity 0.25s ease, visibility 0.3s;
    z-index: 10;
  }

  .dropdown-menu--wide {
    min-width: 230px;
  }

  .dropdown-item {
    display: block;
    width: 100%;
    padding: 10px 16px;
    color: rgba(255, 255, 255, 0.85);
    text-decoration: none;
    font-size: 13px;
    border-radius: 13px;
    letter-spacing: 0.02em;
    opacity: 1;
    transform: translateY(0);
    transition: opacity 0.3s ease 0.05s, transform 0.3s ease 0.05s, background 0.2s, color 0.2s;
    border: 0;
    background: transparent;
    text-align: left;
    white-space: nowrap;
  }

  .dropdown-copy {
    white-space: normal;
    line-height: 1.45;
  }

  .dropdown-divider {
    height: 1px;
    margin: 6px 10px;
    background: var(--st-glass-border, rgba(255, 255, 255, 0.14));
  }

  .dropdown-item:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.1);
    color: #ffffff;
    transition-delay: 0s;
  }

  .dropdown-item:disabled,
  .liquid-btn:disabled {
    opacity: 0.48;
    cursor: default;
  }
</style>
