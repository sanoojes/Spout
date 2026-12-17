use std::path::Path;

use tauri::{AppHandle, Manager, State};
use tauri_plugin_fs::FsExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_store::StoreExt;

use crate::download::manager::{
    default_output_dir, extract_explicit_format, make_unique_output_path, resolve_output_dir,
};
use crate::sharepoint::extractor_window::clear_session_data;
use crate::state::{AppSettings, AppState, OutputFormat, QueueSummary};

const SETTINGS_STORE_FILE: &str = "settings.json";
const SETTINGS_KEY: &str = "appSettings";
const QUEUE_STORE_FILE: &str = "queue.json";

pub(crate) fn allow_fs_directory(app: &AppHandle, dir: &Path) {
    let _ = app.fs_scope().allow_directory(dir, true);
}

#[tauri::command]
pub async fn load_settings(app: AppHandle) -> Result<AppSettings, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = app.store(SETTINGS_STORE_FILE).map_err(|e| e.to_string())?;
        let loaded = store
            .get(SETTINGS_KEY)
            .and_then(|v| serde_json::from_value::<AppSettings>(v).ok())
            .unwrap_or_default()
            .normalized();

        if let Ok(dir) = resolve_output_dir(&app, &loaded.output_path) {
            allow_fs_directory(&app, &dir);
        }

        state.update_concurrency(loaded.concurrency);
        state.logger.set_enabled(loaded.logging)?;
        if let Ok(mut guard) = state.settings.lock() {
            *guard = loaded.clone();
        }

        Ok(loaded)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_settings(app: AppHandle, settings: AppSettings) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let normalized = settings.normalized();
        let dir = resolve_output_dir(&app, &normalized.output_path)?;
        allow_fs_directory(&app, &dir);

        let store = app.store(SETTINGS_STORE_FILE).map_err(|e| e.to_string())?;
        let val = serde_json::to_value(&normalized).map_err(|e| e.to_string())?;
        store.set(SETTINGS_KEY, val);
        store.save().map_err(|e| e.to_string())?;

        state.update_concurrency(normalized.concurrency);
        state.logger.set_enabled(normalized.logging)?;
        if let Ok(mut guard) = state.settings.lock() {
            *guard = normalized;
        }

        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn clear_browser_session(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        clear_session_data(&app, &state).map_err(|e| e.to_string())?;
        state
            .logger
            .info("Cleared persistent SharePoint browser session");
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn reset_app_state(app: AppHandle) -> Result<AppSettings, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let has_active = state.active_downloads.lock().is_ok_and(|m| !m.is_empty())
            || state.active_tasks.lock().is_ok_and(|m| !m.is_empty());
        if has_active {
            return Err("Stop active downloads before resetting app state".to_string());
        }

        if let Ok(mut active) = state.active_conflicts.lock() {
            active.clear();
        }
        if let Ok(mut pending) = state.pending_conflicts.lock() {
            pending.clear();
        }

        clear_session_data(&app, &state).map_err(|e| e.to_string())?;

        let defaults = AppSettings::default();
        let settings_store = app.store(SETTINGS_STORE_FILE).map_err(|e| e.to_string())?;
        settings_store.clear();
        let val = serde_json::to_value(&defaults).map_err(|e| e.to_string())?;
        settings_store.set(SETTINGS_KEY, val);
        settings_store.save().map_err(|e| e.to_string())?;

        let queue_store = app.store(QUEUE_STORE_FILE).map_err(|e| e.to_string())?;
        queue_store.clear();
        queue_store.save().map_err(|e| e.to_string())?;

        if let Ok(dir) = resolve_output_dir(&app, &defaults.output_path) {
            allow_fs_directory(&app, &dir);
        }

        state.update_concurrency(defaults.concurrency);
        state.logger.set_enabled(defaults.logging)?;
        state.logger.clear_all()?;
        if let Ok(mut guard) = state.settings.lock() {
            *guard = defaults.clone();
        }
        if let Ok(mut rt) = state.runtime_tasks.lock() {
            rt.clear();
        }
        if let Ok(mut summary) = state.queue_summary.lock() {
            *summary = QueueSummary::default();
        }
        state.notify_status_change();
        if let Ok(mut cancels) = state.task_cancels.lock() {
            cancels.clear();
        }
        state.dash_host_gate.clear();

        Ok(defaults)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ensure_output_dir(app: AppHandle, path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = resolve_output_dir(&app, &path)?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        allow_fs_directory(&app, &dir);
        Ok(dir.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn open_output_path(app: AppHandle, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err("Path cannot be empty".to_string());
        }
        let target = std::fs::canonicalize(trimmed)
            .map_err(|_| "File or folder not found on disk".to_string())?;

        let state = app.state::<AppState>();
        let configured_output = state
            .settings
            .lock()
            .map(|s| s.output_path.clone())
            .unwrap_or_default();

        let mut allowed_roots = Vec::new();
        if let Ok(dir) = default_output_dir(&app)
            && let Ok(canon) = std::fs::canonicalize(dir)
        {
            allowed_roots.push(canon);
        }
        if let Ok(dir) = resolve_output_dir(&app, &configured_output)
            && let Ok(canon) = std::fs::canonicalize(dir)
        {
            allowed_roots.push(canon);
        }

        let in_output_dir = allowed_roots.iter().any(|root| target.starts_with(root));
        let is_known_output = in_output_dir
            || state.runtime_tasks.lock().is_ok_and(|tasks| {
                tasks.values().any(|task| {
                    !task.output_path.is_empty()
                        && std::fs::canonicalize(&task.output_path)
                            .is_ok_and(|known| known == target)
                })
            });

        if !is_known_output {
            return Err("Path is outside the allowed download directory".to_string());
        }

        app.opener()
            .open_path(target.to_string_lossy().into_owned(), None::<&str>)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn resolve_tool_download_url(tool: &str) -> Option<&'static str> {
    match tool {
        "ffmpeg" => Some("https://ffmpeg.org/download.html"),
        "ytdlp" => Some("https://github.com/yt-dlp/yt-dlp#installation"),
        "browser" => Some("https://www.chromium.org/getting-involved/download-chromium/"),
        _ => None,
    }
}

#[tauri::command]
pub async fn open_tool_download_url(app: AppHandle, tool: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let url = resolve_tool_download_url(tool.trim())
            .ok_or_else(|| "Unknown tool identifier".to_string())?;
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::resolve_tool_download_url;

    #[test]
    fn resolve_tool_download_url_matches_known_tools_and_rejects_others() {
        assert_eq!(
            resolve_tool_download_url("ffmpeg"),
            Some("https://ffmpeg.org/download.html")
        );
        assert_eq!(
            resolve_tool_download_url("ytdlp"),
            Some("https://github.com/yt-dlp/yt-dlp#installation")
        );
        assert_eq!(
            resolve_tool_download_url("browser"),
            Some("https://www.chromium.org/getting-involved/download-chromium/")
        );
        assert_eq!(resolve_tool_download_url("https://evil.example"), None);
    }
}

#[tauri::command]
pub fn get_unique_output_path(
    app: AppHandle,
    state: State<'_, AppState>,
    out_dir: String,
    title: String,
    output_format: Option<OutputFormat>,
) -> Result<String, String> {
    let dir = resolve_output_dir(&app, &out_dir)?;
    let default_fmt = state
        .settings
        .lock()
        .map(|s| s.output_format)
        .unwrap_or_default();
    let format = output_format
        .or_else(|| extract_explicit_format(&title))
        .unwrap_or(default_fmt);
    Ok(make_unique_output_path(&dir, &title, format)
        .to_string_lossy()
        .into_owned())
}
