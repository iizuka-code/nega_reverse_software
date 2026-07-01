<script lang="ts">
  let {
    projectPath,
    projectDirty,
    disabled,
    onProjectPathInput,
    onSaveProject,
    onLoadProject,
    onNewProject,
  }: {
    projectPath: string;
    projectDirty: boolean;
    disabled: boolean;
    onProjectPathInput: (path: string) => void;
    onSaveProject: () => void;
    onLoadProject: () => void;
    onNewProject: () => void;
  } = $props();
</script>

<section class="panel project-panel" aria-label="Project">
  <header>Project</header>
  <label for="project-path">
    <span>Project file</span>
    <strong>{projectDirty ? "unsaved" : "saved"}</strong>
  </label>
  <input
    id="project-path"
    type="text"
    value={projectPath}
    disabled={disabled}
    oninput={(event) => onProjectPathInput(event.currentTarget.value)}
  />
  <div class="project-panel__actions">
    <button type="button" disabled={disabled || projectPath.trim() === ""} onclick={onSaveProject}>Save</button>
    <button type="button" disabled={disabled || projectPath.trim() === ""} onclick={onLoadProject}>Load</button>
    <button type="button" disabled={disabled} onclick={onNewProject}>New</button>
  </div>
</section>
