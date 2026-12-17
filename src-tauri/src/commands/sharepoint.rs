use tauri::ipc::Channel;
use tauri::{AppHandle, State};

use crate::sharepoint::extractor_window::{
    focus_browser_window as run_focus_browser_window, import_folder_urls as run_import_folder_urls,
};
use crate::state::AppState;

#[tauri::command]
pub async fn focus_browser_window(state: State<'_, AppState>) -> Result<(), String> {
    run_focus_browser_window(&state).await.map_err(Into::into)
}

#[tauri::command]
pub async fn import_folder_urls(
    app: AppHandle,
    state: State<'_, AppState>,
    folder_urls: Vec<String>,
    recursive: bool,
    sort_type: u8,
    keep_auth_window_open: bool,
    channel: Channel<String>,
) -> Result<Vec<String>, String> {
    for url in &folder_urls {
        crate::validate_http_url(url)?;
    }

    run_import_folder_urls(
        &app,
        &state,
        &folder_urls,
        recursive,
        sort_type,
        keep_auth_window_open,
        |status| {
            let _ = channel.send(status.to_string());
        },
    )
    .await
    .map_err(Into::into)
}
