use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_opener::OpenerExt;

use crate::commands::settings::allow_fs_directory;
use crate::download::manager::{cancel_all_tasks, resolve_output_dir};
use crate::sharepoint::extractor_window::{focus_browser_window, kill_tracked_browser};
use crate::state::{AppState, CloseWhileDownloading};

const TRAY_ID: &str = "main-tray";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrayLayoutKey {
    sign_in_pending: bool,
    show_start: bool,
    show_stop: bool,
    show_browser: bool,
    show_logs: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TrayView {
    layout: TrayLayoutKey,
    status_text: String,
    tooltip: String,
    toggle_text: String,
    start_text: String,
    stop_text: String,
    browser_text: String,
}

#[derive(Clone, Debug)]
struct TrayInputs {
    window_visible: bool,
    sign_in_pending: bool,
    active_count: usize,
    single_active_title: Option<String>,
    avg_progress: u8,
    queued: usize,
    startable: usize,
    completed: usize,
    failed: usize,
    has_browser: bool,
}

struct TrayMenuHandles {
    status_item: MenuItem<Wry>,
    toggle_item: MenuItem<Wry>,
    start_item: Option<MenuItem<Wry>>,
    stop_item: Option<MenuItem<Wry>>,
    browser_item: Option<MenuItem<Wry>>,
}

struct TrayRuntime {
    handles: TrayMenuHandles,
    last_view: Option<TrayView>,
}

pub struct TrayControls {
    tray: TrayIcon<Wry>,
    runtime: Mutex<TrayRuntime>,
}

fn truncate_title(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn format_tray_view(inputs: &TrayInputs) -> TrayView {
    let toggle_text = if inputs.window_visible {
        "Hide to tray".to_string()
    } else {
        "Show Spout".to_string()
    };

    let (status_text, tooltip) = if inputs.sign_in_pending {
        (
            "Sign-in required in browser".to_string(),
            "Spout — Sign-in required in browser".to_string(),
        )
    } else if inputs.active_count > 0 {
        let mut details = if inputs.active_count == 1
            && let Some(ref title) = inputs.single_active_title
        {
            format!("{} ({}%)", truncate_title(title, 28), inputs.avg_progress)
        } else {
            format!("{} active ({}%)", inputs.active_count, inputs.avg_progress)
        };
        if inputs.queued > 0 {
            details.push_str(&format!(", {} queued", inputs.queued));
        }
        (
            format!("Downloading · {details}"),
            format!("Spout — {details}"),
        )
    } else if inputs.queued > 0 {
        let text = format!("{} queued", inputs.queued);
        (format!("Queue · {text}"), format!("Spout — {text}"))
    } else if inputs.startable > 0 {
        let text = format!("{} ready in queue", inputs.startable);
        (format!("Idle · {text}"), format!("Spout — {text}"))
    } else if inputs.completed > 0 || inputs.failed > 0 {
        let mut parts = Vec::new();
        if inputs.completed > 0 {
            parts.push(format!("{} completed", inputs.completed));
        }
        if inputs.failed > 0 {
            parts.push(format!("{} failed", inputs.failed));
        }
        let summary = parts.join(", ");
        (format!("Idle · {summary}"), format!("Spout — {summary}"))
    } else {
        ("Idle".to_string(), "Spout — Idle".to_string())
    };

    let stop_count = inputs.active_count + inputs.queued;
    let show_start = inputs.startable > 0;
    let show_stop = stop_count > 0;
    let show_browser = inputs.has_browser || inputs.sign_in_pending;
    let show_logs = inputs.failed > 0;

    let start_text = format!("Start queue ({})", inputs.startable);
    let stop_text = format!("Stop all downloads ({stop_count})");
    let browser_text = if inputs.sign_in_pending {
        "Open browser (sign-in needed)".to_string()
    } else {
        "Open browser window".to_string()
    };

    TrayView {
        layout: TrayLayoutKey {
            sign_in_pending: inputs.sign_in_pending,
            show_start,
            show_stop,
            show_browser,
            show_logs,
        },
        status_text,
        tooltip,
        toggle_text,
        start_text,
        stop_text,
        browser_text,
    }
}

fn build_tray_menu(
    app: &AppHandle,
    view: &TrayView,
) -> tauri::Result<(Menu<Wry>, TrayMenuHandles)> {
    let status_item = MenuItem::with_id(app, "status", &view.status_text, false, None::<&str>)?;
    let toggle_item =
        MenuItem::with_id(app, "toggle_window", &view.toggle_text, true, None::<&str>)?;

    let start_item = if view.layout.show_start {
        Some(MenuItem::with_id(
            app,
            "start_queue",
            &view.start_text,
            true,
            None::<&str>,
        )?)
    } else {
        None
    };

    let stop_item = if view.layout.show_stop {
        Some(MenuItem::with_id(
            app,
            "stop_all",
            &view.stop_text,
            true,
            None::<&str>,
        )?)
    } else {
        None
    };

    let browser_item = if view.layout.show_browser {
        Some(MenuItem::with_id(
            app,
            "open_browser",
            &view.browser_text,
            true,
            None::<&str>,
        )?)
    } else {
        None
    };

    let add_urls_item = MenuItem::with_id(app, "add_urls", "Add URLs...", true, None::<&str>)?;
    let import_folder_item = MenuItem::with_id(
        app,
        "import_folder",
        "Import SharePoint folder...",
        true,
        None::<&str>,
    )?;
    let open_downloads_item = MenuItem::with_id(
        app,
        "open_downloads",
        "Open downloads folder",
        true,
        None::<&str>,
    )?;
    let logs_item = if view.layout.show_logs {
        Some(MenuItem::with_id(
            app,
            "open_logs",
            "View logs...",
            true,
            None::<&str>,
        )?)
    } else {
        None
    };
    let open_settings_item =
        MenuItem::with_id(app, "open_settings", "Settings...", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Spout", true, None::<&str>)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;

    let mut items: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = Vec::with_capacity(14);
    items.push(&status_item);
    items.push(&sep1);

    if view.layout.sign_in_pending
        && let Some(ref b) = browser_item
    {
        items.push(b);
    }
    items.push(&toggle_item);
    if let Some(ref start) = start_item {
        items.push(start);
    }
    if let Some(ref stop) = stop_item {
        items.push(stop);
    }
    if !view.layout.sign_in_pending
        && let Some(ref b) = browser_item
    {
        items.push(b);
    }

    items.push(&sep2);
    items.push(&add_urls_item);
    items.push(&import_folder_item);
    items.push(&open_downloads_item);
    if let Some(ref logs) = logs_item {
        items.push(logs);
    }
    items.push(&open_settings_item);
    items.push(&sep3);
    items.push(&quit_item);

    let menu = Menu::with_items(app, &items)?;
    let handles = TrayMenuHandles {
        status_item,
        toggle_item,
        start_item,
        stop_item,
        browser_item,
    };
    Ok((menu, handles))
}

fn collect_tray_inputs(app: &AppHandle, state: &AppState) -> TrayInputs {
    let window_visible = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false));

    let snapshot = state.browser_status_snapshot();
    let active_count = snapshot.active;
    let single_active_title = if active_count == 1 {
        snapshot
            .tasks
            .first()
            .map(|t| t.title.trim())
            .filter(|t| !t.is_empty() && !t.starts_with("Item #"))
            .map(ToString::to_string)
    } else {
        None
    };
    let avg_progress = snapshot
        .tasks
        .iter()
        .map(|t| usize::from(t.progress))
        .sum::<usize>()
        .checked_div(active_count)
        .and_then(|v| u8::try_from(v).ok())
        .unwrap_or(0);
    let startable = state.queue_summary.lock().map(|s| s.startable).unwrap_or(0);
    let has_browser = state
        .browser_child_pid
        .lock()
        .map(|pid| pid.is_some())
        .unwrap_or(false)
        || active_count > 0;

    TrayInputs {
        window_visible,
        sign_in_pending: snapshot.state == "signin",
        active_count,
        single_active_title,
        avg_progress,
        queued: snapshot.queued,
        startable,
        completed: snapshot.completed,
        failed: snapshot.failed,
        has_browser,
    }
}

pub fn has_active_or_queued(state: &AppState) -> bool {
    let has_active = state
        .active_tasks
        .lock()
        .map(|m| !m.is_empty())
        .unwrap_or(false);
    let has_queued = state
        .queue_summary
        .lock()
        .map(|s| s.queued > 0)
        .unwrap_or(false);
    has_active || has_queued
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    refresh_tray(app);
}

pub fn hide_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
    refresh_tray(app);
}

fn toggle_main_window(app: &AppHandle) {
    let visible = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false));
    if visible {
        hide_main_window(app);
    } else {
        show_main_window(app);
    }
}

fn handle_tray_icon_left_click(app: &AppHandle) {
    let is_front = app.get_webview_window("main").is_some_and(|w| {
        w.is_visible().unwrap_or(false)
            && !w.is_minimized().unwrap_or(false)
            && w.is_focused().unwrap_or(false)
    });
    if is_front {
        hide_main_window(app);
    } else {
        show_main_window(app);
    }
}

pub fn request_app_quit(app: &AppHandle) {
    if let Some(st) = app.try_state::<AppState>() {
        if has_active_or_queued(&st) {
            let mode = st
                .settings
                .lock()
                .map(|s| s.close_while_downloading)
                .unwrap_or_default();
            if mode == CloseWhileDownloading::Quit {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    crate::commands::download::stop_all_and_exit(&handle).await;
                });
            } else {
                show_main_window(app);
                let _ = app.emit("app-close-requested", ());
            }
            return;
        }
        st.allow_exit.store(true, Ordering::Release);
        kill_tracked_browser(&st);
    }
    app.exit(0);
}

pub fn refresh_tray(app: &AppHandle) {
    let Some(controls) = app.try_state::<TrayControls>() else {
        return;
    };
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let view = format_tray_view(&collect_tray_inputs(app, &state));

    let Ok(mut runtime) = controls.runtime.lock() else {
        return;
    };
    if runtime.last_view.as_ref() == Some(&view) {
        return;
    }

    let layout_changed = runtime
        .last_view
        .as_ref()
        .is_none_or(|prev| prev.layout != view.layout);

    if layout_changed {
        if let Ok((menu, handles)) = build_tray_menu(app, &view) {
            let _ = controls.tray.set_menu(Some(menu));
            runtime.handles = handles;
        }
    } else {
        let h = &runtime.handles;
        let _ = h.status_item.set_text(&view.status_text);
        let _ = h.toggle_item.set_text(&view.toggle_text);
        if let Some(ref start) = h.start_item {
            let _ = start.set_text(&view.start_text);
        }
        if let Some(ref stop) = h.stop_item {
            let _ = stop.set_text(&view.stop_text);
        }
        if let Some(ref browser) = h.browser_item {
            let _ = browser.set_text(&view.browser_text);
        }
    }

    let _ = controls.tray.set_tooltip(Some(&view.tooltip));
    runtime.last_view = Some(view);
}

fn open_downloads_folder_from_tray(app: AppHandle) {
    tauri::async_runtime::spawn_blocking(move || {
        let configured = app
            .try_state::<AppState>()
            .and_then(|st| st.settings.lock().ok().map(|s| s.output_path.clone()))
            .unwrap_or_default();
        if let Ok(dir) = resolve_output_dir(&app, &configured) {
            let _ = std::fs::create_dir_all(&dir);
            allow_fs_directory(&app, &dir);
            let _ = app
                .opener()
                .open_path(dir.to_string_lossy().into_owned(), None::<&str>);
        }
    });
}

pub fn init_tray(app: &AppHandle) -> tauri::Result<()> {
    let initial_view = format_tray_view(&TrayInputs {
        window_visible: true,
        sign_in_pending: false,
        active_count: 0,
        single_active_title: None,
        avg_progress: 0,
        queued: 0,
        startable: 0,
        completed: 0,
        failed: 0,
        has_browser: false,
    });
    let (menu, handles) = build_tray_menu(app, &initial_view)?;

    let mut tray_builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip(&initial_view.tooltip)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "toggle_window" => toggle_main_window(app),
            "start_queue" => {
                let _ = app.emit("tray-action", "start-queue");
            }
            "stop_all" => {
                if let Some(st) = app.try_state::<AppState>() {
                    cancel_all_tasks(&st);
                }
                let _ = app.emit("tray-action", "stop-all");
                refresh_tray(app);
            }
            "add_urls" => {
                show_main_window(app);
                let _ = app.emit("tray-action", "add-urls");
            }
            "import_folder" => {
                show_main_window(app);
                let _ = app.emit("tray-action", "import-folder");
            }
            "open_downloads" => open_downloads_folder_from_tray(app.clone()),
            "open_browser" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(st) = handle.try_state::<AppState>() {
                        let _ = focus_browser_window(&st).await;
                    }
                });
            }
            "open_logs" => {
                show_main_window(app);
                let _ = app.emit("tray-action", "logs");
            }
            "open_settings" => {
                show_main_window(app);
                let _ = app.emit("tray-action", "settings");
            }
            "quit" => request_app_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                handle_tray_icon_left_click(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        tray_builder = tray_builder.icon(icon.clone());
    }
    let tray = tray_builder.build(app)?;

    app.manage(TrayControls {
        tray,
        runtime: Mutex::new(TrayRuntime {
            handles,
            last_view: Some(initial_view),
        }),
    });

    refresh_tray(app);

    let bg_app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(state) = bg_app.try_state::<AppState>() else {
            return;
        };
        let mut shutdown_rx = state.status_shutdown.subscribe();
        let notify = state.status_notify.clone();

        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            let is_active = state
                .active_tasks
                .lock()
                .map(|m| !m.is_empty())
                .unwrap_or(false);

            if is_active {
                tokio::select! {
                    _ = notify.notified() => {}
                    _ = tokio::time::sleep(Duration::from_millis(900)) => {}
                    _ = shutdown_rx.changed() => break,
                }
            } else {
                tokio::select! {
                    _ = notify.notified() => {}
                    _ = shutdown_rx.changed() => break,
                }
            }

            // Coalesce rapid back-to-back updates from concurrent tasks.
            tokio::time::sleep(Duration::from_millis(80)).await;
            refresh_tray(&bg_app);
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{TrayInputs, format_tray_view};

    #[test]
    fn format_tray_view_hides_inactive_controls_and_shows_active_ones() {
        let active = format_tray_view(&TrayInputs {
            window_visible: false,
            sign_in_pending: false,
            active_count: 2,
            single_active_title: None,
            avg_progress: 45,
            queued: 3,
            startable: 0,
            completed: 1,
            failed: 0,
            has_browser: true,
        });
        assert_eq!(active.toggle_text, "Show Spout");
        assert_eq!(active.status_text, "Downloading · 2 active (45%), 3 queued");
        assert!(active.layout.show_stop);
        assert_eq!(active.stop_text, "Stop all downloads (5)");
        assert!(!active.layout.show_start);
        assert!(active.layout.show_browser);
        assert!(!active.layout.show_logs);

        let single_active = format_tray_view(&TrayInputs {
            window_visible: true,
            sign_in_pending: false,
            active_count: 1,
            single_active_title: Some("Weekly Architecture Sync Recording".to_string()),
            avg_progress: 72,
            queued: 0,
            startable: 0,
            completed: 0,
            failed: 0,
            has_browser: false,
        });
        assert_eq!(
            single_active.status_text,
            "Downloading · Weekly Architecture Sync Rec… (72%)"
        );

        let idle_clean = format_tray_view(&TrayInputs {
            window_visible: true,
            sign_in_pending: false,
            active_count: 0,
            single_active_title: None,
            avg_progress: 0,
            queued: 0,
            startable: 0,
            completed: 0,
            failed: 0,
            has_browser: false,
        });
        assert_eq!(idle_clean.toggle_text, "Hide to tray");
        assert_eq!(idle_clean.status_text, "Idle");
        assert!(!idle_clean.layout.show_start);
        assert!(!idle_clean.layout.show_stop);
        assert!(!idle_clean.layout.show_browser);
        assert!(!idle_clean.layout.show_logs);

        let idle_with_failures = format_tray_view(&TrayInputs {
            window_visible: true,
            sign_in_pending: false,
            active_count: 0,
            single_active_title: None,
            avg_progress: 0,
            queued: 0,
            startable: 4,
            completed: 2,
            failed: 1,
            has_browser: false,
        });
        assert!(idle_with_failures.layout.show_start);
        assert_eq!(idle_with_failures.start_text, "Start queue (4)");
        assert!(idle_with_failures.layout.show_logs);
    }
}
