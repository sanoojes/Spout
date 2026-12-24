use tauri::{AppHandle, Manager, State};

use crate::download::manager::{
    VideoTaskRequest, base_output_path, cancel_all_tasks, cancel_task, execute_video_task,
    extract_explicit_format, resolve_output_dir,
};
use crate::state::{
    AppSettings, AppState, FileConflictDecision, FileConflictPrompt, OutputFormat, QueueSummary,
    RuntimeTaskSnapshot,
};

#[tauri::command]
pub async fn start_video_download(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: u64,
    video_url: String,
    custom_title: Option<String>,
    output_format: Option<OutputFormat>,
    settings: AppSettings,
) -> Result<(), String> {
    crate::validate_http_url(&video_url)?;

    let mut effective_settings = settings.normalized();
    if let Ok(saved) = state.settings.lock() {
        effective_settings
            .ffmpeg_path
            .clone_from(&saved.ffmpeg_path);
        effective_settings.ytdlp_path.clone_from(&saved.ytdlp_path);
        effective_settings
            .browser_path
            .clone_from(&saved.browser_path);
    }

    if !state.begin_runtime_task(task_id, &video_url) {
        return Ok(());
    }
    let cancel = state.register_task_cancel(task_id);

    tauri::async_runtime::spawn(async move {
        let app_state = app.state::<AppState>();
        execute_video_task(
            &app,
            &app_state,
            VideoTaskRequest {
                task_id,
                video_url,
                custom_title,
                output_format,
                settings: effective_settings,
                cancel,
            },
        )
        .await;
    });
    Ok(())
}

#[tauri::command]
pub fn get_runtime_downloads(state: State<'_, AppState>) -> Vec<RuntimeTaskSnapshot> {
    state.runtime_task_snapshots()
}

#[tauri::command]
pub fn clear_runtime_tasks(state: State<'_, AppState>, task_ids: Vec<u64>) {
    state.clear_runtime_tasks(&task_ids);
}

#[tauri::command]
pub fn resolve_file_conflict(
    state: State<'_, AppState>,
    task_id: u64,
    decision: FileConflictDecision,
) {
    state.resolve_conflict(task_id, decision);
}

#[tauri::command]
pub fn get_pending_file_conflicts(state: State<'_, AppState>) -> Vec<FileConflictPrompt> {
    state.pending_conflict_prompts()
}

#[tauri::command]
pub async fn check_output_conflict(
    app: AppHandle,
    out_dir: String,
    title: String,
    output_format: Option<OutputFormat>,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let dir = resolve_output_dir(&app, &out_dir)?;
        let default_fmt = state
            .settings
            .lock()
            .map(|s| s.output_format)
            .unwrap_or_default();
        let format = output_format
            .or_else(|| extract_explicit_format(&title))
            .unwrap_or(default_fmt);
        Ok(base_output_path(&dir, &title, format).exists())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_download(state: State<'_, AppState>, task_id: u64) {
    cancel_task(&state, task_id);
}

#[tauri::command]
pub fn stop_all_downloads(state: State<'_, AppState>) {
    cancel_all_tasks(&state);
}

#[tauri::command]
pub fn sync_queue_summary(
    state: State<'_, AppState>,
    queued: usize,
    completed: usize,
    failed: usize,
    startable: Option<usize>,
) {
    if let Ok(mut summary) = state.queue_summary.lock() {
        *summary = QueueSummary {
            queued,
            completed,
            failed,
            startable: startable.unwrap_or(0),
        };
    }
    state.notify_status_change();
}

#[tauri::command]
pub fn hide_to_tray(app: AppHandle) {
    crate::tray::hide_main_window(&app);
}

pub async fn stop_all_and_exit(app: &AppHandle) {
    let state = app.state::<AppState>();
    cancel_all_tasks(&state);

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(1200);
    loop {
        let has_active = state
            .active_tasks
            .lock()
            .map(|m| !m.is_empty())
            .unwrap_or(false);
        if !has_active || tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    }

    crate::sharepoint::extractor_window::kill_tracked_browser(&state);
    state
        .allow_exit
        .store(true, std::sync::atomic::Ordering::Release);
    app.exit(0);
}

#[tauri::command]
pub async fn confirm_app_exit(app: AppHandle) {
    stop_all_and_exit(&app).await;
}
