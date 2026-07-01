use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use silverturn_tauri_bridge::{
    AddCloneOperationDto, AppErrorDto, EditHistoryStateDto, EditRevisionUpdateDto, GpuStatusDto, ImagePointDto, ImageRecordDto, ImageRectDto, PreviewReadyEventDto,
    PreviewFailedEventDto, PreviewProxyResolutionDto, PreviewRequestDto, PreviewSizeDto, ProjectExportSettingsDto,
    ProjectLoadResultDto, ProjectSaveResultDto, RenderPresetDto, RetouchMutationResultDto, RetouchOperationDto,
    RetouchToolDto, TauriBridgeState, ThumbnailFailedEventDto, ThumbnailReadyEventDto,
    ThumbnailRequestDto, WbDensityPolicyDto,
};
use silverturn_tauri_bridge::{
    ExportCancelledEventDto, ExportCompletedEventDto, ExportFailedEventDto, ExportJobDto,
    ExportJobStateDto, ExportProgressEventDto, ExportRequestDto,
};
use silverturn_tauri_bridge::{
    cached_preview_file, current_gpu_status, execute_export_task, execute_preview_task, execute_thumbnail_task, PreparedExportTask,
    PreparedPreviewTask, PreparedThumbnailTask,
};
use tauri::{AppHandle, Emitter, Manager, State};

const PREVIEW_CACHE_MAX_FILES: usize = 512;
const SUPPORTED_IMAGE_EXTENSIONS: &[&str] = &[
    "rw2", "fff", "dng", "arw", "cr3", "cr2", "nef", "raf", "orf", "png", "jpg",
    "jpeg", "tif", "tiff",
];

fn is_supported_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            let ext = ext.to_ascii_lowercase();
            SUPPORTED_IMAGE_EXTENSIONS.contains(&ext.as_str())
        })
        .unwrap_or(false)
}

fn no_supported_images_error(root: &Path) -> AppErrorDto {
    AppErrorDto {
        code: "noSupportedImages".to_string(),
        message: "No supported image files were found in the selected folder.".to_string(),
        detail: Some(root.display().to_string()),
    }
}

fn folder_read_error(root: &Path, err: std::io::Error) -> AppErrorDto {
    AppErrorDto {
        code: "folderReadFailed".to_string(),
        message: format!("Failed to read image folder: {err}"),
        detail: Some(root.display().to_string()),
    }
}

fn collect_supported_image_paths(root: &Path) -> Result<Vec<PathBuf>, AppErrorDto> {
    if !root.is_dir() {
        return Err(AppErrorDto::invalid_path(root));
    }
    let mut paths = Vec::new();
    collect_supported_image_paths_inner(root, &mut paths)?;
    paths.sort_by_key(|path| path.to_string_lossy().to_ascii_lowercase());
    if paths.is_empty() {
        return Err(no_supported_images_error(root));
    }
    Ok(paths)
}

fn collect_supported_image_paths_inner(
    root: &Path,
    paths: &mut Vec<PathBuf>,
) -> Result<(), AppErrorDto> {
    let entries = fs::read_dir(root).map_err(|err| folder_read_error(root, err))?;
    for entry in entries {
        let entry = entry.map_err(|err| folder_read_error(root, err))?;
        let file_type = entry.file_type().map_err(|err| folder_read_error(root, err))?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_supported_image_paths_inner(&path, paths)?;
        } else if file_type.is_file() && is_supported_image_path(&path) {
            paths.push(path);
        }
    }
    Ok(())
}

struct AppState {
    bridge: Mutex<TauriBridgeState>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            bridge: Mutex::new(TauriBridgeState::new()),
        }
    }
}

#[tauri::command]
fn list_images(state: State<'_, AppState>) -> Result<Vec<ImageRecordDto>, AppErrorDto> {
    let bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    Ok(bridge.list_images())
}

#[tauri::command]
fn set_image_paths(
    paths: Vec<String>,
    state: State<'_, AppState>,
) -> Result<Vec<ImageRecordDto>, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    let paths = paths.into_iter().map(PathBuf::from);
    bridge.replace_paths(paths);
    Ok(bridge.list_images())
}

#[tauri::command]
fn set_image_folder(
    path: String,
    state: State<'_, AppState>,
) -> Result<Vec<ImageRecordDto>, AppErrorDto> {
    let paths = collect_supported_image_paths(Path::new(&path))?;
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.replace_paths(paths);
    Ok(bridge.list_images())
}
#[tauri::command]
fn select_image(image_id: u64, state: State<'_, AppState>) -> Result<(), AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.select_image(image_id)
}

#[tauri::command]
fn get_gpu_status() -> Option<GpuStatusDto> {
    current_gpu_status()
}
#[tauri::command]
fn request_preview(
    app: AppHandle,
    image_id: u64,
    preview_size: PreviewSizeDto,
    proxy_resolution: Option<PreviewProxyResolutionDto>,
    state: State<'_, AppState>,
) -> Result<PreviewRequestDto, AppErrorDto> {
    let (mut request, task) = {
        let mut bridge = state
            .bridge
            .lock()
            .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
        let request = bridge.request_preview_with_proxy_resolution(
            image_id,
            preview_size,
            proxy_resolution.unwrap_or_default(),
        )?;
        let task = bridge.prepare_preview_task(&request, &preview_cache_root())?;
        (request, task)
    };
    if let Some(rendered) = cached_preview_file(&task) {
        request.cached_url = Some(file_url_for_path(&rendered.path));
        request.cached_width = Some(rendered.width);
        request.cached_height = Some(rendered.height);
        request.cache_hit = Some(true);
        return Ok(request);
    }
    spawn_preview_worker(app, request.clone(), task);
    Ok(request)
}

#[tauri::command]
fn set_exposure(
    image_id: u64,
    exposure: f32,
    state: State<'_, AppState>,
) -> Result<u64, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.set_exposure(image_id, exposure)
}

#[tauri::command]
fn set_negative_inversion(
    image_id: u64,
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<u64, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.set_negative_inversion(image_id, enabled)
}

#[tauri::command]
fn set_negative_inversion_loaded_set(
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<Vec<EditRevisionUpdateDto>, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    Ok(bridge.set_negative_inversion_loaded_set(enabled))
}
#[tauri::command]
fn set_render_preset(
    image_id: u64,
    preset: RenderPresetDto,
    state: State<'_, AppState>,
) -> Result<u64, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.set_render_preset(image_id, preset)
}

#[tauri::command]
fn set_wb_density_policy(
    image_id: u64,
    policy: WbDensityPolicyDto,
    state: State<'_, AppState>,
) -> Result<u64, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.set_wb_density_policy(image_id, policy)
}

#[tauri::command]
fn set_color_mix_matrix(
    image_id: u64,
    matrix: [[f32; 3]; 3],
    state: State<'_, AppState>,
) -> Result<u64, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.set_color_mix_matrix(image_id, matrix)
}

#[tauri::command]
fn set_inversion_regions(
    image_id: u64,
    image_region: Option<ImageRectDto>,
    base_region: Option<ImageRectDto>,
    state: State<'_, AppState>,
) -> Result<u64, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.set_inversion_regions(image_id, image_region, base_region)
}

#[tauri::command]
fn request_thumbnail(
    app: AppHandle,
    image_id: u64,
    state: State<'_, AppState>,
) -> Result<ThumbnailRequestDto, AppErrorDto> {
    let (request, task) = {
        let mut bridge = state
            .bridge
            .lock()
            .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
        let request = bridge.request_thumbnail(image_id)?;
        let task = bridge.prepare_thumbnail_task(&request, &preview_cache_root())?;
        (request, task)
    };
    spawn_thumbnail_worker(app, request.clone(), task);
    Ok(request)
}

#[tauri::command]
fn request_thumbnails(
    app: AppHandle,
    image_ids: Vec<u64>,
    state: State<'_, AppState>,
) -> Result<Vec<ThumbnailRequestDto>, AppErrorDto> {
    let (requests, tasks) = {
        let mut bridge = state
            .bridge
            .lock()
            .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
        let requests = bridge.request_thumbnails(image_ids)?;
        let cache_root = preview_cache_root();
        let tasks = requests
            .iter()
            .map(|request| bridge.prepare_thumbnail_task(request, &cache_root))
            .collect::<Result<Vec<_>, _>>()?;
        (requests, tasks)
    };
    for (request, task) in requests.iter().cloned().zip(tasks) {
        spawn_thumbnail_worker(app.clone(), request, task);
    }
    Ok(requests)
}

#[tauri::command]
fn set_retouch_tool(
    tool: RetouchToolDto,
    state: State<'_, AppState>,
) -> Result<RetouchToolDto, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    Ok(bridge.set_retouch_tool(tool))
}

#[tauri::command]
fn set_clone_source(
    image_id: u64,
    point: ImagePointDto,
    state: State<'_, AppState>,
) -> Result<ImagePointDto, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.set_clone_source(image_id, point)
}

#[tauri::command]
fn add_clone_operation(
    app: AppHandle,
    image_id: u64,
    request: AddCloneOperationDto,
    state: State<'_, AppState>,
) -> Result<RetouchMutationResultDto, AppErrorDto> {
    let (result, preview_request, preview_task, thumbnail_request, thumbnail_task) = {
        let mut bridge = state
            .bridge
            .lock()
            .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
        let result = bridge.add_clone_operation(image_id, request)?;
        let cache_root = preview_cache_root();
        let preview_request = bridge.request_preview(image_id, PreviewSizeDto::Fit)?;
        let preview_task = bridge.prepare_preview_task(&preview_request, &cache_root)?;
        let thumbnail_request = bridge.request_thumbnail(image_id)?;
        let thumbnail_task = bridge.prepare_thumbnail_task(&thumbnail_request, &cache_root)?;
        (
            result,
            preview_request,
            preview_task,
            thumbnail_request,
            thumbnail_task,
        )
    };
    spawn_preview_worker(app.clone(), preview_request, preview_task);
    spawn_thumbnail_worker(app, thumbnail_request, thumbnail_task);
    Ok(result)
}

#[tauri::command]
fn list_retouch_operations(
    image_id: u64,
    state: State<'_, AppState>,
) -> Result<Vec<RetouchOperationDto>, AppErrorDto> {
    let bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.list_retouch_operations(image_id)
}

#[tauri::command]
fn select_retouch_operation(
    image_id: u64,
    operation_id: u64,
    state: State<'_, AppState>,
) -> Result<RetouchOperationDto, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.select_retouch_operation(image_id, operation_id)
}

#[tauri::command]
fn delete_retouch_operation(
    app: AppHandle,
    image_id: u64,
    operation_id: u64,
    state: State<'_, AppState>,
) -> Result<RetouchMutationResultDto, AppErrorDto> {
    let (result, preview_request, preview_task, thumbnail_request, thumbnail_task) = {
        let mut bridge = state
            .bridge
            .lock()
            .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
        let result = bridge.delete_retouch_operation(image_id, operation_id)?;
        let cache_root = preview_cache_root();
        let preview_request = bridge.request_preview(image_id, PreviewSizeDto::Fit)?;
        let preview_task = bridge.prepare_preview_task(&preview_request, &cache_root)?;
        let thumbnail_request = bridge.request_thumbnail(image_id)?;
        let thumbnail_task = bridge.prepare_thumbnail_task(&thumbnail_request, &cache_root)?;
        (
            result,
            preview_request,
            preview_task,
            thumbnail_request,
            thumbnail_task,
        )
    };
    spawn_preview_worker(app.clone(), preview_request, preview_task);
    spawn_thumbnail_worker(app, thumbnail_request, thumbnail_task);
    Ok(result)
}

#[tauri::command]
fn start_export(
    app: AppHandle,
    request: ExportRequestDto,
    state: State<'_, AppState>,
) -> Result<ExportJobDto, AppErrorDto> {
    let (job, tasks) = {
        let mut bridge = state
            .bridge
            .lock()
            .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
        let tasks = bridge.prepare_export_tasks(&request)?;
        let job = bridge.start_export(request)?;
        (job, tasks)
    };
    spawn_export_worker(app, job.job_id, tasks);
    Ok(job)
}

#[tauri::command]
fn cancel_export(job_id: u64, state: State<'_, AppState>) -> Result<(), AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.cancel_export(job_id)
}

#[tauri::command]
fn list_export_jobs(state: State<'_, AppState>) -> Result<Vec<ExportJobStateDto>, AppErrorDto> {
    let bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    Ok(bridge.list_export_jobs())
}

#[tauri::command]
fn save_project(
    path: String,
    export_settings: Option<ProjectExportSettingsDto>,
    state: State<'_, AppState>,
) -> Result<ProjectSaveResultDto, AppErrorDto> {
    let json = {
        let bridge = state
            .bridge
            .lock()
            .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
        bridge.project_json(export_settings)?
    };
    fs::write(&path, json).map_err(|err| AppErrorDto::project_save_failed(err.to_string()))?;
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    Ok(bridge.mark_project_saved(path))
}

#[tauri::command]
fn load_project(
    path: String,
    state: State<'_, AppState>,
) -> Result<ProjectLoadResultDto, AppErrorDto> {
    let json = fs::read_to_string(&path)
        .map_err(|err| AppErrorDto::project_load_failed(err.to_string()))?;
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.load_project_json(&json, Some(path))
}

#[tauri::command]
fn new_project(state: State<'_, AppState>) -> Result<ProjectLoadResultDto, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    Ok(bridge.new_project())
}

#[tauri::command]
fn undo_edit_state(state: State<'_, AppState>) -> Result<EditHistoryStateDto, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.undo_edit_state()
}

#[tauri::command]
fn redo_edit_state(state: State<'_, AppState>) -> Result<EditHistoryStateDto, AppErrorDto> {
    let mut bridge = state
        .bridge
        .lock()
        .map_err(|_| AppErrorDto::internal("Bridge state lock is poisoned."))?;
    bridge.redo_edit_state()
}

fn preview_cache_root() -> PathBuf {
    std::env::temp_dir().join("silverturn-tauri-preview-cache")
}

fn prune_preview_cache(root: &Path, max_files: usize) -> std::io::Result<usize> {
    if max_files == 0 {
        return Ok(0);
    }
    let Ok(entries) = fs::read_dir(root) else {
        return Ok(0);
    };
    let mut files = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("png") {
                return None;
            }
            let modified = entry.metadata().and_then(|metadata| metadata.modified()).ok();
            Some((path, modified))
        })
        .collect::<Vec<_>>();
    if files.len() <= max_files {
        return Ok(0);
    }
    files.sort_by_key(|(_, modified)| *modified);
    let remove_count = files.len() - max_files;
    let mut removed = 0;
    for (path, _) in files.into_iter().take(remove_count) {
        match fs::remove_file(path) {
            Ok(()) => removed += 1,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(removed)
}

fn file_url_for_path(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

fn spawn_preview_worker(app: AppHandle, request: PreviewRequestDto, task: PreparedPreviewTask) {
    std::thread::spawn(move || {
        let _ = prune_preview_cache(&preview_cache_root(), PREVIEW_CACHE_MAX_FILES);
        match execute_preview_task(&task) {
            Ok(rendered) => {
                let event = PreviewReadyEventDto {
                    image_id: request.image_id,
                    edit_revision: request.edit_revision,
                    preview_size: request.preview_size,
                    proxy_resolution: request.proxy_resolution,
                    preview_job_id: request.preview_job_id,
                    url: file_url_for_path(&rendered.path),
                    width: Some(rendered.width),
                    height: Some(rendered.height),
                };
                let _ = app.emit("preview://ready", event);
            }
            Err(error) => {
                let event = PreviewFailedEventDto {
                    image_id: request.image_id,
                    edit_revision: request.edit_revision,
                    preview_size: request.preview_size,
                    proxy_resolution: request.proxy_resolution,
                    preview_job_id: request.preview_job_id,
                    error,
                };
                let _ = app.emit("preview://failed", event);
            }
        }
    });
}

fn spawn_thumbnail_worker(app: AppHandle, request: ThumbnailRequestDto, task: PreparedThumbnailTask) {
    std::thread::spawn(move || {
        let _ = prune_preview_cache(&preview_cache_root(), PREVIEW_CACHE_MAX_FILES);
        match execute_thumbnail_task(&task) {
            Ok(rendered) => {
                let event = ThumbnailReadyEventDto {
                    image_id: request.image_id,
                    edit_revision: request.edit_revision,
                    thumbnail_job_id: request.thumbnail_job_id,
                    url: file_url_for_path(&rendered.path),
                    width: Some(rendered.width),
                    height: Some(rendered.height),
                };
                let _ = app.emit("thumbnail://ready", event);
            }
            Err(error) => {
                let event = ThumbnailFailedEventDto {
                    image_id: request.image_id,
                    edit_revision: request.edit_revision,
                    thumbnail_job_id: request.thumbnail_job_id,
                    error,
                };
                let _ = app.emit("thumbnail://failed", event);
            }
        }
    });
}

fn emit_export_started(app: &AppHandle, event: ExportJobStateDto) {
    let _ = app.emit("export://started", event);
}

fn emit_export_progress(app: &AppHandle, event: ExportProgressEventDto) {
    let _ = app.emit("export://progress", event);
}

fn emit_export_completed(app: &AppHandle, event: ExportCompletedEventDto) {
    let _ = app.emit("export://completed", event);
}

fn emit_export_failed(app: &AppHandle, event: ExportFailedEventDto) {
    let _ = app.emit("export://failed", event);
}

fn emit_export_cancelled(app: &AppHandle, event: ExportCancelledEventDto) {
    let _ = app.emit("export://cancelled", event);
}

fn spawn_export_worker(app: AppHandle, job_id: u64, tasks: Vec<PreparedExportTask>) {
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        match state.bridge.lock() {
            Ok(mut bridge) => match bridge.mark_export_started(job_id) {
                Ok(started) => emit_export_started(&app, started),
                Err(error) => {
                    let failed = ExportFailedEventDto { job_id, error };
                    emit_export_failed(&app, failed);
                    return;
                }
            },
            Err(_) => {
                let failed = ExportFailedEventDto {
                    job_id,
                    error: AppErrorDto::internal("Bridge state lock is poisoned."),
                };
                emit_export_failed(&app, failed);
                return;
            }
        }

        for (index, task) in tasks.iter().enumerate() {
            match state.bridge.lock() {
                Ok(bridge) => {
                    if bridge.is_export_cancelled(job_id) {
                        if let Ok(event) = bridge.export_cancelled_event(job_id) {
                            emit_export_cancelled(&app, event);
                        }
                        return;
                    }
                }
                Err(_) => {
                    let failed = ExportFailedEventDto {
                        job_id,
                        error: AppErrorDto::internal("Bridge state lock is poisoned."),
                    };
                    emit_export_failed(&app, failed);
                    return;
                }
            }

            if let Err(error) = execute_export_task(task) {
                match state.bridge.lock() {
                    Ok(mut bridge) => {
                        let failed = bridge
                            .mark_export_failed(job_id, error.clone())
                            .unwrap_or(ExportFailedEventDto { job_id, error });
                        emit_export_failed(&app, failed);
                    }
                    Err(_) => {
                        let failed = ExportFailedEventDto {
                            job_id,
                            error: AppErrorDto::internal("Bridge state lock is poisoned."),
                        };
                        emit_export_failed(&app, failed);
                    }
                }
                return;
            }

            match state.bridge.lock() {
                Ok(mut bridge) => {
                    if bridge.is_export_cancelled(job_id) {
                        if let Ok(event) = bridge.export_cancelled_event(job_id) {
                            emit_export_cancelled(&app, event);
                        }
                        return;
                    }
                    let image_id = task.image_id;
                    let message = Some(format!("Exported {}", task.display_name()));
                    match bridge.mark_export_progress(job_id, index + 1, Some(image_id), message) {
                        Ok(progress) => emit_export_progress(&app, progress),
                        Err(error) => {
                            let failed = bridge
                                .mark_export_failed(job_id, error.clone())
                                .unwrap_or(ExportFailedEventDto { job_id, error });
                            emit_export_failed(&app, failed);
                            return;
                        }
                    }
                }
                Err(_) => {
                    let failed = ExportFailedEventDto {
                        job_id,
                        error: AppErrorDto::internal("Bridge state lock is poisoned."),
                    };
                    emit_export_failed(&app, failed);
                    return;
                }
            }
        }

        match state.bridge.lock() {
            Ok(mut bridge) => match bridge.mark_export_completed(job_id) {
                Ok(completed) => emit_export_completed(&app, completed),
                Err(error) => {
                    let failed = bridge
                        .mark_export_failed(job_id, error.clone())
                        .unwrap_or(ExportFailedEventDto { job_id, error });
                    emit_export_failed(&app, failed);
                }
            },
            Err(_) => {
                let failed = ExportFailedEventDto {
                    job_id,
                    error: AppErrorDto::internal("Bridge state lock is poisoned."),
                };
                emit_export_failed(&app, failed);
            }
        };
    });
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let _ = app.handle();
            let _ = prune_preview_cache(&preview_cache_root(), PREVIEW_CACHE_MAX_FILES);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_images,
            set_image_paths,
            set_image_folder,
            select_image,
            request_preview,
            get_gpu_status,
            set_exposure,
            set_negative_inversion,
            set_negative_inversion_loaded_set,
            set_render_preset,
            set_wb_density_policy,
            set_color_mix_matrix,
            set_inversion_regions,
            request_thumbnail,
            request_thumbnails,
            set_retouch_tool,
            set_clone_source,
            add_clone_operation,
            list_retouch_operations,
            select_retouch_operation,
            delete_retouch_operation,
            start_export,
            cancel_export,
            list_export_jobs,
            save_project,
            load_project,
            new_project,
            undo_edit_state,
            redo_edit_state,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SilverTurn Tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("{prefix}_{nanos}"))
    }

    #[test]
    fn app_state_starts_empty() {
        let state = AppState::default();
        let bridge = state.bridge.lock().unwrap();

        assert!(bridge.list_images().is_empty());
    }

    #[test]
    fn collect_supported_image_paths_recurses_and_filters_extensions() {
        let root = unique_temp_dir("silverturn_tauri_folder_import");
        let nested = root.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("A.RW2"), b"raw").unwrap();
        fs::write(root.join("notes.txt"), b"skip").unwrap();
        fs::write(nested.join("scan.dng"), b"raw").unwrap();
        fs::write(nested.join("thumb.PNG"), b"png").unwrap();

        let paths = collect_supported_image_paths(&root).unwrap();
        let names = paths
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
            .collect::<Vec<_>>();

        assert_eq!(names, vec!["A.RW2", "scan.dng", "thumb.PNG"]);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn collect_supported_image_paths_reports_empty_supported_set() {
        let root = unique_temp_dir("silverturn_tauri_empty_folder_import");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("notes.txt"), b"skip").unwrap();

        let err = collect_supported_image_paths(&root).unwrap_err();

        assert_eq!(err.code, "noSupportedImages");

        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn prune_preview_cache_keeps_png_count_bounded() {
        let root = unique_temp_dir("silverturn_tauri_prune_cache");
        fs::create_dir_all(&root).unwrap();
        for index in 0..4 {
            fs::write(root.join(format!("preview_{index}.png")), b"png").unwrap();
        }
        fs::write(root.join("keep.txt"), b"text").unwrap();

        let removed = prune_preview_cache(&root, 2).unwrap();
        let png_count = fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("png"))
            .count();

        assert_eq!(removed, 2);
        assert_eq!(png_count, 2);
        assert!(root.join("keep.txt").exists());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn prune_preview_cache_ignores_missing_root() {
        let root = unique_temp_dir("silverturn_tauri_missing_cache");

        let removed = prune_preview_cache(&root, 2).unwrap();

        assert_eq!(removed, 0);
    }
}









