mod commands;
mod download;
mod error;
mod logging;
mod sharepoint;
mod state;
mod tray;

use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_notification::{Action, ActionType, NotificationExt};

use state::AppState;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "windows")]
pub(crate) fn std_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    use std::os::windows::process::CommandExt;

    let mut cmd = std::process::Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn std_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    std::process::Command::new(program)
}

#[cfg(target_os = "windows")]
pub(crate) fn tokio_command(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn tokio_command(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    tokio::process::Command::new(program)
}

pub(crate) fn resolve_tool_binary(custom_path: &str, default_bin: &str) -> String {
    let trimmed = custom_path.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(default_bin);
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
            #[cfg(target_os = "windows")]
            {
                let exe = dir.join(format!("{default_bin}.exe"));
                if exe.is_file() {
                    return exe.to_string_lossy().into_owned();
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let candidate = std::path::Path::new(dir).join(default_bin);
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }

    default_bin.to_string()
}

pub(crate) fn validate_http_url(raw: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("URL must use http:// or https:// with a valid host".to_string());
    }
    Ok(parsed)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::new();

    tauri::Builder::default()
        .manage(app_state)
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            #[cfg(desktop)]
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;

            if let Ok(data_dir) = app.path().app_data_dir() {
                app.state::<AppState>()
                    .logger
                    .set_logs_dir(data_dir.join("logs"));
            }

            if let Ok(downloads_dir) = crate::download::manager::default_output_dir(app.handle()) {
                commands::settings::allow_fs_directory(app.handle(), &downloads_dir);
            }

            let status_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                if let Some(st) = status_app.try_state::<AppState>() {
                    let _ =
                        crate::sharepoint::status_server::ensure_helper_url(&status_app, &st).await;
                }
            });

            let _ = app.notification().register_action_types(vec![
                ActionType::builder(crate::sharepoint::extractor_window::ATTENTION_ACTION_TYPE_ID)
                    .actions(vec![
                        Action::builder(
                            crate::sharepoint::extractor_window::ATTENTION_OPEN_ACTION_ID,
                            "Open browser",
                        )
                        .build(),
                    ])
                    .build(),
            ]);
            let notify_handle = app.handle().clone();
            let _ = app.notification().on_action(move |action| {
                let is_attention = action.action_id()
                    == crate::sharepoint::extractor_window::ATTENTION_OPEN_ACTION_ID
                    || (action.action_id() == "tap"
                        && action.notification().map(|n| n.id())
                            == Some(
                                crate::sharepoint::extractor_window::ATTENTION_NOTIFICATION_ID,
                            ));
                if is_attention {
                    let app_handle = notify_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Some(st) = app_handle.try_state::<AppState>() {
                            let _ = crate::sharepoint::extractor_window::focus_browser_window(&st)
                                .await;
                        }
                    });
                }
            });

            tray::init_tray(app.handle())?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    let app = window.app_handle();
                    if let Some(st) = app.try_state::<AppState>() {
                        if st.allow_exit.load(std::sync::atomic::Ordering::Acquire) {
                            return;
                        }
                        let (minimize, close_active_mode) = st
                            .settings
                            .lock()
                            .map(|s| (s.minimize_to_tray, s.close_while_downloading))
                            .unwrap_or((false, state::CloseWhileDownloading::Ask));

                        if tray::has_active_or_queued(&st) {
                            api.prevent_close();
                            match close_active_mode {
                                state::CloseWhileDownloading::Ask => {
                                    tray::show_main_window(app);
                                    let _ = app.emit("app-close-requested", ());
                                }
                                state::CloseWhileDownloading::Tray => {
                                    tray::hide_main_window(app);
                                }
                                state::CloseWhileDownloading::Quit => {
                                    let handle = app.clone();
                                    tauri::async_runtime::spawn(async move {
                                        commands::download::stop_all_and_exit(&handle).await;
                                    });
                                }
                            }
                            return;
                        }

                        if minimize {
                            api.prevent_close();
                            tray::hide_main_window(app);
                        } else {
                            st.allow_exit
                                .store(true, std::sync::atomic::Ordering::Release);
                        }
                    }
                }
                WindowEvent::Focused(_) => {
                    tray::refresh_tray(window.app_handle());
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::preflight::check_dependencies,
            commands::preflight::get_default_downloads_dir,
            commands::settings::load_settings,
            commands::settings::save_settings,
            commands::settings::clear_browser_session,
            commands::settings::reset_app_state,
            commands::settings::ensure_output_dir,
            commands::settings::get_unique_output_path,
            commands::settings::open_output_path,
            commands::settings::open_tool_download_url,
            commands::logs::subscribe_logs,
            commands::logs::clear_logs,
            commands::sharepoint::import_folder_urls,
            commands::sharepoint::focus_browser_window,
            commands::download::start_video_download,
            commands::download::get_runtime_downloads,
            commands::download::clear_runtime_tasks,
            commands::download::resolve_file_conflict,
            commands::download::get_pending_file_conflicts,
            commands::download::check_output_conflict,
            commands::download::cancel_download,
            commands::download::stop_all_downloads,
            commands::download::sync_queue_summary,
            commands::download::hide_to_tray,
            commands::download::confirm_app_exit,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Spout")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(st) = app_handle.try_state::<AppState>()
            {
                st.shutdown_status_server();
                crate::sharepoint::extractor_window::kill_tracked_browser(&st);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{resolve_tool_binary, validate_http_url};

    #[test]
    fn validate_http_url_accepts_https_and_rejects_local_schemes() {
        assert!(validate_http_url("https://tenant.sharepoint.com/sites/test/video.mp4").is_ok());
        assert!(validate_http_url("http://localhost:8080/test").is_ok());
        assert!(validate_http_url("file:///etc/passwd").is_err());
        assert!(validate_http_url("javascript:alert(1)").is_err());
        assert!(validate_http_url("not a url").is_err());
    }

    #[test]
    fn resolve_tool_binary_prefers_explicit_path_and_falls_back_to_default() {
        assert_eq!(
            resolve_tool_binary("  /custom/bin/ffmpeg  ", "ffmpeg"),
            "/custom/bin/ffmpeg"
        );
        assert_eq!(
            resolve_tool_binary("", "nonexistent_spout_tool_xyz"),
            "nonexistent_spout_tool_xyz"
        );
    }
}
