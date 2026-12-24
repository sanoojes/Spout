use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use chromiumoxide::Page;
use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::browser::{
    Bounds, GetWindowForTargetParams, SetWindowBoundsParams, WindowState,
};
use chromiumoxide::cdp::browser_protocol::network::{
    EventLoadingFinished, EventResponseReceived, GetCookiesParams, GetResponseBodyParams, Headers,
    RequestId, Response,
};
use chromiumoxide::cdp::browser_protocol::page::{EventFrameNavigated, ReloadParams};
use chromiumoxide::cdp::browser_protocol::target::{
    CreateTargetParams, EventTargetDestroyed, TargetId,
};
use chromiumoxide::cdp::js_protocol::runtime::{
    AddBindingParams, EvaluateParams, EventBindingCalled,
};
use chromiumoxide::error::CdpError;
use futures_util::StreamExt;
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use url::Url;

use crate::error::AppError;
use crate::sharepoint::AuthCookies;
use crate::sharepoint::transcripts::parse_transcript_metadata_json;
use crate::state::ExtractorPayload;

const KNOWN_DONORS: &[&str] = &[
    "RenderListDataAsStream?@a1=",
    "RenderListDataAsStream?@listUrl",
    "SP.List.GetListDataAsStream?listFullUrl",
];

const DEFAULT_CDP_PORT: u16 = 9222;
const CDP_PORT_ATTEMPTS: u16 = 25;
const LAUNCH_RETRY_ATTEMPTS: usize = 4;

#[derive(Debug, Clone)]
pub enum BrowserEvent {
    Payload(Box<ExtractorPayload>),
    TopNavigated(String),
    TargetClosed(String),
    Closed,
}

pub struct BrowserTab {
    pub target_id: String,
    cdp_target_id: TargetId,
    page: Page,
    pub events_rx: mpsc::UnboundedReceiver<BrowserEvent>,
    forwarder_task: JoinHandle<()>,
}

impl Drop for BrowserTab {
    fn drop(&mut self) {
        self.forwarder_task.abort();
    }
}

pub(crate) fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn resolve_browser_binary(custom_path: &str) -> Option<PathBuf> {
    let custom = custom_path.trim();
    if !custom.is_empty() {
        let direct = Path::new(custom);
        if direct.is_file() {
            return Some(direct.to_path_buf());
        }
        return find_in_path(custom);
    }

    #[cfg(target_os = "linux")]
    let candidates: &[&str] = &[
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
        "microsoft-edge",
        "brave-browser",
        "/usr/bin/chromium",
        "/usr/sbin/chromium",
        "/usr/bin/google-chrome",
        "/snap/bin/chromium",
    ];

    #[cfg(target_os = "macos")]
    let candidates: &[&str] = &[
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "google-chrome",
        "chromium",
    ];

    #[cfg(target_os = "windows")]
    let mut candidates: Vec<PathBuf> = vec![
        PathBuf::from("chrome.exe"),
        PathBuf::from("msedge.exe"),
        PathBuf::from("chromium.exe"),
    ];
    #[cfg(target_os = "windows")]
    {
        for env_key in ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"] {
            if let Ok(base) = std::env::var(env_key) {
                let root = PathBuf::from(base);
                candidates.push(root.join("Google\\Chrome\\Application\\chrome.exe"));
                candidates.push(root.join("Microsoft\\Edge\\Application\\msedge.exe"));
                candidates.push(root.join("Chromium\\Application\\chrome.exe"));
                candidates.push(root.join("BraveSoftware\\Brave-Browser\\Application\\brave.exe"));
            }
        }
        for c in candidates {
            if c.is_file() {
                return Some(c);
            }
            if let Some(name) = c.to_str() {
                if !name.contains('\\') && !name.contains('/') {
                    if let Some(found) = find_in_path(name) {
                        return Some(found);
                    }
                }
            }
        }
        return chromiumoxide::detection::default_executable(Default::default())
            .ok()
            .filter(|p| p.is_file());
    }

    #[cfg(not(target_os = "windows"))]
    {
        for c in candidates {
            let p = Path::new(c);
            if c.contains('/') {
                if p.is_file() {
                    return Some(p.to_path_buf());
                }
            } else if let Some(found) = find_in_path(c) {
                return Some(found);
            }
        }
        chromiumoxide::detection::default_executable(
            chromiumoxide::detection::DetectionOptions::default(),
        )
        .ok()
        .filter(|p| p.is_file())
    }
}

pub fn probe_browser(custom_path: &str) -> (bool, String) {
    let Some(bin) = resolve_browser_binary(custom_path) else {
        return (false, String::new());
    };

    #[cfg(not(target_os = "windows"))]
    if let Ok(out) = std::process::Command::new(&bin).arg("--version").output()
        && out.status.success()
    {
        let ver = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if !ver.is_empty() {
            return (true, ver);
        }
    }

    let label = bin
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Ready")
        .to_string();
    (true, label)
}

fn pick_cdp_port_from(start: u16) -> Result<u16, AppError> {
    for offset in 0..CDP_PORT_ATTEMPTS {
        let Some(candidate) = start.checked_add(offset) else {
            break;
        };
        if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", candidate)) {
            return Ok(listener.local_addr()?.port());
        }
    }
    let fallback = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(fallback.local_addr()?.port())
}

fn pick_cdp_port() -> Result<u16, AppError> {
    pick_cdp_port_from(DEFAULT_CDP_PORT)
}

fn matches_donor_url(url: &str) -> bool {
    KNOWN_DONORS.iter().any(|pattern| url.contains(pattern))
}

fn matches_sp_api_url(url: &str) -> bool {
    url.contains("/_api/v") && url.to_ascii_lowercase().contains("sharepoint")
}

fn matches_transcript_meta_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("transcripts") && !lower.contains("/content") && !lower.contains("/cdnmedia/")
}

fn is_pdf_network_response(resp: &Response) -> bool {
    if !(resp.url.starts_with("https://") || resp.url.starts_with("http://")) {
        return false;
    }
    if !(200..300).contains(&resp.status) {
        return false;
    }
    if resp.url.contains("/transform/thumbnail") {
        return false;
    }
    let mime = resp.mime_type.to_ascii_lowercase();
    mime.contains("pdf")
        || resp.url.contains("/transform/pdf")
        || resp.url.contains("/transform/passthrough")
}

fn extract_request_header(headers: &Option<Headers>, target_name: &str) -> Option<String> {
    let map = headers.as_ref()?.inner().as_object()?;
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(target_name))
        .and_then(|(_, v)| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn decode_cdp_body(body: &str, base64_encoded: bool) -> Result<Value, AppError> {
    if base64_encoded {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(body)
            .map_err(|e| AppError::Extraction(format!("invalid CDP base64 response: {e}")))?;
        Ok(serde_json::from_slice(&bytes)?)
    } else {
        Ok(serde_json::from_str(body)?)
    }
}

fn read_devtools_active_port(profile_dir: &Path) -> Option<(u16, String)> {
    let raw = std::fs::read_to_string(profile_dir.join("DevToolsActivePort")).ok()?;
    let mut lines = raw.lines();
    let port = lines.next()?.trim().parse::<u16>().ok()?;
    let ws_path = lines.next()?.trim();
    if ws_path.is_empty() || !ws_path.starts_with('/') {
        return None;
    }
    Some((port, format!("ws://127.0.0.1:{port}{ws_path}")))
}

fn remove_singleton_artifacts(profile_dir: &Path) {
    for name in [
        "SingletonLock",
        "SingletonCookie",
        "SingletonSocket",
        "DevToolsActivePort",
    ] {
        let _ = std::fs::remove_file(profile_dir.join(name));
    }
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(unix)]
fn is_browser_pid_alive(pid: u32) -> bool {
    if !is_pid_alive(pid) {
        return false;
    }
    #[cfg(target_os = "linux")]
    if let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) {
        let lower = String::from_utf8_lossy(&cmdline).to_ascii_lowercase();
        if !lower.is_empty() {
            return lower.contains("chrom")
                || lower.contains("msedge")
                || lower.contains("brave")
                || lower.contains("headless");
        }
    }
    true
}

#[cfg(unix)]
fn parse_singleton_lock_pid(profile_dir: &Path) -> Option<u32> {
    let target = std::fs::read_link(profile_dir.join("SingletonLock")).ok()?;
    let target_str = target.to_string_lossy();
    target_str.rsplit('-').next()?.trim().parse::<u32>().ok()
}

/// Synchronously signals `pid` and waits briefly for shutdown so an immediate app restart does
/// not collide with a terminating Chromium holding `--user-data-dir`.
pub(crate) fn terminate_and_wait_pid(pid: u32) {
    #[cfg(target_os = "windows")]
    {
        let _ = crate::std_command("taskkill")
            .args(["/PID", &pid.to_string(), "/F", "/T"])
            .output();
    }
    #[cfg(unix)]
    {
        let pid_str = pid.to_string();
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid_str])
            .output();
        for _ in 0..15 {
            if !is_pid_alive(pid) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &pid_str])
            .output();
        for _ in 0..5 {
            if !is_pid_alive(pid) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn cleanup_profile_locks(profile_dir: &Path, terminate_live_orphan: bool) {
    #[cfg(unix)]
    {
        if let Some(pid) = parse_singleton_lock_pid(profile_dir)
            && is_browser_pid_alive(pid)
        {
            if !terminate_live_orphan {
                return;
            }
            terminate_and_wait_pid(pid);
        }
        remove_singleton_artifacts(profile_dir);
    }
    #[cfg(not(unix))]
    if terminate_live_orphan {
        remove_singleton_artifacts(profile_dir);
    }
}

fn sanitize_profile_crash_flag(profile_dir: &Path) {
    let prefs_path = profile_dir.join("Default").join("Preferences");
    let Ok(raw) = std::fs::read_to_string(&prefs_path) else {
        return;
    };
    let Ok(mut val) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    if let Some(profile_obj) = val.get_mut("profile").and_then(Value::as_object_mut) {
        profile_obj.insert("exit_type".to_string(), Value::String("Normal".to_string()));
        profile_obj.insert("exited_cleanly".to_string(), Value::Bool(true));
        if let Ok(updated) = serde_json::to_string(&val) {
            let _ = std::fs::write(&prefs_path, updated);
        }
    }
}

pub struct ChromiumSession {
    browser: Browser,
    pid: Option<u32>,
    handler_task: JoinHandle<()>,
    handler_alive_rx: watch::Receiver<bool>,
    init_script: String,
}

fn spawn_browser_handler(
    mut handler: chromiumoxide::Handler,
) -> (JoinHandle<()>, watch::Receiver<bool>) {
    let (alive_tx, alive_rx) = watch::channel(true);
    let task = tokio::spawn(async move {
        while let Some(res) = handler.next().await {
            if res.is_err() {
                break;
            }
        }
        let _ = alive_tx.send(false);
    });
    (task, alive_rx)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    #[cfg(test)]
    Headless,
    #[cfg(test)]
    Visible,
    Minimized,
}

async fn try_connect_existing(
    profile_dir: &Path,
    startup_url: &str,
    mode: WindowMode,
    init_script: &str,
) -> Option<ChromiumSession> {
    let (_port, ws_url) = read_devtools_active_port(profile_dir)?;
    let (mut browser, handler) = timeout(Duration::from_secs(2), Browser::connect(&ws_url))
        .await
        .ok()?
        .ok()?;

    let (handler_task, handler_alive_rx) = spawn_browser_handler(handler);

    let alive = timeout(Duration::from_secs(2), browser.version())
        .await
        .is_ok_and(|r| r.is_ok());
    if !alive {
        handler_task.abort();
        return None;
    }

    let _ = timeout(Duration::from_secs(2), browser.fetch_targets()).await;
    ensure_startup_page(&browser, startup_url).await;

    #[cfg(unix)]
    let pid = parse_singleton_lock_pid(profile_dir);
    #[cfg(not(unix))]
    let pid = None;

    let session = ChromiumSession {
        browser,
        pid,
        handler_task,
        handler_alive_rx,
        init_script: init_script.to_string(),
    };
    if mode == WindowMode::Minimized {
        session.minimize_window().await;
    }
    Some(session)
}

fn is_blank_or_newtab(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.is_empty()
        || u == "about:blank"
        || u.starts_with("chrome://newtab")
        || u.starts_with("chrome://new-tab-page")
        || u.starts_with("edge://newtab")
        || u.starts_with("brave://newtab")
        || u.starts_with("chrome-search://local-ntp")
}

async fn ensure_startup_page(browser: &Browser, startup_url: &str) {
    if startup_url.is_empty() {
        return;
    }

    let mut pages = Vec::new();
    for attempt in 0..8 {
        if let Ok(Ok(found)) = timeout(Duration::from_secs(2), browser.pages()).await
            && !found.is_empty()
        {
            pages = found;
            break;
        }
        if attempt + 1 < 8 {
            sleep(Duration::from_millis(60)).await;
        }
    }

    let mut has_startup = false;
    let mut blank_pages = Vec::new();

    for page in &pages {
        match timeout(Duration::from_millis(400), page.url()).await {
            Ok(Ok(Some(current))) if current.starts_with(startup_url) => {
                has_startup = true;
            }
            Ok(Ok(Some(current))) if is_blank_or_newtab(&current) => {
                blank_pages.push(page.clone());
            }
            Ok(Ok(None)) => {
                blank_pages.push(page.clone());
            }
            _ => {}
        }
    }

    if has_startup {
        for extra_blank in blank_pages {
            let _ = timeout(Duration::from_secs(1), extra_blank.close()).await;
        }
        return;
    }

    if let Some((first_blank, extra_blanks)) = blank_pages.split_first() {
        let page_clone = first_blank.clone();
        let target = startup_url.to_string();
        tokio::spawn(async move {
            let _ = page_clone.goto(target).await;
        });
        for extra_blank in extra_blanks {
            let _ = timeout(Duration::from_secs(1), extra_blank.clone().close()).await;
        }
        return;
    }

    if let Ok(target) = CreateTargetParams::builder()
        .url(startup_url)
        .background(true)
        .build()
    {
        let _ = timeout(Duration::from_secs(3), browser.new_page(target)).await;
    }
}

fn build_browser_config(
    browser_bin: &Path,
    profile_dir: &Path,
    port: u16,
    mode: WindowMode,
) -> Result<BrowserConfig, AppError> {
    // Override chromiumoxide DEFAULT_ARGS to omit `NetworkServiceInProcess` and `disable-dev-shm-usage`,
    // keeping Chromium's multi-process network service and `/dev/shm` shared memory active.
    let mut builder = BrowserConfig::builder()
        .disable_default_args()
        .viewport(None)
        .port(port)
        .user_data_dir(profile_dir)
        .chrome_executable(browser_bin)
        .request_timeout(Duration::from_secs(120))
        .env("LANGUAGE", "en_US")
        .env("LC_MESSAGES", "C")
        .args([
            "disable-background-networking",
            "disable-background-timer-throttling",
            "disable-backgrounding-occluded-windows",
            "disable-breakpad",
            "disable-client-side-phishing-detection",
            "disable-default-apps",
            "disable-hang-monitor",
            "disable-ipc-flooding-protection",
            "disable-popup-blocking",
            "disable-prompt-on-repost",
            "disable-renderer-backgrounding",
            "disable-sync",
            "metrics-recording-only",
            "no-first-run",
            "no-default-browser-check",
            "disable-session-crashed-bubble",
            "hide-crash-restore-bubble",
            "password-store=basic",
            "use-mock-keychain",
        ])
        .arg(("force-color-profile", "srgb"))
        .arg(("lang", "en_US"));

    match mode {
        #[cfg(test)]
        WindowMode::Headless => {
            builder = builder.new_headless_mode().window_size(1280, 800);
        }
        #[cfg(test)]
        WindowMode::Visible => {
            builder = builder.with_head().window_size(1024, 740);
        }
        WindowMode::Minimized => {
            builder = builder
                .with_head()
                .window_size(1024, 740)
                .arg("start-minimized");
        }
    }

    builder
        .build()
        .map_err(|e| AppError::Extraction(format!("Invalid Chromium config: {e}")))
}

fn is_profile_lock_exit(err: &CdpError) -> bool {
    if let CdpError::LaunchExit(status, _) = err
        && matches!(status.code(), Some(0 | 21))
    {
        return true;
    }
    let msg = err.to_string();
    msg.contains("SingletonLock") || msg.contains("ProcessSingleton")
}

impl ChromiumSession {
    pub async fn launch(
        _client: &Client,
        browser_bin: &Path,
        profile_dir: &Path,
        startup_url: &str,
        mode: WindowMode,
        init_script: String,
    ) -> Result<Self, AppError> {
        std::fs::create_dir_all(profile_dir)?;
        sanitize_profile_crash_flag(profile_dir);

        if let Some(session) =
            try_connect_existing(profile_dir, startup_url, mode, &init_script).await
        {
            return Ok(session);
        }

        cleanup_profile_locks(profile_dir, false);

        for attempt in 0..LAUNCH_RETRY_ATTEMPTS {
            let port = pick_cdp_port()?;
            let config = build_browser_config(browser_bin, profile_dir, port, mode)?;

            match Browser::launch(config).await {
                Ok((mut browser, handler)) => {
                    let pid = browser.get_mut_child().and_then(|c| c.as_mut_inner().id());
                    let (handler_task, handler_alive_rx) = spawn_browser_handler(handler);

                    let _ = timeout(Duration::from_secs(2), browser.fetch_targets()).await;
                    ensure_startup_page(&browser, startup_url).await;

                    let session = Self {
                        browser,
                        pid,
                        handler_task,
                        handler_alive_rx,
                        init_script,
                    };
                    if mode == WindowMode::Minimized {
                        session.minimize_window().await;
                    }
                    return Ok(session);
                }
                Err(err) if is_profile_lock_exit(&err) && attempt + 1 < LAUNCH_RETRY_ATTEMPTS => {
                    sleep(Duration::from_millis(250)).await;
                    if let Some(session) =
                        try_connect_existing(profile_dir, startup_url, mode, &init_script).await
                    {
                        return Ok(session);
                    }
                    // Clear dead/broken SingletonLock immediately on code 21 (`ProfileInUse`),
                    // or terminate unresponsive orphan holding the profile on retry.
                    let force_clear = attempt >= 1
                        || matches!(&err, CdpError::LaunchExit(s, _) if s.code() == Some(21))
                        || err.to_string().contains("SingletonLock");
                    cleanup_profile_locks(profile_dir, force_clear);
                }
                Err(err) => {
                    return Err(AppError::Extraction(format!(
                        "Failed to start Chromium: {err}"
                    )));
                }
            }
        }

        Err(AppError::Extraction(
            "Chromium failed to start after lock recovery attempts".to_string(),
        ))
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn is_alive(&self) -> bool {
        *self.handler_alive_rx.borrow() && !self.handler_task.is_finished()
    }

    pub async fn open_tab(&self, url: &str) -> Result<BrowserTab, AppError> {
        let target = CreateTargetParams::builder()
            .url("about:blank")
            .background(true)
            .build()
            .map_err(|e| AppError::Extraction(format!("Invalid Chromium tab parameters: {e}")))?;
        let page = self
            .browser
            .new_page(target)
            .await
            .map_err(|e| AppError::Extraction(format!("Failed to open Chromium tab: {e}")))?;

        let (tx, events_rx) = mpsc::unbounded_channel();

        let cdp_target_id = page.target_id().clone();
        let target_id = cdp_target_id.as_ref().to_string();

        let mut binding_stream = page
            .event_listener::<EventBindingCalled>()
            .await
            .map_err(|e| AppError::Extraction(format!("CDP binding listener error: {e}")))?;
        let mut frame_nav_stream = page
            .event_listener::<EventFrameNavigated>()
            .await
            .map_err(|e| AppError::Extraction(format!("CDP navigation listener error: {e}")))?;
        let mut response_stream = page
            .event_listener::<EventResponseReceived>()
            .await
            .map_err(|e| AppError::Extraction(format!("CDP response listener error: {e}")))?;
        let mut finished_stream = page
            .event_listener::<EventLoadingFinished>()
            .await
            .map_err(|e| AppError::Extraction(format!("CDP loading listener error: {e}")))?;
        let mut target_destroyed_stream = self
            .browser
            .event_listener::<EventTargetDestroyed>()
            .await
            .map_err(|e| AppError::Extraction(format!("CDP target listener error: {e}")))?;

        if let Err(err) = page.execute(AddBindingParams::new("__svNotify")).await {
            let _ = page.close().await;
            return Err(AppError::Extraction(format!(
                "Failed to register CDP binding: {err}"
            )));
        }
        if let Err(err) = page
            .evaluate_on_new_document(self.init_script.clone())
            .await
        {
            let _ = page.close().await;
            return Err(AppError::Extraction(format!(
                "Failed to register init script: {err}"
            )));
        }

        let mut alive_rx = self.handler_alive_rx.clone();
        let watch_tid = cdp_target_id.clone();
        let watch_tid_str = target_id.clone();
        let page_for_bodies = page.clone();

        let forwarder_task = tokio::spawn(async move {
            let mut donor_requests: HashSet<RequestId> = HashSet::new();
            let mut transcript_requests: HashSet<RequestId> = HashSet::new();

            loop {
                tokio::select! {
                    ev = binding_stream.next() => {
                        let Some(ev) = ev else { break };
                        if ev.name == "__svNotify"
                            && let Ok(payload) = serde_json::from_str::<ExtractorPayload>(&ev.payload) {
                                let _ = tx.send(BrowserEvent::Payload(Box::new(payload)));
                            }
                    }
                    ev = frame_nav_stream.next() => {
                        let Some(ev) = ev else { break };
                        if ev.frame.parent_id.is_none() {
                            let _ = tx.send(BrowserEvent::TopNavigated(ev.frame.url.clone()));
                        }
                    }
                    ev = response_stream.next() => {
                        let Some(ev) = ev else { break };
                        if matches_sp_api_url(&ev.response.url)
                            && let Some(auth) =
                                extract_request_header(&ev.response.request_headers, "authorization")
                            && auth.to_ascii_lowercase().starts_with("bearer ")
                        {
                            let _ = tx.send(BrowserEvent::Payload(Box::new(ExtractorPayload {
                                kind: "sp_api_bearer".to_string(),
                                sp_api_bearer: Some(auth),
                                ..Default::default()
                            })));
                        }
                        if matches_donor_url(&ev.response.url) {
                            donor_requests.insert(ev.request_id.clone());
                        } else if (200..300).contains(&ev.response.status)
                            && matches_transcript_meta_url(&ev.response.url)
                        {
                            transcript_requests.insert(ev.request_id.clone());
                        } else if is_pdf_network_response(&ev.response) {
                            let auth_header =
                                extract_request_header(&ev.response.request_headers, "authorization");
                            let _ = tx.send(BrowserEvent::Payload(Box::new(ExtractorPayload {
                                kind: "pdf_response".to_string(),
                                download_url: Some(ev.response.url.clone()),
                                extension: Some(".pdf".to_string()),
                                auth_header,
                                ..Default::default()
                            })));
                        }
                    }
                    ev = finished_stream.next() => {
                        let Some(ev) = ev else { break };
                        if donor_requests.remove(&ev.request_id) {
                            let body_page = page_for_bodies.clone();
                            let body_tx = tx.clone();
                            let req_id = ev.request_id.clone();
                            tokio::spawn(async move {
                                let Ok(resp) = body_page.execute(GetResponseBodyParams::new(req_id)).await else {
                                    return;
                                };
                                let Ok(json_body) = decode_cdp_body(&resp.result.body, resp.result.base64_encoded) else {
                                    return;
                                };
                                let page_url = body_page
                                    .url()
                                    .await
                                    .ok()
                                    .flatten()
                                    .unwrap_or_default();
                                let _ = body_tx.send(BrowserEvent::Payload(Box::new(ExtractorPayload {
                                    kind: "donor_json".to_string(),
                                    page_url,
                                    donor_json: Some(json_body),
                                    ..Default::default()
                                })));
                            });
                        } else if transcript_requests.remove(&ev.request_id) {
                            let body_page = page_for_bodies.clone();
                            let body_tx = tx.clone();
                            let req_id = ev.request_id.clone();
                            tokio::spawn(async move {
                                let Ok(resp) = body_page.execute(GetResponseBodyParams::new(req_id)).await else {
                                    return;
                                };
                                let Ok(json_body) = decode_cdp_body(&resp.result.body, resp.result.base64_encoded) else {
                                    return;
                                };
                                if let Ok(Some(meta)) = parse_transcript_metadata_json(&json_body) {
                                    let _ = body_tx.send(BrowserEvent::Payload(Box::new(ExtractorPayload {
                                        kind: "transcript_meta".to_string(),
                                        transcript_url: Some(meta.temporary_download_url),
                                        transcript_display_name: meta.display_name,
                                        transcript_language_tag: meta.language_tag,
                                        ..Default::default()
                                    })));
                                }
                            });
                        }
                    }
                    ev = target_destroyed_stream.next() => {
                        let Some(ev) = ev else { break };
                        if ev.target_id == watch_tid {
                            let _ = tx.send(BrowserEvent::TargetClosed(watch_tid_str));
                            break;
                        }
                    }
                    changed = alive_rx.changed() => {
                        if changed.is_err() || !*alive_rx.borrow() {
                            let _ = tx.send(BrowserEvent::Closed);
                            break;
                        }
                    }
                }
            }
        });

        let tab = BrowserTab {
            target_id,
            cdp_target_id,
            page,
            events_rx,
            forwarder_task,
        };

        self.navigate_tab(&tab, url);
        Ok(tab)
    }

    /// Triggers asynchronous navigation without blocking on slow SSO prompts.
    pub fn navigate_tab(&self, tab: &BrowserTab, url: &str) {
        let nav_page = tab.page.clone();
        let nav_url = url.to_string();
        tokio::spawn(async move {
            let _ = nav_page.goto(nav_url).await;
        });
    }

    pub async fn reload_tab(&self, tab: &BrowserTab) -> Result<(), AppError> {
        tab.page
            .execute(ReloadParams::default())
            .await
            .map_err(|e| AppError::Extraction(format!("Failed to reload tab: {e}")))?;
        Ok(())
    }

    pub async fn probe_g_file_info(&self, tab: &BrowserTab) -> Option<ExtractorPayload> {
        const PROBE_JS: &str = r#"(() => {
            function pick(win) {
                try {
                    const g = win && win.g_fileInfo;
                    if (!g || typeof g !== "object") return null;
                    const t = g[".providerCdnTransformUrl"] || g[".transformUrl"] || "";
                    const dl = g.downloadUrl || g[".downloadUrl"] || "";
                    const sp = g[".spItemUrl"] || "";
                    if (!t && !dl && !sp) return null;
                    const pathLeaf = typeof g.path === "string"
                        ? g.path.split("/").filter(Boolean).pop() || ""
                        : "";
                    const isPlaceholder = (s) => {
                        if (typeof s !== "string") return true;
                        const t = s.trim();
                        return !t || /^<[^>]+>$/.test(t);
                    };
                    const name = [g.FileLeafRef, g.name, pathLeaf, g.Title].find((c) => !isPlaceholder(c)) || "";
                    const uid = g.UniqueId || g.uniqueId || "";
                    const ext = g.extension || "";
                    const tok = g[".driveAccessTokenV21"] || g[".driveAccessToken"] || "";
                    const hasTr = typeof g.hasTranscripts === "boolean" ? g.hasTranscripts : null;
                    const blocked = typeof g.isDownloadBlocked === "boolean" ? g.isDownloadBlocked : null;
                    const size = typeof g.size === "number" && Number.isFinite(g.size) && g.size > 0
                        ? Math.floor(g.size)
                        : null;
                    return {
                        kind: "g_file_info",
                        pageUrl: win.location ? win.location.href : "",
                        transformUrl: typeof t === "string" ? t : String(t || ""),
                        downloadUrl: typeof dl === "string" ? dl : "",
                        spItemUrl: typeof sp === "string" ? sp : "",
                        name: typeof name === "string" ? name : "",
                        fileRef: typeof uid === "string" ? uid : "",
                        extension: typeof ext === "string" ? ext : "",
                        hasTranscripts: hasTr,
                        isDownloadBlocked: blocked,
                        driveAccessToken: typeof tok === "string" ? tok : "",
                        expectedSize: size
                    };
                } catch (_) {
                    return null;
                }
            }
            const topHit = pick(window);
            if (topHit) return topHit;
            try {
                for (let i = 0; i < window.frames.length; i++) {
                    const hit = pick(window.frames[i]);
                    if (hit) return hit;
                }
            } catch (_) {}
            return null;
        })()"#;

        let res = timeout(Duration::from_millis(600), tab.page.evaluate(PROBE_JS))
            .await
            .ok()?
            .ok()?;
        res.into_value::<Option<ExtractorPayload>>().ok().flatten()
    }

    pub async fn close_tab(&self, tab: BrowserTab) {
        tab.forwarder_task.abort();
        let _ = timeout(Duration::from_secs(2), tab.page.clone().close()).await;
    }

    async fn set_window_state(
        &self,
        target_id: TargetId,
        window_state: WindowState,
        only_if_minimized: bool,
    ) {
        let params = GetWindowForTargetParams::builder()
            .target_id(target_id)
            .build();
        if let Ok(win_info) = self.browser.execute(params).await {
            let current = win_info.result.bounds.window_state.as_ref();
            if current == Some(&window_state) {
                return;
            }
            if only_if_minimized && current != Some(&WindowState::Minimized) {
                return;
            }
            let bounds = Bounds::builder().window_state(window_state).build();
            let _ = self
                .browser
                .execute(SetWindowBoundsParams::new(
                    win_info.result.window_id,
                    bounds,
                ))
                .await;
        }
    }

    pub async fn bring_tab_to_front(&self, tab: &BrowserTab) {
        self.set_window_state(tab.cdp_target_id.clone(), WindowState::Normal, true)
            .await;
        let _ = tab.page.bring_to_front().await;
    }

    pub async fn focus_window(&self) {
        let Ok(pages) = self.browser.pages().await else {
            return;
        };
        let Some(page) = pages.last().or_else(|| pages.first()) else {
            return;
        };
        self.set_window_state(page.target_id().clone(), WindowState::Normal, true)
            .await;
        let _ = page.bring_to_front().await;
    }

    pub async fn minimize_window(&self) {
        let Ok(pages) = self.browser.pages().await else {
            return;
        };
        let Some(first_page) = pages.first() else {
            return;
        };
        self.set_window_state(
            first_page.target_id().clone(),
            WindowState::Minimized,
            false,
        )
        .await;
    }

    pub async fn get_cookies(
        &self,
        tab: &BrowserTab,
        url: &Url,
    ) -> Result<Vec<(String, String)>, AppError> {
        let params = GetCookiesParams::builder().url(url.as_str()).build();
        let res = tab
            .page
            .execute(params)
            .await
            .map_err(|e| AppError::Extraction(format!("Failed to read cookies: {e}")))?;
        Ok(res
            .result
            .cookies
            .into_iter()
            .map(|c| (c.name, c.value))
            .collect())
    }

    pub async fn read_auth_cookies(&self, tab: &BrowserTab, url: &Url) -> AuthCookies {
        let mut rtfa = String::new();
        let mut fedauth = String::new();
        if let Ok(cookies) = self.get_cookies(tab, url).await {
            for (name, val) in cookies {
                match name.as_str() {
                    "rtFa" => rtfa = val,
                    "FedAuth" => fedauth = val,
                    _ => {}
                }
            }
        }
        AuthCookies { rtfa, fedauth }
    }

    pub async fn format_cookie_header(&self, tab: &BrowserTab, url: &Url) -> String {
        match self.get_cookies(tab, url).await {
            Ok(cookies) => cookies
                .into_iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
                .join("; "),
            Err(_) => String::new(),
        }
    }

    /// Executes `fetch()` in the active browser tab so same-origin SharePoint cookies,
    /// MCAS session routing, and TLS context apply cleanly.
    pub async fn fetch_text_in_page(
        &self,
        tab: &BrowserTab,
        url: &str,
        bearer: Option<&str>,
        include_credentials: bool,
    ) -> Result<(u16, String), AppError> {
        #[derive(Deserialize)]
        struct PageFetchOutput {
            status: u16,
            text: String,
        }

        let url_json = serde_json::to_string(url)?;
        let bearer_json = serde_json::to_string(&bearer)?;
        let creds_expr = if include_credentials {
            "'include'"
        } else {
            "'same-origin'"
        };
        let expr = format!(
            r#"(async () => {{
                try {{
                    const url = {url_json};
                    const bearer = {bearer_json};
                    const headers = {{ Accept: 'application/json, text/vtt, */*' }};
                    if (bearer) headers.Authorization = bearer;
                    const res = await fetch(url, {{ credentials: {creds_expr}, headers }});
                    const text = await res.text();
                    return {{ status: res.status, text }};
                }} catch (err) {{
                    return {{ status: 0, text: String(err) }};
                }}
            }})()"#,
        );
        let params = EvaluateParams::builder()
            .expression(expr)
            .await_promise(true)
            .return_by_value(true)
            .build()
            .map_err(|e| AppError::Extraction(format!("Invalid page fetch evaluation: {e}")))?;

        let eval = timeout(Duration::from_secs(10), tab.page.evaluate(params))
            .await
            .map_err(|_| {
                AppError::Extraction("Timed out fetching transcript in browser".to_string())
            })?
            .map_err(|e| AppError::Extraction(format!("Browser transcript fetch failed: {e}")))?;
        let parsed: PageFetchOutput = eval
            .into_value()
            .map_err(|e| AppError::Extraction(format!("Invalid browser fetch output: {e}")))?;
        Ok((parsed.status, parsed.text))
    }

    pub fn detach(self) {
        self.handler_task.abort();
    }

    pub async fn close(mut self) {
        let _ = timeout(Duration::from_millis(800), self.browser.close()).await;
        if timeout(Duration::from_millis(800), &mut self.handler_task)
            .await
            .is_err()
        {
            self.handler_task.abort();
        }
        if timeout(Duration::from_millis(1200), self.browser.wait())
            .await
            .is_err()
        {
            let _ = self.browser.kill().await;
            let _ = self.browser.wait().await;
        } else {
            ensure_reconnected_pid_exited(self.pid).await;
        }
    }
}

#[cfg(unix)]
async fn ensure_reconnected_pid_exited(pid: Option<u32>) {
    // Reconnected sessions (`Browser::connect`) have `child: None`, so wait explicitly on PID.
    if let Some(pid) = pid
        && is_browser_pid_alive(pid)
    {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(1200);
        while tokio::time::Instant::now() < deadline && is_browser_pid_alive(pid) {
            sleep(Duration::from_millis(100)).await;
        }
        if is_browser_pid_alive(pid) {
            terminate_and_wait_pid(pid);
        }
    }
}

#[cfg(not(unix))]
async fn ensure_reconnected_pid_exited(_pid: Option<u32>) {}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        WindowMode, build_browser_config, cleanup_profile_locks, decode_cdp_body,
        is_blank_or_newtab, pick_cdp_port_from, read_devtools_active_port,
    };

    #[test]
    fn is_blank_or_newtab_recognizes_browser_new_tab_variants() {
        assert!(is_blank_or_newtab(""));
        assert!(is_blank_or_newtab("about:blank"));
        assert!(is_blank_or_newtab("chrome://newtab/"));
        assert!(is_blank_or_newtab("chrome://new-tab-page/"));
        assert!(is_blank_or_newtab("edge://newtab/"));
        assert!(is_blank_or_newtab("brave://newtab/"));
        assert!(!is_blank_or_newtab("http://127.0.0.1:17420/"));
        assert!(!is_blank_or_newtab("https://contoso.sharepoint.com/"));
    }

    #[test]
    fn build_browser_config_sets_start_minimized_only_in_minimized_mode() {
        let bin = Path::new("/usr/bin/chromium");
        let dir = Path::new("/tmp/sv-profile");

        let min_cfg = build_browser_config(bin, dir, 9222, WindowMode::Minimized).unwrap();
        let min_dbg = format!("{min_cfg:?}");
        assert!(min_dbg.contains("start-minimized"));

        let vis_cfg = build_browser_config(bin, dir, 9222, WindowMode::Visible).unwrap();
        let vis_dbg = format!("{vis_cfg:?}");
        assert!(!vis_dbg.contains("start-minimized"));

        let headless_cfg = build_browser_config(bin, dir, 9222, WindowMode::Headless).unwrap();
        let headless_dbg = format!("{headless_cfg:?}");
        assert!(!headless_dbg.contains("start-minimized"));
    }

    #[test]
    fn decode_cdp_body_should_parse_plain_and_base64_json() {
        let plain = decode_cdp_body(r#"{"ListData":{}}"#, false).unwrap();
        assert!(plain.get("ListData").is_some());

        let b64 = decode_cdp_body("eyJMaXN0U2NoZW1hIjp7fX0=", true).unwrap();
        assert!(b64.get("ListSchema").is_some());
    }

    #[test]
    fn pick_cdp_port_from_should_increment_when_preferred_port_is_busy() {
        let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy_port = occupied.local_addr().unwrap().port();
        let chosen = pick_cdp_port_from(busy_port).unwrap();
        assert_ne!(chosen, busy_port);
        if let Some(next_port) = busy_port.checked_add(1)
            && std::net::TcpListener::bind(("127.0.0.1", next_port)).is_ok()
        {
            assert_eq!(chosen, next_port);
        }
    }

    #[test]
    fn read_devtools_active_port_should_parse_port_and_ws_path() {
        let dir = std::env::temp_dir().join(format!("sv-cdp-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("DevToolsActivePort"),
            "9223\n/devtools/browser/abc-123\n",
        )
        .unwrap();

        let parsed = read_devtools_active_port(&dir);
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(
            parsed,
            Some((
                9223,
                "ws://127.0.0.1:9223/devtools/browser/abc-123".to_string()
            ))
        );
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_profile_locks_removes_stale_or_non_browser_singleton_symlink() {
        let dir = std::env::temp_dir().join(format!("sv-lock-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let lock_path = dir.join("SingletonLock");
        std::os::unix::fs::symlink(format!("localhost-{}", std::process::id()), &lock_path)
            .unwrap();

        cleanup_profile_locks(&dir, false);
        let remaining = std::fs::symlink_metadata(&lock_path).is_ok();
        let _ = std::fs::remove_dir_all(&dir);

        assert!(!remaining);
    }
}
