use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use reqwest::Client;
use serde_json::Value;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::watch;
use tokio::time::timeout;
use url::Url;

use crate::error::AppError;
use crate::sharepoint::chromium::{
    BrowserEvent, BrowserTab, ChromiumSession, WindowMode, resolve_browser_binary,
    terminate_and_wait_pid,
};
use crate::sharepoint::folder_api::{
    FOLDER_URL_RE, FolderVideoItem, fetch_videos_in_folder, sort_folder_videos,
};
use crate::sharepoint::g_file_info::{
    docid_target_from_transform_url, extract_pdf_filename_from_url, fetch_drive_item_meta,
    fetch_filename_from_docid, is_pdf_transform_url, is_placeholder_title, make_drive_content_url,
    make_manifest_url_from_transform_url, make_passthrough_pdf_url,
    make_passthrough_pdf_url_with_sp_item, make_pdf_transform_url, probe_direct_media_url,
    probe_pdf_url, sanitize_http_url,
};
use crate::sharepoint::list_stream::{
    build_sp_item_api_url, is_known_donor_response, make_direct_url, make_manifest_url_from_donor,
    make_passthrough_pdf_from_donor,
};
use crate::sharepoint::status_server::ensure_helper_url;
use crate::sharepoint::transcripts::{
    TranscriptMeta, TranscriptPayload, download_transcript_payload, extract_docid_url,
    fetch_transcript_metadata, rewrite_transcript_mcas_url,
};
use crate::sharepoint::{DirectFallback, ResolvedVideoData};
use crate::state::{AppState, ExtractorPayload, OutputFormat};

const INIT_SCRIPT: &str = include_str!("init_script.js");

pub const ATTENTION_NOTIFICATION_ID: i32 = 4101;
pub const ATTENTION_ACTION_TYPE_ID: &str = "browser-attention";
pub const ATTENTION_OPEN_ACTION_ID: &str = "open-browser";
const ATTENTION_NOTIFY_COOLDOWN_MS: u64 = 5_000;
const ATTENTION_STALL_TIMEOUT: Duration = Duration::from_secs(15);

fn current_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn should_send_attention_notification(state: &AppState, now_ms: u64) -> bool {
    let prev = state.last_attention_notify_ms.load(Ordering::Acquire);
    if now_ms.saturating_sub(prev) < ATTENTION_NOTIFY_COOLDOWN_MS {
        return false;
    }
    state
        .last_attention_notify_ms
        .compare_exchange(prev, now_ms, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

fn notify_browser_attention(app: &AppHandle, state: &AppState, title: &str, body: &str) {
    if !should_send_attention_notification(state, current_epoch_ms()) {
        return;
    }
    state
        .logger
        .info(format!("Browser attention needed: {title} - {body}"));
    let _ = app
        .notification()
        .builder()
        .id(ATTENTION_NOTIFICATION_ID)
        .action_type_id(ATTENTION_ACTION_TYPE_ID)
        .title(title)
        .body(body)
        .show();
}

fn is_auth_login_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h.contains("login.microsoftonline.com")
        || h.contains("login.live.com")
        || h.contains("login.microsoft.com")
        || h.contains("aadcdn.")
        || h.contains("okta.com")
        || h.contains("duosecurity.com")
        || h.contains("adfs")
        || (!h.contains("sharepoint.com")
            && !h.contains("svc.ms")
            && !h.contains("microsoftstream.com"))
}

fn is_sign_in_url(raw_url: &str) -> bool {
    Url::parse(raw_url)
        .ok()
        .and_then(|u| u.host_str().map(is_auth_login_host))
        .unwrap_or(false)
}

fn is_access_denied_url(raw_url: &str) -> bool {
    raw_url.to_ascii_lowercase().contains("accessdenied.aspx")
}

fn throttled_error(payload: Option<&ExtractorPayload>) -> AppError {
    let msg = payload
        .and_then(|p| p.message.as_deref().or(p.name.as_deref()))
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| {
            if m.to_ascii_lowercase().contains("throttle") {
                m.to_string()
            } else {
                format!("SharePoint throttled request (throttle.htm): {m}")
            }
        })
        .unwrap_or_else(|| {
            "SharePoint throttled request (throttle.htm). Try again shortly.".to_string()
        });
    AppError::Process(msg)
}

fn access_denied_message(payload: &ExtractorPayload) -> String {
    payload
        .message
        .as_deref()
        .or(payload.name.as_deref())
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("You don't have access to this item.")
        .to_string()
}

pub fn profile_dir(app: &AppHandle) -> Result<std::path::PathBuf, AppError> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Tauri(e.to_string()))?;
    Ok(base.join("chromium-profile"))
}

fn set_tracked_pid(state: &AppState, pid: Option<u32>) {
    if let Ok(mut guard) = state.browser_child_pid.lock() {
        *guard = pid;
    }
}

pub fn kill_tracked_browser(state: &AppState) {
    let held_session = state
        .persistent_browser
        .try_lock()
        .ok()
        .and_then(|mut slot| slot.take());

    let pid = state
        .browser_child_pid
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .or_else(|| held_session.as_ref().and_then(|s| s.pid()));

    if let Some(pid) = pid {
        // Send SIGTERM and wait BEFORE dropping `held_session` so chromiumoxide's
        // `kill_on_drop` does not issue an immediate SIGKILL leaving SingletonLock behind.
        terminate_and_wait_pid(pid);
    }

    state.auth_verified.store(false, Ordering::Release);

    if let Some(session) = held_session
        && let Ok(owned) = Arc::try_unwrap(session)
    {
        owned.detach();
    }
}

fn release_tab_slot(state: &AppState) -> usize {
    let mut cur = state.active_browser_tabs.load(Ordering::SeqCst);
    loop {
        let next = cur.saturating_sub(1);
        match state.active_browser_tabs.compare_exchange_weak(
            cur,
            next,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => return next,
            Err(observed) => cur = observed,
        }
    }
}

async fn clear_dead_browser(state: &AppState) {
    state.auth_verified.store(false, Ordering::Release);
    let dead = state.persistent_browser.lock().await.take();
    if let Some(session) = dead
        && let Ok(owned) = Arc::try_unwrap(session)
    {
        owned.detach();
    }
    set_tracked_pid(state, None);
}

async fn acquire_visible_session_and_tab(
    app: &AppHandle,
    state: &AppState,
    target_url: &str,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
) -> Result<(Arc<ChromiumSession>, BrowserTab), AppError> {
    // Only serialize browser startup / tab creation; multiple tabs load and extract concurrently.
    let _launch_guard = match cancel_rx {
        Some(rx) => tokio::select! {
            biased;
            () = wait_for_cancel(rx) => return Err(AppError::Aborted),
            guard = state.extractor_lock.lock() => guard,
        },
        None => state.extractor_lock.lock().await,
    };

    let cached = state.persistent_browser.lock().await.clone();
    if let Some(existing) = cached {
        if existing.is_alive()
            && let Ok(tab) = existing.open_tab(target_url).await
        {
            state.active_browser_tabs.fetch_add(1, Ordering::SeqCst);
            return Ok((existing, tab));
        }
        let taken = state.persistent_browser.lock().await.take();
        drop(existing);
        if let Some(dead) = taken
            && let Ok(owned) = Arc::try_unwrap(dead)
        {
            owned.close().await;
        }
        set_tracked_pid(state, None);
    }

    kill_tracked_browser(state);
    let custom_browser = state
        .settings
        .lock()
        .map(|s| s.browser_path.clone())
        .unwrap_or_default();
    let browser_bin = resolve_browser_binary(&custom_browser).ok_or_else(|| {
        AppError::Extraction(
            "Chromium/Chrome/Edge not found. Install Chromium or set Browser path in Settings."
                .to_string(),
        )
    })?;

    let dir = profile_dir(app)?;
    let helper_url = ensure_helper_url(app, state).await?;
    let session = Arc::new(
        ChromiumSession::launch(
            &state.http_client,
            &browser_bin,
            &dir,
            &helper_url,
            WindowMode::Minimized,
            INIT_SCRIPT.to_string(),
        )
        .await?,
    );
    set_tracked_pid(state, session.pid());
    *state.persistent_browser.lock().await = Some(Arc::clone(&session));
    let tab = session.open_tab(target_url).await?;
    state.active_browser_tabs.fetch_add(1, Ordering::SeqCst);
    Ok((session, tab))
}

async fn finish_tab_and_park(
    state: &AppState,
    session: Arc<ChromiumSession>,
    tab: BrowserTab,
    minimize: bool,
    keep_open: bool,
) {
    session.close_tab(tab).await;
    let remaining = release_tab_slot(state);
    if !session.is_alive() {
        clear_dead_browser(state).await;
    } else if remaining == 0 {
        if keep_open {
            if minimize {
                session.minimize_window().await;
            }
        } else {
            state.auth_verified.store(false, Ordering::Release);
            let held = state.persistent_browser.lock().await.take();
            drop(session);
            if let Some(owned) = held
                && let Ok(browser) = Arc::try_unwrap(owned)
            {
                browser.close().await;
            }
            set_tracked_pid(state, None);
        }
    }
}

pub async fn focus_browser_window(state: &AppState) -> Result<(), AppError> {
    let session = state.persistent_browser.lock().await.clone();
    match session {
        Some(s) if s.is_alive() => {
            s.focus_window().await;
            Ok(())
        }
        _ => Err(AppError::Extraction(
            "Chromium window is not open yet".to_string(),
        )),
    }
}

async fn fetch_sp_item_url_fallback(
    client: &Client,
    session: &ChromiumSession,
    tab: &BrowserTab,
    page_url: &str,
) -> Option<String> {
    let api_url = build_sp_item_api_url(page_url)?;
    let parsed_api = Url::parse(&api_url).ok()?;
    let cookie_header = session.format_cookie_header(tab, &parsed_api).await;

    let resp = client
        .post(&api_url)
        .header("Cookie", cookie_header)
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    let json = resp.json::<Value>().await.ok()?;
    json.get("CurrentFolderSpItemUrl")
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
}

fn extract_video_id_param(page_url: &str) -> String {
    let Ok(u) = Url::parse(page_url) else {
        return String::new();
    };
    u.query_pairs()
        .find(|(k, _)| k == "id" || k == "UniqueId")
        .map_or_default(|(_, v)| v.trim().to_string())
}

fn normalize_guid(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .to_ascii_lowercase()
}

fn apply_drive_item_meta(
    item_name: &mut String,
    direct_url: &mut Option<String>,
    meta: crate::sharepoint::g_file_info::DriveItemMeta,
) {
    if !meta.name.is_empty()
        && !is_placeholder_title(&meta.name)
        && (is_placeholder_title(item_name)
            || (!item_name.to_ascii_lowercase().ends_with(".pdf")
                && meta.name.to_ascii_lowercase().ends_with(".pdf")))
    {
        *item_name = meta.name;
    }
    if meta.download_url.is_some() {
        *direct_url = meta.download_url;
    }
}

fn clean_extracted_name(raw: Option<&str>) -> String {
    raw.map(str::trim)
        .filter(|n| !is_placeholder_title(n))
        .map_or_default(ToString::to_string)
}

fn finalize_pdf_title(
    current: String,
    cd_filename: Option<String>,
    page_url: &str,
    download_url: &str,
) -> String {
    let candidates = [
        (!is_placeholder_title(&current)).then_some(current),
        cd_filename.filter(|n| !is_placeholder_title(n)),
        extract_pdf_filename_from_url(page_url),
        extract_pdf_filename_from_url(download_url),
    ];
    if let Some(pdf_name) = candidates
        .iter()
        .flatten()
        .find(|n| n.to_ascii_lowercase().ends_with(".pdf"))
    {
        return pdf_name.clone();
    }
    candidates.into_iter().flatten().next().unwrap_or_default()
}

async fn resolve_direct_from_g_file_info(
    payload: &ExtractorPayload,
    client: &Client,
    session: &ChromiumSession,
    tab: &BrowserTab,
    latest_page_url: &str,
    state: &AppState,
) -> Option<ResolvedVideoData> {
    if payload.is_download_blocked == Some(true) {
        state
            .logger
            .info("Direct download is blocked by SharePoint permissions; skipping direct URL");
        return None;
    }

    let mut item_name = clean_extracted_name(payload.name.as_deref());
    let mut meta_download_url = None;

    if let Some(docid_target) = payload
        .transform_url
        .as_deref()
        .and_then(docid_target_from_transform_url)
        && let Some(meta) = fetch_drive_item_meta(client, &docid_target, None).await
    {
        apply_drive_item_meta(&mut item_name, &mut meta_download_url, meta);
    }

    if meta_download_url.is_none()
        && let Some(sp_url) = payload.sp_item_url.as_deref().and_then(sanitize_http_url)
        && let Ok(parsed_sp) = Url::parse(&sp_url)
    {
        let cookie_hdr = session.format_cookie_header(tab, &parsed_sp).await;
        if !cookie_hdr.is_empty()
            && let Some(meta) = fetch_drive_item_meta(client, &sp_url, Some(&cookie_hdr)).await
        {
            apply_drive_item_meta(&mut item_name, &mut meta_download_url, meta);
        }
    }

    let raw_download_url = payload.download_url.as_deref().and_then(sanitize_http_url);
    let mut candidates: Vec<String> = Vec::with_capacity(2);
    if let Some(u) = raw_download_url {
        candidates.push(u);
    }
    if let Some(u) = meta_download_url
        && !candidates.contains(&u)
    {
        candidates.push(u);
    }

    for candidate in candidates {
        let Ok(cookie_target) = Url::parse(&candidate).or_else(|_| Url::parse(latest_page_url))
        else {
            continue;
        };
        let needs_sp_cookies = is_sharepoint_host(&cookie_target);
        let cookies = if needs_sp_cookies {
            Some(session.read_auth_cookies(tab, &cookie_target).await)
        } else {
            None
        };
        let cookie_hdr = cookies
            .as_ref()
            .filter(|c| !c.fedauth.is_empty() || !c.rtfa.is_empty())
            .map(|c| format!("FedAuth={}; rtFa={}", c.fedauth, c.rtfa));

        if probe_direct_media_url(client, &candidate, cookie_hdr.as_deref()).await {
            state
                .logger
                .info("Extracted verified direct download URL via window.g_fileInfo");
            return Some(ResolvedVideoData {
                media_url: candidate,
                title: item_name,
                cookies,
                direct_fallback: None,
                detected_format: None,
                http_headers: Vec::new(),
                expected_size: payload.expected_size,
                transcript: None,
                transcript_warning: None,
            });
        }
    }

    None
}

#[derive(Clone, Copy, Debug)]
pub struct ExtractOptions {
    pub prefer_direct: bool,
    pub allow_dash_fallback: bool,
    pub allow_direct_fallback: bool,
    pub capture_direct_fallback: bool,
    pub clean_manifest: bool,
    pub keep_auth_window_open: bool,
    pub fetch_transcript: bool,
    pub transcript_only: bool,
}

async fn resolve_dash_from_g_file_info(
    payload: &ExtractorPayload,
    client: &Client,
    session: &ChromiumSession,
    tab: &BrowserTab,
    latest_page_url: &str,
    opts: ExtractOptions,
    state: &AppState,
) -> Option<ResolvedVideoData> {
    let t_url = payload.transform_url.as_deref()?;
    let manifest_url = make_manifest_url_from_transform_url(t_url, opts.clean_manifest)?;
    let title = match payload
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !is_placeholder_title(n))
    {
        Some(n) => n.to_string(),
        None => fetch_filename_from_docid(client, &manifest_url).await,
    };

    let direct_fallback = if opts.capture_direct_fallback
        && payload.is_download_blocked != Some(true)
        && let Some(dl_url) = payload.download_url.as_deref().and_then(sanitize_http_url)
        && let Ok(cookie_target) = Url::parse(&dl_url).or_else(|_| Url::parse(latest_page_url))
    {
        let cookies = session.read_auth_cookies(tab, &cookie_target).await;
        Some(DirectFallback {
            media_url: dl_url,
            cookies,
        })
    } else {
        None
    };

    state
        .logger
        .info("Extracted stream manifest via window.g_fileInfo");

    Some(ResolvedVideoData {
        media_url: manifest_url.to_string(),
        title,
        cookies: None,
        direct_fallback,
        detected_format: None,
        http_headers: Vec::new(),
        expected_size: payload.expected_size,
        transcript: None,
        transcript_warning: None,
    })
}

fn is_pdf_payload(payload: &ExtractorPayload) -> bool {
    if payload
        .extension
        .as_deref()
        .is_some_and(|e| e.trim().trim_start_matches('.').eq_ignore_ascii_case("pdf"))
    {
        return true;
    }
    if payload
        .name
        .as_deref()
        .is_some_and(|n| n.trim().to_ascii_lowercase().ends_with(".pdf"))
    {
        return true;
    }
    payload
        .transform_url
        .as_deref()
        .is_some_and(is_pdf_transform_url)
}

fn is_sharepoint_host(url: &Url) -> bool {
    url.host_str().is_some_and(|h| {
        let lower = h.to_ascii_lowercase();
        lower.ends_with(".sharepoint.com")
            || lower == "sharepoint.com"
            || lower.ends_with(".sharepoint-df.com")
    })
}

async fn build_pdf_headers(
    session: &ChromiumSession,
    tab: &BrowserTab,
    target_url: &str,
    bearer_token: Option<&str>,
    referer: &str,
    include_cookies: bool,
) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    if include_cookies
        && let Ok(parsed) = Url::parse(target_url)
        && is_sharepoint_host(&parsed)
    {
        let cookie = session.format_cookie_header(tab, &parsed).await;
        if !cookie.is_empty() {
            headers.push(("Cookie".to_string(), cookie));
        }
    }
    if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
        let val = if tok.to_ascii_lowercase().starts_with("bearer ") {
            tok.to_string()
        } else {
            format!("Bearer {tok}")
        };
        headers.push(("Authorization".to_string(), val));
    }
    if !referer.is_empty() {
        headers.push(("Referer".to_string(), referer.to_string()));
    }
    headers
}

async fn resolve_pdf_from_g_file_info(
    payload: &ExtractorPayload,
    client: &Client,
    session: &ChromiumSession,
    tab: &BrowserTab,
    latest_page_url: &str,
    state: &AppState,
) -> Option<ResolvedVideoData> {
    let mut item_name = clean_extracted_name(payload.name.as_deref());

    let transform_passthrough_url = payload
        .transform_url
        .as_deref()
        .and_then(make_passthrough_pdf_url)
        .map(|u| u.to_string());
    let transform_passthrough_sp_url = payload
        .transform_url
        .as_deref()
        .zip(payload.sp_item_url.as_deref())
        .zip(payload.drive_access_token.as_deref())
        .and_then(|((t, sp), tok)| make_passthrough_pdf_url_with_sp_item(t, sp, tok))
        .map(|u| u.to_string());
    let transform_pdf_url = payload
        .transform_url
        .as_deref()
        .and_then(make_pdf_transform_url)
        .map(|u| u.to_string());
    let docid_target = payload
        .transform_url
        .as_deref()
        .and_then(docid_target_from_transform_url);
    let docid_content_url = docid_target.as_deref().and_then(make_drive_content_url);
    let sp_item_url = payload.sp_item_url.as_deref().and_then(sanitize_http_url);
    let sp_content_url = sp_item_url.as_deref().and_then(make_drive_content_url);
    let direct_download_url = payload.download_url.as_deref().and_then(sanitize_http_url);

    let mut meta_download_url = None;
    if let Some(ref target) = docid_target
        && let Some(meta) = fetch_drive_item_meta(client, target, None).await
    {
        apply_drive_item_meta(&mut item_name, &mut meta_download_url, meta);
    }
    if (item_name.is_empty()
        || !item_name.to_ascii_lowercase().ends_with(".pdf")
        || meta_download_url.is_none())
        && let Some(ref sp_url) = sp_item_url
        && let Ok(parsed_sp) = Url::parse(sp_url)
    {
        let cookie_hdr = session.format_cookie_header(tab, &parsed_sp).await;
        if !cookie_hdr.is_empty()
            && let Some(meta) = fetch_drive_item_meta(client, sp_url, Some(&cookie_hdr)).await
        {
            apply_drive_item_meta(&mut item_name, &mut meta_download_url, meta);
        }
    }

    let drive_token = payload.drive_access_token.as_deref();
    let blocked = payload.is_download_blocked == Some(true);

    let mut candidates: Vec<(&'static str, String, bool, bool)> = Vec::new();
    if blocked {
        if let Some(u) = transform_passthrough_url {
            candidates.push(("transform/passthrough", u, false, false));
        }
        if let Some(u) = transform_passthrough_sp_url {
            candidates.push(("transform/passthrough (spItemUrl+token)", u, false, false));
        }
        if let Some(u) = transform_pdf_url {
            candidates.push(("transform/pdf", u, false, false));
        }
        if let Some(u) = docid_content_url {
            candidates.push(("docid/content", u, false, false));
        }
        if let Some(u) = sp_content_url {
            candidates.push(("spItemUrl/content", u, true, true));
        }
        if let Some(u) = meta_download_url {
            candidates.push(("driveItem @content.downloadUrl", u, true, false));
        }
        if let Some(u) = direct_download_url {
            candidates.push(("downloadUrl", u, true, false));
        }
    } else {
        if let Some(u) = direct_download_url {
            candidates.push(("downloadUrl", u, true, false));
        }
        if let Some(u) = meta_download_url {
            candidates.push(("driveItem @content.downloadUrl", u, true, false));
        }
        if let Some(u) = sp_content_url {
            candidates.push(("spItemUrl/content", u, true, true));
        }
        if let Some(u) = docid_content_url {
            candidates.push(("docid/content", u, false, false));
        }
        if let Some(u) = transform_passthrough_url {
            candidates.push(("transform/passthrough", u, false, false));
        }
        if let Some(u) = transform_passthrough_sp_url {
            candidates.push(("transform/passthrough (spItemUrl+token)", u, false, false));
        }
        if let Some(u) = transform_pdf_url {
            candidates.push(("transform/pdf", u, false, false));
        }
    }

    let mut seen = std::collections::HashSet::new();
    for (label, url, send_cookies, send_bearer) in candidates {
        if !seen.insert(url.clone()) {
            continue;
        }
        let headers = build_pdf_headers(
            session,
            tab,
            &url,
            send_bearer.then_some(drive_token).flatten(),
            latest_page_url,
            send_cookies,
        )
        .await;
        if let Some(hit) = probe_pdf_url(client, &url, &headers).await {
            let final_title = finalize_pdf_title(item_name, hit.filename, latest_page_url, &url);
            state.logger.info(format!("Extracted PDF URL via {label}"));
            return Some(ResolvedVideoData {
                media_url: url,
                title: final_title,
                cookies: None,
                direct_fallback: None,
                detected_format: Some(OutputFormat::Pdf),
                http_headers: headers,
                expected_size: payload.expected_size,
                transcript: None,
                transcript_warning: None,
            });
        }
    }

    None
}

async fn try_resolve_g_file_info(
    payload: &ExtractorPayload,
    client: &Client,
    session: &ChromiumSession,
    tab: &BrowserTab,
    latest_page_url: &str,
    opts: ExtractOptions,
    state: &AppState,
) -> Option<ResolvedVideoData> {
    let current_vid = extract_video_id_param(latest_page_url);
    let is_stale = match payload.file_ref.as_deref() {
        Some(fr)
            if !fr.is_empty()
                && !current_vid.is_empty()
                && !fr.contains('/')
                && !current_vid.contains('/') =>
        {
            normalize_guid(fr) != normalize_guid(&current_vid)
        }
        _ => false,
    };
    if is_stale {
        return None;
    }

    if is_pdf_payload(payload) {
        return resolve_pdf_from_g_file_info(payload, client, session, tab, latest_page_url, state)
            .await;
    }

    if opts.prefer_direct {
        if let Some(direct) =
            resolve_direct_from_g_file_info(payload, client, session, tab, latest_page_url, state)
                .await
        {
            return Some(direct);
        }
        if !opts.allow_dash_fallback {
            return None;
        }
        state
            .logger
            .info("Direct download URL unavailable for this file; falling back to DASH manifest");
        return resolve_dash_from_g_file_info(
            payload,
            client,
            session,
            tab,
            latest_page_url,
            opts,
            state,
        )
        .await;
    }

    if let Some(dash) =
        resolve_dash_from_g_file_info(payload, client, session, tab, latest_page_url, opts, state)
            .await
    {
        return Some(dash);
    }

    if opts.allow_direct_fallback {
        return resolve_direct_from_g_file_info(
            payload,
            client,
            session,
            tab,
            latest_page_url,
            state,
        )
        .await;
    }

    None
}

async fn complete_g_file_info_extraction(
    state: &AppState,
    session: Arc<ChromiumSession>,
    tab: BrowserTab,
    auth_guard: Option<tokio::sync::MutexGuard<'_, ()>>,
    keep_auth_window_open: bool,
    resolved: ResolvedVideoData,
) -> ResolvedVideoData {
    state.auth_verified.store(true, Ordering::Release);
    drop(auth_guard);
    finish_tab_and_park(state, session, tab, true, keep_auth_window_open).await;
    resolved
}

struct ExtractionRun<'a, F> {
    app: &'a AppHandle,
    client: &'a Client,
    session: &'a ChromiumSession,
    tab: &'a mut BrowserTab,
    state: &'a AppState,
    latest_page_url: String,
    donor_json: Option<Value>,
    opts: ExtractOptions,
    on_status: &'a F,
    cancel_rx: &'a mut watch::Receiver<bool>,
    access_denied_deadline: Option<tokio::time::Instant>,
    attention_requested: bool,
    probed_pdf_g_file_info: bool,
    pending_pdf_meta: Option<ExtractorPayload>,
    sp_item_url: Option<String>,
    transform_url: Option<String>,
    has_transcripts: Option<bool>,
    sp_api_bearer: Option<String>,
    drive_access_token: Option<String>,
    transcript_meta: Option<TranscriptMeta>,
    captured_title: String,
}

use crate::download::wait_for_cancel;

impl<F: Fn(&str)> ExtractionRun<'_, F> {
    async fn request_attention(&mut self, title: &str, body: &str) {
        if !self.attention_requested {
            self.attention_requested = true;
            self.session.bring_tab_to_front(self.tab).await;
            notify_browser_attention(self.app, self.state, title, body);
        }
    }

    async fn on_top_navigated(&mut self, url: &str, update_status: bool) {
        if url.is_empty() || url == "about:blank" {
            return;
        }
        self.latest_page_url = url.to_string();
        if is_access_denied_url(url) {
            self.access_denied_deadline =
                Some(tokio::time::Instant::now() + Duration::from_millis(2500));
            if update_status {
                (self.on_status)("Checking access permissions...");
            }
            return;
        }
        self.access_denied_deadline = None;
        if is_sign_in_url(url) {
            self.state.auth_verified.store(false, Ordering::Release);
            if update_status {
                (self.on_status)("Waiting for sign-in in Chromium window...");
                self.request_attention(
                    "Spout sign-in required",
                    "Finish Microsoft sign-in in the Chromium window to continue.",
                )
                .await;
            }
        } else if update_status {
            (self.on_status)("Loading SharePoint page...");
        }
    }

    fn capture_payload_hints(&mut self, payload: &ExtractorPayload) {
        if let Some(sp) = payload.sp_item_url.as_deref().and_then(sanitize_http_url) {
            self.sp_item_url = Some(sp);
        }
        if let Some(t) = payload.transform_url.as_deref().and_then(sanitize_http_url) {
            self.transform_url = Some(t);
        }
        if let Some(has) = payload.has_transcripts {
            self.has_transcripts = Some(has);
        }
        if let Some(bearer) = payload
            .sp_api_bearer
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.sp_api_bearer = Some(bearer.to_string());
        }
        if let Some(token) = payload
            .drive_access_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.drive_access_token = Some(token.to_string());
        }
        if let Some(t_url) = payload
            .transcript_url
            .as_deref()
            .and_then(sanitize_http_url)
        {
            self.transcript_meta = Some(TranscriptMeta {
                temporary_download_url: t_url,
                display_name: payload.transcript_display_name.clone(),
                language_tag: payload.transcript_language_tag.clone(),
            });
        }
        let cleaned_name = clean_extracted_name(payload.name.as_deref());
        if !cleaned_name.is_empty() {
            self.captured_title = cleaned_name;
        }
    }

    async fn resolve_transcript_attachment(
        &self,
        resolved_media_url: Option<&str>,
    ) -> Result<Option<TranscriptPayload>, AppError> {
        if self.has_transcripts == Some(false) && self.transcript_meta.is_none() {
            return Ok(None);
        }

        let meta = if let Some(ref captured) = self.transcript_meta {
            Some(captured.clone())
        } else {
            let item_or_docid = self
                .sp_item_url
                .as_deref()
                .map(ToString::to_string)
                .or_else(|| resolved_media_url.and_then(extract_docid_url))
                .or_else(|| self.transform_url.as_deref().and_then(extract_docid_url));

            if let Some(ref target) = item_or_docid {
                let parsed = Url::parse(target)
                    .or_else(|_| Url::parse(&self.latest_page_url))
                    .ok();
                let cookie_hdr = match parsed {
                    Some(ref u) => Some(self.session.format_cookie_header(self.tab, u).await),
                    None => None,
                };
                let mut bearers = Vec::new();
                if let Some(b) = self.sp_api_bearer.as_deref() {
                    bearers.push(b);
                }
                if let Some(b) = self.drive_access_token.as_deref() {
                    bearers.push(b);
                }
                fetch_transcript_metadata(
                    self.client,
                    target,
                    cookie_hdr.as_deref(),
                    &bearers,
                    Some((self.session, self.tab)),
                )
                .await?
            } else {
                None
            }
        };

        let Some(transcript_meta) = meta else {
            return Ok(None);
        };

        let rewritten_download_url = rewrite_transcript_mcas_url(
            &transcript_meta.temporary_download_url,
            &self.latest_page_url,
        );
        let cookie_hdr = Url::parse(&rewritten_download_url)
            .or_else(|_| Url::parse(&self.latest_page_url))
            .ok();
        let cookie_str = match cookie_hdr {
            Some(ref u) => Some(self.session.format_cookie_header(self.tab, u).await),
            None => None,
        };
        let payload = download_transcript_payload(
            self.client,
            &transcript_meta,
            &self.latest_page_url,
            cookie_str.as_deref(),
            Some((self.session, self.tab)),
        )
        .await?;
        Ok(Some(payload))
    }

    async fn resolve_early_transcript(&mut self) -> Option<ResolvedVideoData> {
        if !self.opts.transcript_only {
            return None;
        }
        match self.resolve_transcript_attachment(None).await {
            Ok(Some(tr)) => {
                self.state
                    .logger
                    .info("Extracted SharePoint transcript via intercepted metadata");
                Some(ResolvedVideoData {
                    media_url: self.latest_page_url.clone(),
                    title: self.captured_title.clone(),
                    cookies: None,
                    direct_fallback: None,
                    detected_format: None,
                    http_headers: Vec::new(),
                    expected_size: None,
                    transcript: Some(tr),
                    transcript_warning: None,
                })
            }
            Ok(None) => None,
            Err(err) => {
                self.state
                    .logger
                    .warn(format!("Early transcript extraction failed: {err}"));
                None
            }
        }
    }

    async fn wait_for_transcript_retry(
        &mut self,
        resolved_media_url: Option<&str>,
    ) -> Result<Option<TranscriptPayload>, AppError> {
        let initial = self.resolve_transcript_attachment(resolved_media_url).await;
        if let Ok(Some(tr)) = initial {
            return Ok(Some(tr));
        }
        if self.has_transcripts == Some(false) && self.transcript_meta.is_none() {
            return Ok(None);
        }
        if self.transcript_meta.is_some()
            || (self.sp_api_bearer.is_some() && self.has_transcripts != Some(true))
        {
            return initial;
        }

        let wait_ms = if self.has_transcripts == Some(true) {
            4000
        } else {
            1500
        };
        let wait_deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
        let mut last_result = initial;
        while tokio::time::Instant::now() < wait_deadline {
            let rem = wait_deadline.saturating_duration_since(tokio::time::Instant::now());
            let recv = tokio::select! {
                _ = wait_for_cancel(self.cancel_rx) => return Err(AppError::Aborted),
                res = timeout(rem, self.tab.events_rx.recv()) => res,
            };
            match recv {
                Ok(Some(BrowserEvent::Payload(payload))) => {
                    if !payload.page_url.is_empty() {
                        self.latest_page_url.clone_from(&payload.page_url);
                    }
                    self.capture_payload_hints(&payload);
                    if matches!(payload.kind.as_str(), "sp_api_bearer" | "transcript_meta") {
                        match self.resolve_transcript_attachment(resolved_media_url).await {
                            Ok(Some(tr)) => return Ok(Some(tr)),
                            res if payload.kind == "transcript_meta" => return res,
                            res => last_result = res,
                        }
                    }
                }
                Ok(Some(BrowserEvent::TargetClosed(tid))) if tid == self.tab.target_id => {
                    let _ = release_tab_slot(self.state);
                    return Err(AppError::AuthWindowClosed);
                }
                Ok(Some(BrowserEvent::Closed) | None) => {
                    let _ = release_tab_slot(self.state);
                    clear_dead_browser(self.state).await;
                    return Err(AppError::AuthWindowClosed);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        last_result
    }

    async fn attach_transcript_or_warning(&mut self, resolved: &mut ResolvedVideoData) {
        if !self.opts.fetch_transcript
            || resolved.transcript.is_some()
            || resolved.detected_format == Some(OutputFormat::Pdf)
        {
            return;
        }
        match self
            .wait_for_transcript_retry(Some(&resolved.media_url))
            .await
        {
            Ok(Some(tr)) => resolved.transcript = Some(tr),
            Ok(None) => {
                if self.has_transcripts == Some(true) {
                    let msg = "SharePoint reported a transcript, but it could not be retrieved."
                        .to_string();
                    self.state.logger.warn(&msg);
                    resolved.transcript_warning = Some(msg);
                }
            }
            Err(err) => {
                let msg = format!("Transcript extraction failed: {err}");
                self.state.logger.warn(&msg);
                resolved.transcript_warning = Some(msg);
            }
        }
    }

    async fn try_resolve_payload(
        &mut self,
        payload: &ExtractorPayload,
    ) -> Option<ResolvedVideoData> {
        if !payload.page_url.is_empty() {
            self.latest_page_url.clone_from(&payload.page_url);
        }
        self.capture_payload_hints(payload);
        if self.opts.transcript_only {
            if is_pdf_payload(payload) {
                return None;
            }
            if self.has_transcripts == Some(false) && self.transcript_meta.is_none() {
                return None;
            }
            if let Ok(Some(tr)) = self.resolve_transcript_attachment(None).await {
                self.state
                    .logger
                    .info("Extracted SharePoint transcript via API");
                return Some(ResolvedVideoData {
                    media_url: self.latest_page_url.clone(),
                    title: self.captured_title.clone(),
                    cookies: None,
                    direct_fallback: None,
                    detected_format: None,
                    http_headers: Vec::new(),
                    expected_size: None,
                    transcript: Some(tr),
                    transcript_warning: None,
                });
            }
            return None;
        }
        if is_pdf_payload(payload) {
            self.pending_pdf_meta = Some(payload.clone());
            if self.probed_pdf_g_file_info {
                return None;
            }
            self.probed_pdf_g_file_info = true;
        }
        try_resolve_g_file_info(
            payload,
            self.client,
            self.session,
            self.tab,
            &self.latest_page_url,
            self.opts,
            self.state,
        )
        .await
    }

    async fn try_resolve_captured_pdf(
        &mut self,
        payload: &ExtractorPayload,
    ) -> Option<ResolvedVideoData> {
        let url = payload
            .download_url
            .as_deref()
            .and_then(sanitize_http_url)?;
        let headers = build_pdf_headers(
            self.session,
            self.tab,
            &url,
            payload.auth_header.as_deref(),
            &self.latest_page_url,
            true,
        )
        .await;
        let hit = probe_pdf_url(self.client, &url, &headers).await?;

        if self.pending_pdf_meta.is_none()
            && let Some(p) = self.session.probe_g_file_info(self.tab).await
            && is_pdf_payload(&p)
        {
            self.pending_pdf_meta = Some(p);
        }

        let mut raw_title = clean_extracted_name(
            self.pending_pdf_meta
                .as_ref()
                .and_then(|m| m.name.as_deref()),
        );
        if raw_title.is_empty()
            && let Ok(parsed_url) = Url::parse(&url)
        {
            let docid_name = fetch_filename_from_docid(self.client, &parsed_url).await;
            if !is_placeholder_title(&docid_name) {
                raw_title = docid_name;
            }
        }
        let title = finalize_pdf_title(raw_title, hit.filename, &self.latest_page_url, &url);
        let expected_size = self.pending_pdf_meta.as_ref().and_then(|m| m.expected_size);

        self.state
            .logger
            .info("Extracted PDF URL via Chromium network response");
        Some(ResolvedVideoData {
            media_url: url,
            title,
            cookies: None,
            direct_fallback: None,
            detected_format: Some(OutputFormat::Pdf),
            http_headers: headers,
            expected_size,
            transcript: None,
            transcript_warning: None,
        })
    }

    async fn probe_g_file_info(&mut self) -> Option<ResolvedVideoData> {
        if is_sign_in_url(&self.latest_page_url) {
            return None;
        }
        let payload = self.session.probe_g_file_info(self.tab).await?;
        self.try_resolve_payload(&payload).await
    }

    fn handle_donor_payload(&mut self, donor_json: Option<Value>) -> bool {
        if let Some(json) = donor_json
            && is_known_donor_response(&json)
        {
            self.donor_json = Some(json);
            return true;
        }
        false
    }

    async fn wait_phase_1_player(&mut self) -> Result<(Option<ResolvedVideoData>, bool), AppError> {
        let mut g_info_poll = tokio::time::interval(Duration::from_millis(250));
        g_info_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let attention_deadline = tokio::time::Instant::now() + ATTENTION_STALL_TIMEOUT;

        loop {
            let denied_deadline = self
                .access_denied_deadline
                .unwrap_or_else(tokio::time::Instant::now);
            let wait_for_stall_attention = !self.attention_requested
                && !is_sign_in_url(&self.latest_page_url)
                && self.donor_json.is_none()
                && self.access_denied_deadline.is_none();
            tokio::select! {
                _ = wait_for_cancel(self.cancel_rx) => return Err(AppError::Aborted),
                _ = tokio::time::sleep_until(denied_deadline), if self.access_denied_deadline.is_some() => {
                    return Err(AppError::AccessDenied("You don't have access to this item.".to_string()));
                }
                _ = tokio::time::sleep_until(attention_deadline), if wait_for_stall_attention => {
                    (self.on_status)("Attention needed in Chromium window...");
                    self.request_attention(
                        "Spout needs your attention",
                        "Please check the Chromium window to continue downloading.",
                    )
                    .await;
                }
                _ = g_info_poll.tick(), if !is_sign_in_url(&self.latest_page_url) => {
                    if let Some(resolved) = self.probe_g_file_info().await {
                        return Ok((Some(resolved), false));
                    }
                }
                ev = self.tab.events_rx.recv() => match ev {
                    Some(BrowserEvent::TopNavigated(url)) => {
                        if crate::sharepoint::g_file_info::is_throttle_url(&url) {
                            return Err(throttled_error(None));
                        }
                        self.on_top_navigated(&url, true).await;
                    }
                    Some(BrowserEvent::Payload(payload)) => {
                        if !payload.page_url.is_empty() {
                            self.latest_page_url.clone_from(&payload.page_url);
                        }
                        match payload.kind.as_str() {
                            "throttled" => {
                                return Err(throttled_error(Some(&payload)));
                            }
                            "access_denied" => {
                                return Err(AppError::AccessDenied(access_denied_message(&payload)));
                            }
                            "attention_needed" => {
                                (self.on_status)("Waiting for verification in Chromium window...");
                                let body = payload
                                    .message
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|m| !m.is_empty())
                                    .unwrap_or(
                                        "Complete the verification check in the Chromium window to continue.",
                                    );
                                self.request_attention("Spout verification required", body)
                                    .await;
                            }
                            "sp_api_bearer" | "transcript_meta" => {
                                self.capture_payload_hints(&payload);
                                if let Some(resolved) = self.resolve_early_transcript().await {
                                    return Ok((Some(resolved), false));
                                }
                            }
                            "g_file_info" => {
                                self.capture_payload_hints(&payload);
                                if self.opts.transcript_only
                                    && payload.has_transcripts == Some(false)
                                    && self.transcript_meta.is_none()
                                {
                                    return Err(AppError::Extraction(
                                        "SharePoint reports no transcript for this recording."
                                            .to_string(),
                                    ));
                                }
                                if let Some(resolved) = self.try_resolve_payload(&payload).await {
                                    return Ok((Some(resolved), false));
                                }
                            }
                            "pdf_response" => {
                                if let Some(resolved) =
                                    self.try_resolve_captured_pdf(&payload).await
                                {
                                    return Ok((Some(resolved), false));
                                }
                            }
                            "donor_json" => {
                                if self.handle_donor_payload(payload.donor_json)
                                    && self.opts.prefer_direct
                                {
                                    return Ok((None, false));
                                }
                            }
                            "player_ready" if self.pending_pdf_meta.is_none() => {
                                (self.on_status)("Reading stream metadata...");
                                return Ok((None, true));
                            }
                            _ => {}
                        }
                    }
                    Some(BrowserEvent::TargetClosed(tid)) if tid == self.tab.target_id => {
                        let _ = release_tab_slot(self.state);
                        return Err(AppError::AuthWindowClosed);
                    }
                    Some(BrowserEvent::Closed) | None => {
                        let _ = release_tab_slot(self.state);
                        clear_dead_browser(self.state).await;
                        return Err(AppError::AuthWindowClosed);
                    }
                    Some(BrowserEvent::TargetClosed(_)) => {}
                }
            }
        }
    }

    async fn wait_phase_2_settle(&mut self) -> Result<Option<ResolvedVideoData>, AppError> {
        let settle_deadline = tokio::time::Instant::now() + Duration::from_millis(2000);
        while tokio::time::Instant::now() < settle_deadline {
            if let Some(resolved) = self.probe_g_file_info().await {
                return Ok(Some(resolved));
            }
            let rem = settle_deadline
                .saturating_duration_since(tokio::time::Instant::now())
                .min(Duration::from_millis(250));
            let recv = tokio::select! {
                _ = wait_for_cancel(self.cancel_rx) => return Err(AppError::Aborted),
                res = timeout(rem, self.tab.events_rx.recv()) => res,
            };
            match recv {
                Ok(Some(BrowserEvent::TopNavigated(url))) => {
                    if crate::sharepoint::g_file_info::is_throttle_url(&url) {
                        return Err(throttled_error(None));
                    }
                    self.on_top_navigated(&url, false).await;
                }
                Ok(Some(BrowserEvent::Payload(payload))) => {
                    if !payload.page_url.is_empty() {
                        self.latest_page_url.clone_from(&payload.page_url);
                    }
                    if payload.kind == "throttled" {
                        return Err(throttled_error(Some(&payload)));
                    } else if payload.kind == "access_denied" {
                        return Err(AppError::AccessDenied(access_denied_message(&payload)));
                    } else if matches!(payload.kind.as_str(), "sp_api_bearer" | "transcript_meta") {
                        self.capture_payload_hints(&payload);
                        if let Some(resolved) = self.resolve_early_transcript().await {
                            return Ok(Some(resolved));
                        }
                    } else if payload.kind == "g_file_info" {
                        if let Some(resolved) = self.try_resolve_payload(&payload).await {
                            return Ok(Some(resolved));
                        }
                    } else if payload.kind == "donor_json" {
                        let _ = self.handle_donor_payload(payload.donor_json);
                    }
                }
                Ok(Some(BrowserEvent::TargetClosed(tid))) if tid == self.tab.target_id => {
                    let _ = release_tab_slot(self.state);
                    return Err(AppError::AuthWindowClosed);
                }
                Ok(Some(BrowserEvent::Closed) | None) => {
                    let _ = release_tab_slot(self.state);
                    clear_dead_browser(self.state).await;
                    return Err(AppError::AuthWindowClosed);
                }
                Ok(Some(BrowserEvent::TargetClosed(_))) | Err(_) => {}
            }
        }
        Ok(None)
    }

    async fn wait_phase_3_reload(&mut self) -> Result<Option<ResolvedVideoData>, AppError> {
        self.state
            .logger
            .info("g_fileInfo unavailable; reloading for RenderListDataAsStream fallback");
        (self.on_status)("Reloading page for stream info...");
        let _ = self.session.reload_tab(self.tab).await;

        let reload_deadline = tokio::time::Instant::now() + Duration::from_millis(3200);
        while tokio::time::Instant::now() < reload_deadline {
            let rem = reload_deadline.saturating_duration_since(tokio::time::Instant::now());
            let recv = tokio::select! {
                _ = wait_for_cancel(self.cancel_rx) => return Err(AppError::Aborted),
                res = timeout(rem, self.tab.events_rx.recv()) => res,
            };
            match recv {
                Ok(Some(BrowserEvent::TopNavigated(url))) => {
                    if crate::sharepoint::g_file_info::is_throttle_url(&url) {
                        return Err(throttled_error(None));
                    }
                    self.on_top_navigated(&url, false).await;
                }
                Ok(Some(BrowserEvent::Payload(payload))) => {
                    if !payload.page_url.is_empty() {
                        self.latest_page_url.clone_from(&payload.page_url);
                    }
                    if payload.kind == "throttled" {
                        return Err(throttled_error(Some(&payload)));
                    } else if payload.kind == "access_denied" {
                        return Err(AppError::AccessDenied(access_denied_message(&payload)));
                    } else if matches!(payload.kind.as_str(), "sp_api_bearer" | "transcript_meta") {
                        self.capture_payload_hints(&payload);
                        if let Some(resolved) = self.resolve_early_transcript().await {
                            return Ok(Some(resolved));
                        }
                    } else if payload.kind == "g_file_info" {
                        if let Some(resolved) = self.try_resolve_payload(&payload).await {
                            return Ok(Some(resolved));
                        }
                    } else if payload.kind == "donor_json"
                        && self.handle_donor_payload(payload.donor_json)
                    {
                        break;
                    }
                }
                Ok(Some(BrowserEvent::TargetClosed(tid))) if tid == self.tab.target_id => {
                    let _ = release_tab_slot(self.state);
                    return Err(AppError::AuthWindowClosed);
                }
                Ok(Some(BrowserEvent::Closed) | None) => {
                    let _ = release_tab_slot(self.state);
                    clear_dead_browser(self.state).await;
                    return Err(AppError::AuthWindowClosed);
                }
                Ok(Some(BrowserEvent::TargetClosed(_))) => {}
                Err(_) => break,
            }
        }
        Ok(None)
    }
}

pub async fn extract_video_data<F>(
    app: &AppHandle,
    state: &AppState,
    video_url: &str,
    opts: ExtractOptions,
    cancel_rx: &mut watch::Receiver<bool>,
    on_status: F,
) -> Result<ResolvedVideoData, AppError>
where
    F: Fn(&str),
{
    if *cancel_rx.borrow() {
        return Err(AppError::Aborted);
    }

    let parsed_url = Url::parse(video_url)?;
    let client = &state.http_client;

    // Serialize initial extraction until SharePoint authentication is verified so
    // concurrent tasks do not open multiple competing login tabs simultaneously.
    let auth_guard = if state.auth_verified.load(Ordering::Acquire) {
        None
    } else {
        on_status("Waiting for sign-in check...");
        let guard = tokio::select! {
            _ = wait_for_cancel(cancel_rx) => return Err(AppError::Aborted),
            guard = state.auth_gate.lock() => guard,
        };
        if state.auth_verified.load(Ordering::Acquire) {
            drop(guard);
            None
        } else {
            Some(guard)
        }
    };

    if *cancel_rx.borrow() {
        return Err(AppError::Aborted);
    }

    state
        .logger
        .info(format!("Extracting metadata via Chromium: {video_url}"));
    on_status("Opening Chromium tab...");

    let (session, mut tab) =
        acquire_visible_session_and_tab(app, state, video_url, Some(cancel_rx)).await?;
    on_status("Loading SharePoint page...");

    let mut run = ExtractionRun {
        app,
        client,
        session: &session,
        tab: &mut tab,
        state,
        latest_page_url: video_url.to_string(),
        donor_json: None,
        opts,
        on_status: &on_status,
        cancel_rx,
        access_denied_deadline: None,
        attention_requested: false,
        probed_pdf_g_file_info: false,
        pending_pdf_meta: None,
        sp_item_url: None,
        transform_url: None,
        has_transcripts: None,
        sp_api_bearer: None,
        drive_access_token: None,
        transcript_meta: None,
        captured_title: String::new(),
    };

    let phase_result: Result<(Option<ResolvedVideoData>, bool), AppError> = async {
        let (phase_1_resolved, player_ready) = run.wait_phase_1_player().await?;
        if let Some(resolved) = phase_1_resolved {
            return Ok((Some(resolved), false));
        }
        if player_ready && let Some(resolved) = run.wait_phase_2_settle().await? {
            return Ok((Some(resolved), false));
        }
        if run.donor_json.is_none()
            && let Some(resolved) = run.wait_phase_3_reload().await?
        {
            return Ok((Some(resolved), false));
        }
        Ok((None, true))
    }
    .await;

    let (resolved_opt, _) = match phase_result {
        Ok(v) => v,
        Err(err @ (AppError::Aborted | AppError::AccessDenied(_))) => {
            drop(auth_guard);
            finish_tab_and_park(state, session, tab, false, opts.keep_auth_window_open).await;
            return Err(err);
        }
        Err(err) => return Err(err),
    };

    if let Some(mut resolved) = resolved_opt {
        run.attach_transcript_or_warning(&mut resolved).await;
        return Ok(complete_g_file_info_extraction(
            state,
            session,
            tab,
            auth_guard,
            opts.keep_auth_window_open,
            resolved,
        )
        .await);
    }

    let latest_page_url = run.latest_page_url.clone();
    let Some(donor) = run.donor_json.take() else {
        if opts.transcript_only {
            let fallback_res = run.wait_for_transcript_retry(None).await;
            match fallback_res {
                Ok(Some(tr)) => {
                    let resolved = ResolvedVideoData {
                        media_url: latest_page_url,
                        title: run.captured_title.clone(),
                        cookies: None,
                        direct_fallback: None,
                        detected_format: None,
                        http_headers: Vec::new(),
                        expected_size: None,
                        transcript: Some(tr),
                        transcript_warning: None,
                    };
                    drop(run);
                    return Ok(complete_g_file_info_extraction(
                        state,
                        session,
                        tab,
                        auth_guard,
                        opts.keep_auth_window_open,
                        resolved,
                    )
                    .await);
                }
                Ok(None) => {
                    let msg = if run.has_transcripts == Some(false) {
                        "SharePoint reports no transcript for this recording."
                    } else {
                        "No transcript found for this SharePoint recording."
                    };
                    drop(run);
                    finish_tab_and_park(state, session, tab, false, opts.keep_auth_window_open)
                        .await;
                    return Err(AppError::Extraction(msg.to_string()));
                }
                Err(err) => {
                    drop(run);
                    finish_tab_and_park(state, session, tab, false, opts.keep_auth_window_open)
                        .await;
                    return Err(err);
                }
            }
        }
        drop(run);
        finish_tab_and_park(state, session, tab, false, opts.keep_auth_window_open).await;
        return Err(AppError::Extraction(
            "Unable to find a valid SharePoint donor response".to_string(),
        ));
    };

    let vid = extract_video_id_param(&latest_page_url);
    let mut result = if let Some((passthrough_url, donor_title)) =
        make_passthrough_pdf_from_donor(&donor, &vid, None)
        && let Some(hit) = probe_pdf_url(client, passthrough_url.as_str(), &[]).await
    {
        let mut raw_title = clean_extracted_name(Some(&donor_title));
        if raw_title.is_empty() {
            let docid_name = fetch_filename_from_docid(client, &passthrough_url).await;
            if !is_placeholder_title(&docid_name) {
                raw_title = docid_name;
            }
        }
        let title = finalize_pdf_title(
            raw_title,
            hit.filename,
            &latest_page_url,
            passthrough_url.as_str(),
        );
        state
            .logger
            .info("Extracted PDF URL via donor transform/passthrough");
        Ok(ResolvedVideoData {
            media_url: passthrough_url.to_string(),
            title,
            cookies: None,
            direct_fallback: None,
            detected_format: Some(OutputFormat::Pdf),
            http_headers: Vec::new(),
            expected_size: None,
            transcript: None,
            transcript_warning: None,
        })
    } else if opts.prefer_direct {
        let direct_fallback = match make_direct_url(&donor, &vid) {
            Ok(link) => Some(link),
            Err(err) if opts.allow_dash_fallback => {
                state.logger.warn(format!(
                    "Direct donor fallback failed ({err}); using DASH manifest"
                ));
                None
            }
            Err(err) => {
                drop(run);
                finish_tab_and_park(state, session, tab, false, opts.keep_auth_window_open).await;
                return Err(err);
            }
        };

        if let Some(link) = direct_fallback {
            let title = link.rsplit('/').next().unwrap_or_default().to_string();
            let target_url = Url::parse(&latest_page_url).unwrap_or(parsed_url);
            let cookies = session.read_auth_cookies(run.tab, &target_url).await;
            Ok(ResolvedVideoData {
                media_url: link,
                title,
                cookies: Some(cookies),
                direct_fallback: None,
                detected_format: None,
                http_headers: Vec::new(),
                expected_size: None,
                transcript: None,
                transcript_warning: None,
            })
        } else {
            resolve_dash_from_donor(DonorDashRequest {
                client,
                session: &session,
                tab: run.tab,
                donor: &donor,
                vid: &vid,
                latest_page_url: &latest_page_url,
                clean_manifest: opts.clean_manifest,
                capture_direct_fallback: false,
            })
            .await
        }
    } else {
        let dash_res = resolve_dash_from_donor(DonorDashRequest {
            client,
            session: &session,
            tab: run.tab,
            donor: &donor,
            vid: &vid,
            latest_page_url: &latest_page_url,
            clean_manifest: opts.clean_manifest,
            capture_direct_fallback: opts.capture_direct_fallback,
        })
        .await;

        match dash_res {
            Ok(data) => Ok(data),
            Err(dash_err) if opts.allow_direct_fallback => match make_direct_url(&donor, &vid) {
                Ok(link) => {
                    state.logger.warn(format!(
                        "DASH donor manifest unavailable ({dash_err}); falling back to direct download"
                    ));
                    let title = link.rsplit('/').next().unwrap_or_default().to_string();
                    let target_url = Url::parse(&latest_page_url).unwrap_or(parsed_url);
                    let cookies = session.read_auth_cookies(run.tab, &target_url).await;
                    Ok(ResolvedVideoData {
                        media_url: link,
                        title,
                        cookies: Some(cookies),
                        direct_fallback: None,
                        detected_format: None,
                        http_headers: Vec::new(),
                        expected_size: None,
                        transcript: None,
                        transcript_warning: None,
                    })
                }
                Err(_) => Err(dash_err),
            },
            Err(dash_err) => Err(dash_err),
        }
    };

    if let Ok(ref mut resolved) = result {
        if opts.transcript_only && resolved.transcript.is_none() {
            match run
                .wait_for_transcript_retry(Some(&resolved.media_url))
                .await
            {
                Ok(Some(tr)) => resolved.transcript = Some(tr),
                Ok(None) => {
                    let msg = if run.has_transcripts == Some(false) {
                        "SharePoint reports no transcript for this recording."
                    } else {
                        "No transcript found for this SharePoint recording."
                    };
                    drop(run);
                    finish_tab_and_park(state, session, tab, false, opts.keep_auth_window_open)
                        .await;
                    return Err(AppError::Extraction(msg.to_string()));
                }
                Err(err) => {
                    drop(run);
                    finish_tab_and_park(state, session, tab, false, opts.keep_auth_window_open)
                        .await;
                    return Err(err);
                }
            }
        } else {
            run.attach_transcript_or_warning(resolved).await;
        }
    }

    drop(run);
    if result.is_ok() {
        state.auth_verified.store(true, Ordering::Release);
    }
    drop(auth_guard);
    finish_tab_and_park(
        state,
        session,
        tab,
        result.is_ok(),
        opts.keep_auth_window_open,
    )
    .await;
    result
}

struct DonorDashRequest<'a> {
    client: &'a Client,
    session: &'a ChromiumSession,
    tab: &'a BrowserTab,
    donor: &'a Value,
    vid: &'a str,
    latest_page_url: &'a str,
    clean_manifest: bool,
    capture_direct_fallback: bool,
}

async fn resolve_dash_from_donor(req: DonorDashRequest<'_>) -> Result<ResolvedVideoData, AppError> {
    let DonorDashRequest {
        client,
        session,
        tab,
        donor,
        vid,
        latest_page_url,
        clean_manifest,
        capture_direct_fallback,
    } = req;
    let manifest_url = match make_manifest_url_from_donor(donor, vid, None, clean_manifest) {
        Ok(u) => u,
        Err(_) => {
            let fallback_sp =
                fetch_sp_item_url_fallback(client, session, tab, latest_page_url).await;
            make_manifest_url_from_donor(donor, vid, fallback_sp.as_deref(), clean_manifest)?
        }
    };
    let title = fetch_filename_from_docid(client, &manifest_url).await;
    let direct_fallback = if capture_direct_fallback
        && let Ok(link) = make_direct_url(donor, vid)
        && let Ok(cookie_target) = Url::parse(&link).or_else(|_| Url::parse(latest_page_url))
    {
        let cookies = session.read_auth_cookies(tab, &cookie_target).await;
        Some(DirectFallback {
            media_url: link,
            cookies,
        })
    } else {
        None
    };
    Ok(ResolvedVideoData {
        media_url: manifest_url.to_string(),
        title,
        cookies: None,
        direct_fallback,
        detected_format: None,
        http_headers: Vec::new(),
        expected_size: None,
        transcript: None,
        transcript_warning: None,
    })
}

async fn wait_for_folder_navigation<F>(
    app: &AppHandle,
    state: &AppState,
    session: &ChromiumSession,
    tab: &mut BrowserTab,
    marker: &str,
    on_status: &F,
) -> Result<String, AppError>
where
    F: Fn(&str),
{
    let attention_deadline = tokio::time::Instant::now() + ATTENTION_STALL_TIMEOUT;
    let mut attention_requested = false;

    loop {
        let ev = tokio::select! {
            _ = tokio::time::sleep_until(attention_deadline), if !attention_requested => {
                attention_requested = true;
                on_status("Attention needed in Chromium window...");
                session.bring_tab_to_front(tab).await;
                notify_browser_attention(
                    app,
                    state,
                    "Spout needs your attention",
                    "Please check the Chromium window to continue importing folders.",
                );
                continue;
            }
            ev = tab.events_rx.recv() => ev,
        };

        match ev {
            Some(BrowserEvent::TopNavigated(url)) if url.contains(marker) => return Ok(url),
            Some(BrowserEvent::TopNavigated(url)) => {
                if !url.is_empty() && url != "about:blank" {
                    if is_sign_in_url(&url) {
                        on_status("Waiting for sign-in in Chromium window...");
                        if !attention_requested {
                            attention_requested = true;
                            session.bring_tab_to_front(tab).await;
                            notify_browser_attention(
                                app,
                                state,
                                "Spout sign-in required",
                                "Finish Microsoft sign-in in the Chromium window to continue.",
                            );
                        }
                    } else {
                        on_status("Loading SharePoint folder...");
                    }
                }
            }
            Some(BrowserEvent::Payload(payload)) if payload.kind == "access_denied" => {
                return Err(AppError::AccessDenied(access_denied_message(&payload)));
            }
            Some(BrowserEvent::Payload(payload)) if payload.kind == "attention_needed" => {
                on_status("Waiting for verification in Chromium window...");
                if !attention_requested {
                    attention_requested = true;
                    session.bring_tab_to_front(tab).await;
                    let body = payload
                        .message
                        .as_deref()
                        .map(str::trim)
                        .filter(|m| !m.is_empty())
                        .unwrap_or(
                            "Complete the verification check in the Chromium window to continue.",
                        );
                    notify_browser_attention(app, state, "Spout verification required", body);
                }
            }
            Some(BrowserEvent::Payload(payload)) if payload.page_url.contains(marker) => {
                return Ok(payload.page_url);
            }
            Some(BrowserEvent::TargetClosed(tid)) if tid == tab.target_id => {
                return Err(AppError::AuthWindowClosed);
            }
            Some(BrowserEvent::Closed) | None => {
                set_tracked_pid(state, None);
                return Err(AppError::AuthWindowClosed);
            }
            _ => {}
        }
    }
}

pub async fn import_folder_urls<F>(
    app: &AppHandle,
    state: &AppState,
    folder_urls: &[String],
    recursive: bool,
    sort_type: u8,
    keep_auth_window_open: bool,
    on_status: F,
) -> Result<Vec<String>, AppError>
where
    F: Fn(&str),
{
    let first = folder_urls
        .first()
        .ok_or_else(|| AppError::Extraction("No folder URLs provided".to_string()))?;
    let first_caps = FOLDER_URL_RE
        .captures(first)
        .ok_or_else(|| AppError::Extraction("Unknown folder URL format".to_string()))?;
    let first_root = first_caps.get(1).map_or_default(|m| m.as_str());

    on_status("Opening Chromium tab...");
    let (session, mut tab) = acquire_visible_session_and_tab(app, state, first, None).await?;
    on_status("Loading SharePoint folder...");
    let first_marker = format!("/{first_root}/");

    if let Err(err) =
        wait_for_folder_navigation(app, state, &session, &mut tab, &first_marker, &on_status).await
    {
        finish_tab_and_park(state, session, tab, false, keep_auth_window_open).await;
        return Err(err);
    }

    on_status("Scanning folders for videos...");
    let mut collected: Vec<FolderVideoItem> = Vec::new();

    for folder_url in folder_urls {
        let Some(caps) = FOLDER_URL_RE.captures(folder_url) else {
            state
                .logger
                .warn(format!("Skipping unrecognized folder URL: {folder_url}"));
            continue;
        };
        let seg = caps.get(1).map_or_default(|m| m.as_str());
        let sep = format!("/{seg}/");
        let full_folder_url = if folder_url
            .split(&sep)
            .nth(1)
            .is_some_and(|rest| rest.contains('/'))
        {
            folder_url.clone()
        } else {
            while tab.events_rx.try_recv().is_ok() {}
            session.navigate_tab(&tab, folder_url);
            let resolved_page =
                match wait_for_folder_navigation(app, state, &session, &mut tab, &sep, &on_status)
                    .await
                {
                    Ok(p) => p,
                    Err(err) => {
                        finish_tab_and_park(state, session, tab, false, keep_auth_window_open)
                            .await;
                        return Err(err);
                    }
                };
            let p_url = match Url::parse(&resolved_page) {
                Ok(u) => u,
                Err(err) => {
                    finish_tab_and_park(state, session, tab, false, keep_auth_window_open).await;
                    return Err(err.into());
                }
            };
            let Some(id_param) = p_url
                .query_pairs()
                .find(|(k, _)| k == "id")
                .map(|(_, v)| v.into_owned())
            else {
                finish_tab_and_park(state, session, tab, false, keep_auth_window_open).await;
                return Err(AppError::Extraction(format!(
                    "Unable to resolve short folder URL: {resolved_page}"
                )));
            };
            let mut id_parts = id_param.split(&sep);
            let prefix = id_parts.next().unwrap_or_default();
            let suffix = id_parts.next().unwrap_or_default();
            format!(
                "{}/:f:/r{}/{}/{}?csf=1&web=1",
                p_url.origin().ascii_serialization(),
                prefix,
                seg,
                suffix
            )
        };

        let parsed_folder = match Url::parse(&full_folder_url) {
            Ok(u) => u,
            Err(err) => {
                finish_tab_and_park(state, session, tab, false, keep_auth_window_open).await;
                return Err(err.into());
            }
        };
        let base_folder = format!(
            "{}{}",
            parsed_folder.origin().ascii_serialization(),
            parsed_folder.path()
        );
        let cookie_header = session.format_cookie_header(&tab, &parsed_folder).await;
        let mut videos = match fetch_videos_in_folder(
            &state.http_client,
            &cookie_header,
            &base_folder,
            recursive,
        )
        .await
        {
            Ok(v) => v,
            Err(err) => {
                finish_tab_and_park(state, session, tab, false, keep_auth_window_open).await;
                return Err(err);
            }
        };
        collected.append(&mut videos);
    }

    finish_tab_and_park(state, session, tab, true, keep_auth_window_open).await;
    Ok(sort_folder_videos(collected, sort_type))
}

pub fn clear_session_data(app: &AppHandle, state: &AppState) -> Result<(), AppError> {
    kill_tracked_browser(state);
    state.auth_verified.store(false, Ordering::Release);
    let dir = profile_dir(app)?;
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    if let Ok(base) = app.path().app_data_dir() {
        let legacy = base.join("webview-profile");
        if legacy.exists() {
            let _ = std::fs::remove_dir_all(&legacy);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        ATTENTION_NOTIFY_COOLDOWN_MS, access_denied_message, apply_drive_item_meta,
        finalize_pdf_title, is_access_denied_url, is_pdf_payload,
        should_send_attention_notification,
    };
    use crate::sharepoint::g_file_info::DriveItemMeta;
    use crate::state::{AppState, ExtractorPayload};

    fn base_payload() -> ExtractorPayload {
        ExtractorPayload {
            kind: "access_denied".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn is_access_denied_url_detects_sharepoint_access_denied_page() {
        assert!(is_access_denied_url(
            "https://contoso.sharepoint.com/sites/A/_layouts/15/AccessDenied.aspx?Source=foo"
        ));
        assert!(!is_access_denied_url(
            "https://contoso.sharepoint.com/sites/A/_layouts/15/stream.aspx?id=foo"
        ));
    }

    #[test]
    fn access_denied_message_uses_extracted_text_or_fallback() {
        let mut p = base_payload();
        assert_eq!(
            access_denied_message(&p),
            "You don't have access to this item."
        );
        p.message = Some("  You don't have access to this item.  ".to_string());
        assert_eq!(
            access_denied_message(&p),
            "You don't have access to this item."
        );
    }

    #[test]
    fn should_send_attention_notification_rate_limits_within_cooldown() {
        let state = AppState::new();
        assert!(should_send_attention_notification(&state, 10_000));
        assert!(!should_send_attention_notification(&state, 12_000));
        assert!(should_send_attention_notification(
            &state,
            10_000 + ATTENTION_NOTIFY_COOLDOWN_MS
        ));
    }

    #[test]
    fn is_pdf_payload_detects_extension_filename_and_transform_url() {
        let mut by_ext = base_payload();
        by_ext.extension = Some(".pdf".to_string());
        assert!(is_pdf_payload(&by_ext));

        let mut by_name = base_payload();
        by_name.name = Some("Week_01 Reading Material.PDF".to_string());
        assert!(is_pdf_payload(&by_name));

        let mut by_transform = base_payload();
        by_transform.transform_url = Some(
            "https://germanywestcentral1-mediap.svc.ms/transform/thumbnail?inputFormat=pdf&docid=https%3A%2F%2Fexample.com"
                .to_string(),
        );
        assert!(is_pdf_payload(&by_transform));

        let mut video = base_payload();
        video.extension = Some(".mp4".to_string());
        video.name = Some("Lecture 01.mp4".to_string());
        assert!(!is_pdf_payload(&video));
    }

    #[test]
    fn finalize_pdf_title_ignores_placeholders_and_prefers_real_pdf_names() {
        let mut item_name = "<Topic Name>".to_string();
        let mut direct_url = None;
        apply_drive_item_meta(
            &mut item_name,
            &mut direct_url,
            DriveItemMeta {
                name: "Week_01 Reading Material.pdf".to_string(),
                download_url: None,
            },
        );
        assert_eq!(item_name, "Week_01 Reading Material.pdf");

        let from_cd = finalize_pdf_title(
            "<Topic Name>".to_string(),
            Some("Week_02 Notes.pdf".to_string()),
            "https://contoso.sharepoint.com/sites/A/stream.aspx",
            "https://mediap.svc.ms/transform/passthrough",
        );
        assert_eq!(from_cd, "Week_02 Notes.pdf");
    }
}
