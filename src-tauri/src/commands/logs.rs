use tauri::State;
use tauri::ipc::Channel;

use crate::logging::LogEntry;
use crate::state::AppState;

#[tauri::command]
pub fn subscribe_logs(state: State<'_, AppState>, channel: Channel<LogEntry>) -> Vec<LogEntry> {
    state.logger.subscribe(channel)
}

#[tauri::command]
pub fn clear_logs(state: State<'_, AppState>) -> Result<(), String> {
    state.logger.clear_all()
}
