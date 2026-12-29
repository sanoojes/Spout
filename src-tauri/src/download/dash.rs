use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dash_mpd::fetch::{DashDownloader, HttpClient, ProgressObserver};
use dash_mpd_core::{
    AdaptationSet, BaseURL, ContentProtection, MPD, Period, Representation, SegmentList,
    SegmentTemplate, is_audio_adaptation, is_video_adaptation,
};
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use regex::Regex;
use reqwest::StatusCode;
use std::sync::LazyLock;
use tauri::AppHandle;
use tokio::io::{AsyncWriteExt, BufWriter};
use tokio::time::Instant;
use url::Url;

use crate::download::ytdlp::{format_bytes, format_remaining};
use crate::download::{
    DownloadEvent, DownloadTarget, cleanup_empty_managed_tmp, emit_download_event,
    format_progress_detail, move_file_with_fallback, next_cr_or_lf_line, remove_task_temp_files,
    resolve_temp_dir, task_temp_prefix,
};
use crate::error::AppError;
use crate::sharepoint::g_file_info::is_throttle_url;
use crate::state::{ActiveDownloadHandle, AppSettings, AppState, MaxQuality, OutputFormat};

const CHROME_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const FRAGMENT_MAX_ATTEMPTS: usize = 6;
const RATE_LIMIT_MAX_ATTEMPTS: usize = 12;
const RETRY_AFTER_MIN_MS: u64 = 2_000;
const RETRY_AFTER_MAX_MS: u64 = 180_000;
const HARD_DRM_SCHEMES: [&str; 3] = [
    "edef8ba9-79d6-4ace-a3c8-27dcd51d21ed", // Widevine
    "9a04f079-9840-4286-ab92-e65be0885f95", // PlayReady
    "94ce86fb-07ff-4f43-adb8-93d2fa968ca2", // FairPlay
];

static NUMBER_FMT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$Number%0(\d+)d\$").expect("static Number format regex valid"));

#[derive(Clone, Debug, PartialEq, Eq)]
enum TrackKind {
    Video,
    Audio,
}

struct ResolvedSegmentUrls {
    init_url: Option<String>,
    segments: Vec<String>,
}

struct DashRunCtx<'a> {
    state: &'a AppState,
    app: &'a AppHandle,
    tmp_dir: &'a Path,
    task_prefix: &'a str,
    task_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ResolvedTrack {
    kind: TrackKind,
    init_url: Option<String>,
    segments: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum PlanOutcome {
    Parallel(Vec<ResolvedTrack>),
    FallbackToCrate(&'static str),
}

struct ActiveTaskHandleGuard<'a> {
    state: &'a AppState,
    task_id: u64,
}

impl Drop for ActiveTaskHandleGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.state.active_downloads.lock() {
            map.remove(&self.task_id);
        }
    }
}

struct CrateProgressBridge {
    task_id: u64,
    app: AppHandle,
    tasks_out: Arc<std::sync::Mutex<HashMap<u64, crate::state::ActiveTaskSnapshot>>>,
    rt_out: Arc<std::sync::Mutex<HashMap<u64, crate::state::RuntimeTaskSnapshot>>>,
    last_pct: std::sync::Mutex<Option<u8>>,
}

impl ProgressObserver for CrateProgressBridge {
    fn update(&self, percent: u32, bandwidth: u64, message: &str) {
        let pct = percent.min(99) as u8;
        let speed_text = (bandwidth > 1).then(|| format!("{}/s", format_bytes(bandwidth as f64)));
        let trimmed = message.trim();
        let stage_text =
            (!trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("done")).then_some(trimmed);
        let detail = format_progress_detail(stage_text, None, speed_text.as_deref(), None);
        if let Ok(mut last) = self.last_pct.lock() {
            if *last == Some(pct) && pct < 99 {
                return;
            }
            *last = Some(pct);
        }
        AppState::update_task_progress(&self.tasks_out, self.task_id, pct, &detail);
        emit_download_event(
            &self.app,
            &self.rt_out,
            DownloadEvent::Progress {
                id: self.task_id,
                percent: pct,
                detail,
            },
        );
    }
}

fn build_http_client(force_ipv4: bool) -> Result<HttpClient, AppError> {
    let mut builder = HttpClient::builder()
        .user_agent(CHROME_USER_AGENT)
        .http2_adaptive_window(true)
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .pool_max_idle_per_host(24);

    if force_ipv4 {
        builder = builder.local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    }

    builder
        .build()
        .map_err(|e| AppError::Process(format!("Failed to initialize HTTP/2 client: {e}")))
}

fn has_hard_drm(protections: &[ContentProtection]) -> bool {
    protections.iter().any(|cp| {
        let lower = cp.schemeIdUri.to_ascii_lowercase();
        HARD_DRM_SCHEMES.iter().any(|uuid| lower.contains(uuid))
    })
}

fn join_base_urls(mut current: Url, layers: [&[BaseURL]; 4]) -> Result<Url, AppError> {
    for list in layers {
        if let Some(first) = list.first() {
            let candidate = first.base.trim();
            if !candidate.is_empty() {
                current = current.join(candidate).map_err(|e| {
                    AppError::Extraction(format!("Invalid MPD BaseURL '{candidate}': {e}"))
                })?;
            }
        }
    }
    Ok(current)
}

fn resolve_segment_url(base: &Url, raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Ok(trimmed.to_string());
    }
    base.join(trimmed)
        .map(|u| u.to_string())
        .map_err(|e| AppError::Extraction(format!("Invalid DASH segment URL '{trimmed}': {e}")))
}

fn expand_segment_template(
    template: &str,
    rep_id: &str,
    bandwidth: u64,
    number: u64,
    time: u64,
) -> String {
    let mut out = NUMBER_FMT_RE
        .replace_all(template, |caps: &regex::Captures<'_>| {
            let width = caps
                .get(1)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1);
            format!("{number:0width$}")
        })
        .into_owned();

    out = out
        .replace("$RepresentationID$", rep_id)
        .replace("$Bandwidth$", &bandwidth.to_string())
        .replace("$Number$", &number.to_string())
        .replace("$Time$", &time.to_string())
        .replace("$$", "$");
    out
}

fn merge_segment_template(
    period: Option<&SegmentTemplate>,
    adaptation: Option<&SegmentTemplate>,
    rep: Option<&SegmentTemplate>,
) -> Option<SegmentTemplate> {
    if period.is_none() && adaptation.is_none() && rep.is_none() {
        return None;
    }
    let mut merged = SegmentTemplate::default();
    for layer in [period, adaptation, rep].into_iter().flatten() {
        if layer.media.is_some() {
            merged.media.clone_from(&layer.media);
        }
        if layer.initialization.is_some() {
            merged.initialization.clone_from(&layer.initialization);
        }
        if layer.Initialization.is_some() {
            merged.Initialization.clone_from(&layer.Initialization);
        }
        if layer.startNumber.is_some() {
            merged.startNumber = layer.startNumber;
        }
        if layer.endNumber.is_some() {
            merged.endNumber = layer.endNumber;
        }
        if layer.duration.is_some() {
            merged.duration = layer.duration;
        }
        if layer.timescale.is_some() {
            merged.timescale = layer.timescale;
        }
        if layer.SegmentTimeline.is_some() {
            merged.SegmentTimeline.clone_from(&layer.SegmentTimeline);
        }
    }
    Some(merged)
}

fn resolve_from_template(
    tpl: &SegmentTemplate,
    track_base: &Url,
    rep: &Representation,
    period_secs: Option<f64>,
) -> Result<Option<ResolvedSegmentUrls>, AppError> {
    let rep_id = rep.id.as_deref().unwrap_or("");
    let bandwidth = rep.bandwidth.unwrap_or(0);
    let start_num = tpl.startNumber.unwrap_or(1);

    let init_tpl = tpl.initialization.as_deref().or_else(|| {
        tpl.Initialization
            .as_ref()
            .and_then(|i| i.sourceURL.as_deref())
    });
    let init_url = match init_tpl {
        Some(raw) if !raw.trim().is_empty() => {
            let expanded = expand_segment_template(raw, rep_id, bandwidth, start_num, 0);
            Some(resolve_segment_url(track_base, &expanded)?)
        }
        _ => None,
    };

    let Some(media_tpl) = tpl.media.as_deref().filter(|s| !s.trim().is_empty()) else {
        return Ok(None);
    };

    let mut segments = Vec::new();
    if let Some(ref timeline) = tpl.SegmentTimeline {
        let mut t: u64 = 0;
        let mut seg_num = start_num;
        let timescale = tpl.timescale.unwrap_or(1).max(1) as f64;

        for entry in &timeline.segments {
            if let Some(explicit_t) = entry.t {
                t = explicit_t;
            }
            if let Some(explicit_n) = entry.n {
                seg_num = explicit_n;
            }
            let repeats = match entry.r {
                Some(r) if r >= 0 => r as u64,
                Some(_) => {
                    let Some(total_secs) = period_secs.filter(|&d| d > 0.0) else {
                        return Ok(None);
                    };
                    if entry.d == 0 {
                        return Ok(None);
                    }
                    let total_ticks = (total_secs * timescale).ceil() as u64;
                    let remaining = total_ticks.saturating_sub(t);
                    remaining.div_ceil(entry.d).saturating_sub(1)
                }
                None => 0,
            };

            for _ in 0..=repeats {
                let expanded = expand_segment_template(media_tpl, rep_id, bandwidth, seg_num, t);
                segments.push(resolve_segment_url(track_base, &expanded)?);
                t = t.saturating_add(entry.d);
                seg_num = seg_num.saturating_add(1);
            }
        }
    } else if let Some(dur) = tpl.duration.filter(|&d| d > 0.0)
        && let Some(total_secs) = period_secs.filter(|&d| d > 0.0)
    {
        let timescale = tpl.timescale.unwrap_or(1).max(1) as f64;
        let seg_secs = dur / timescale;
        if seg_secs <= 0.0 {
            return Ok(None);
        }
        let count = if let Some(end_num) = tpl.endNumber.filter(|&e| e >= start_num) {
            end_num - start_num + 1
        } else {
            (total_secs / seg_secs).ceil() as u64
        };
        let step_ticks = dur.round().max(1.0) as u64;
        for i in 0..count {
            let seg_num = start_num.saturating_add(i);
            let t = i.saturating_mul(step_ticks);
            let expanded = expand_segment_template(media_tpl, rep_id, bandwidth, seg_num, t);
            segments.push(resolve_segment_url(track_base, &expanded)?);
        }
    } else {
        return Ok(None);
    }

    if segments.is_empty() {
        return Ok(None);
    }

    Ok(Some(ResolvedSegmentUrls { init_url, segments }))
}

fn resolve_from_list(
    list: &SegmentList,
    track_base: &Url,
) -> Result<Option<ResolvedSegmentUrls>, AppError> {
    if list.href.is_some() || list.segment_urls.is_empty() {
        return Ok(None);
    }
    let init_url = match list
        .Initialization
        .as_ref()
        .and_then(|i| i.sourceURL.as_deref())
    {
        Some(raw) if !raw.trim().is_empty() => Some(resolve_segment_url(track_base, raw)?),
        _ => None,
    };
    let mut segments = Vec::with_capacity(list.segment_urls.len());
    for su in &list.segment_urls {
        let Some(ref media) = su.media else {
            return Ok(None);
        };
        segments.push(resolve_segment_url(track_base, media)?);
    }
    Ok(Some(ResolvedSegmentUrls { init_url, segments }))
}

fn select_video_rep<'a>(
    sets: &[&'a AdaptationSet],
    max_quality: MaxQuality,
) -> Option<(&'a AdaptationSet, &'a Representation)> {
    let mut candidates: Vec<(&AdaptationSet, &Representation, u64, u64)> = Vec::new();
    for &as_set in sets {
        for rep in &as_set.representations {
            let h = rep.height.or(as_set.height).unwrap_or(0);
            let bw = rep.bandwidth.unwrap_or(0);
            candidates.push((as_set, rep, h, bw));
        }
    }
    if candidates.is_empty() {
        return None;
    }

    if let Some(max_h) = max_quality.max_height().map(u64::from) {
        let within: Vec<_> = candidates
            .iter()
            .copied()
            .filter(|(_, _, h, _)| *h > 0 && *h <= max_h)
            .collect();
        if let Some((a, r, _, _)) = within
            .into_iter()
            .max_by_key(|(_, rep, h, bw)| (*h, is_h264_rep(rep), *bw))
        {
            return Some((a, r));
        }
        if let Some((a, r, _, _)) = candidates
            .iter()
            .copied()
            .filter(|(_, _, h, _)| *h > 0)
            .min_by_key(|(_, _, h, bw)| (*h, std::cmp::Reverse(*bw)))
        {
            return Some((a, r));
        }
    }

    candidates
        .into_iter()
        .max_by_key(|(_, rep, h, bw)| (*h, is_h264_rep(rep), *bw))
        .map(|(a, r, _, _)| (a, r))
}

fn is_h264_rep(rep: &Representation) -> bool {
    rep.codecs
        .as_deref()
        .is_some_and(|c| c.to_ascii_lowercase().contains("avc"))
}

fn select_audio_rep<'a>(
    sets: &[&'a AdaptationSet],
) -> Option<(&'a AdaptationSet, &'a Representation)> {
    sets.iter()
        .flat_map(|&as_set| as_set.representations.iter().map(move |rep| (as_set, rep)))
        .max_by_key(|(_, rep)| rep.bandwidth.unwrap_or(0))
}

fn resolve_track_segments(
    kind: TrackKind,
    mpd: &MPD,
    period: &Period,
    adaptation: &AdaptationSet,
    rep: &Representation,
    manifest_url: &Url,
) -> Result<Option<ResolvedTrack>, AppError> {
    if adaptation.href.is_some()
        || rep.href.is_some()
        || period.SegmentBase.is_some()
        || adaptation.SegmentBase.is_some()
        || rep.SegmentBase.is_some()
    {
        return Ok(None);
    }

    let period_secs = period
        .duration
        .or(mpd.mediaPresentationDuration)
        .map(|d| d.as_secs_f64());

    let track_base = join_base_urls(
        manifest_url.clone(),
        [
            &mpd.base_url,
            &period.BaseURL,
            &adaptation.BaseURL,
            &rep.BaseURL,
        ],
    )?;

    if let Some(tpl) = merge_segment_template(
        period.SegmentTemplate.as_ref(),
        adaptation.SegmentTemplate.as_ref(),
        rep.SegmentTemplate.as_ref(),
    ) {
        return match resolve_from_template(&tpl, &track_base, rep, period_secs)? {
            Some(resolved) => Ok(Some(ResolvedTrack {
                kind,
                init_url: resolved.init_url,
                segments: resolved.segments,
            })),
            None => Ok(None),
        };
    }

    if let Some(list) = rep
        .SegmentList
        .as_ref()
        .or(adaptation.SegmentList.as_ref())
        .or(period.SegmentList.as_ref())
    {
        return match resolve_from_list(list, &track_base)? {
            Some(resolved) => Ok(Some(ResolvedTrack {
                kind,
                init_url: resolved.init_url,
                segments: resolved.segments,
            })),
            None => Ok(None),
        };
    }

    if !rep.BaseURL.is_empty() && track_base != *manifest_url {
        return Ok(Some(ResolvedTrack {
            kind,
            init_url: None,
            segments: vec![track_base.to_string()],
        }));
    }

    Ok(None)
}

fn resolve_parallel_plan(
    mpd_xml: &str,
    manifest_url: &Url,
    format: OutputFormat,
    max_quality: MaxQuality,
) -> Result<PlanOutcome, AppError> {
    let mpd = dash_mpd_core::parse(mpd_xml)
        .map_err(|e| AppError::Extraction(format!("Failed parsing DASH MPD manifest: {e}")))?;

    if has_hard_drm(&mpd.ContentProtection) {
        return Err(AppError::Extraction(
            "This SharePoint video is DRM-protected and cannot be downloaded.".to_string(),
        ));
    }

    if mpd.mpdtype.as_deref() == Some("dynamic") {
        return Ok(PlanOutcome::FallbackToCrate("dynamic MPD"));
    }
    if mpd.periods.len() != 1 {
        return Ok(PlanOutcome::FallbackToCrate("multi-period MPD"));
    }

    let period = &mpd.periods[0];
    if period.href.is_some() {
        return Ok(PlanOutcome::FallbackToCrate("XLink Period"));
    }
    if has_hard_drm(&period.ContentProtection) {
        return Err(AppError::Extraction(
            "This SharePoint video is DRM-protected and cannot be downloaded.".to_string(),
        ));
    }

    let video_sets: Vec<&AdaptationSet> = period
        .adaptations
        .iter()
        .filter(is_video_adaptation)
        .collect();
    let audio_sets: Vec<&AdaptationSet> = period
        .adaptations
        .iter()
        .filter(is_audio_adaptation)
        .collect();

    let mut chosen: Vec<(TrackKind, &AdaptationSet, &Representation)> = Vec::new();
    if format.is_audio() {
        if let Some((a, r)) = select_audio_rep(&audio_sets) {
            chosen.push((TrackKind::Audio, a, r));
        } else if let Some((a, r)) = select_video_rep(&video_sets, max_quality) {
            chosen.push((TrackKind::Audio, a, r));
        }
    } else {
        if let Some((a, r)) = select_video_rep(&video_sets, max_quality) {
            chosen.push((TrackKind::Video, a, r));
        }
        if let Some((a, r)) = select_audio_rep(&audio_sets) {
            chosen.push((TrackKind::Audio, a, r));
        }
    }

    if chosen.is_empty() {
        return Ok(PlanOutcome::FallbackToCrate(
            "no matching video/audio tracks",
        ));
    }

    let mut tracks = Vec::with_capacity(chosen.len());
    for (kind, adaptation, rep) in chosen {
        if has_hard_drm(&adaptation.ContentProtection) || has_hard_drm(&rep.ContentProtection) {
            return Err(AppError::Extraction(
                "This SharePoint video is DRM-protected and cannot be downloaded.".to_string(),
            ));
        }
        if !adaptation.ContentProtection.is_empty() || !rep.ContentProtection.is_empty() {
            return Ok(PlanOutcome::FallbackToCrate("encrypted ContentProtection"));
        }
        let Some(track) =
            resolve_track_segments(kind, &mpd, period, adaptation, rep, manifest_url)?
        else {
            return Ok(PlanOutcome::FallbackToCrate("unsupported segment layout"));
        };
        tracks.push(track);
    }

    Ok(PlanOutcome::Parallel(tracks))
}

fn is_retriable_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::REQUEST_TIMEOUT | StatusCode::CONFLICT | StatusCode::TOO_MANY_REQUESTS
    ) || status.is_server_error()
}

fn url_host_key(raw_url: &str) -> String {
    Url::parse(raw_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_else(|| "default".to_string())
}

fn clamp_retry_after_ms(ms: u64) -> Duration {
    Duration::from_millis(ms.clamp(RETRY_AFTER_MIN_MS, RETRY_AFTER_MAX_MS))
}

fn parse_retry_after_ms_with_now(
    headers: &reqwest::header::HeaderMap,
    now_utc_ms: i64,
) -> Option<Duration> {
    for key in ["x-ms-retry-after-ms", "retry-after-ms"] {
        if let Some(val) = headers.get(key).and_then(|v| v.to_str().ok())
            && let Ok(ms) = val.trim().parse::<u64>()
            && ms > 0
        {
            return Some(clamp_retry_after_ms(ms));
        }
    }
    if let Some(raw) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
    {
        let trimmed = raw.trim();
        if let Ok(secs) = trimmed.parse::<u64>() {
            if secs > 0 {
                return Some(clamp_retry_after_ms(secs.saturating_mul(1_000)));
            }
        } else if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(trimmed) {
            let diff_ms =
                (dt.timestamp_millis() - now_utc_ms).max(RETRY_AFTER_MIN_MS as i64) as u64;
            return Some(clamp_retry_after_ms(diff_ms));
        }
    }
    None
}

fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    parse_retry_after_ms_with_now(headers, chrono::Utc::now().timestamp_millis())
}

fn is_throttle_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    )
}

fn retry_delay_ms(attempt: usize, retry_after: Option<Duration>) -> Duration {
    if let Some(d) = retry_after {
        return d;
    }
    let ms = (300_u64.saturating_mul(1_u64 << attempt.saturating_sub(1))).min(8_000);
    Duration::from_millis(ms)
}

fn fallback_cooldown_jitter_ms() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    u64::from(nanos % 750)
}

async fn fetch_manifest_with_retry(
    client: &HttpClient,
    media_url: &str,
    gate_ctx: FetchGateCtx<'_>,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<(Url, String), AppError> {
    let host = url_host_key(media_url);
    let mut rate_limit_attempts = 0;
    let mut other_attempts = 0;
    loop {
        if *cancel_rx.borrow() {
            return Err(AppError::Aborted);
        }

        let slot = gate_ctx
            .gate
            .acquire(&host, gate_ctx.auto_mode, &mut cancel_rx)
            .await?;

        let resp = tokio::select!(
            _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
            res = client.get(media_url).send() => res,
        );

        match resp {
            Ok(resp) if resp.status().is_success() => {
                if is_throttle_url(resp.url().as_str()) {
                    let server_retry = parse_retry_after(resp.headers());
                    drop(resp);
                    drop(slot);
                    rate_limit_attempts += 1;
                    let total_attempts = rate_limit_attempts + other_attempts;
                    if rate_limit_attempts >= RATE_LIMIT_MAX_ATTEMPTS {
                        return Err(AppError::Process(format!(
                            "SharePoint throttled request (throttle.htm) after {total_attempts} attempt(s)"
                        )));
                    }
                    let decision = gate_ctx.gate.record_throttle_at(
                        &host,
                        Instant::now(),
                        gate_ctx.auto_mode,
                        true,
                        server_retry,
                        fallback_cooldown_jitter_ms(),
                    );
                    log_throttle_decision(&gate_ctx, &host, "throttle.htm", true, &decision);
                    continue;
                }
                if let Some(ct) = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    && ct.to_ascii_lowercase().contains("text/html")
                {
                    return Err(AppError::Extraction(
                        "SharePoint returned HTML instead of DASH manifest (session expired or access denied)"
                            .to_string(),
                    ));
                }
                let final_url = resp.url().clone();
                let xml = tokio::select!(
                    _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
                    body = resp.text() => body,
                )
                .map_err(|e| AppError::Process(format!("Failed reading DASH manifest XML: {e}")))?;
                return Ok((final_url, xml));
            }
            Ok(resp) => {
                let status = resp.status();
                let rate_limited = is_throttle_status(status);
                let server_retry = parse_retry_after(resp.headers());
                drop(resp);
                drop(slot);

                let total_attempts = rate_limit_attempts + other_attempts + 1;
                if !is_retriable_status(status) {
                    return Err(AppError::Process(format!("DASH manifest HTTP {status}")));
                }
                if rate_limited {
                    rate_limit_attempts += 1;
                    if rate_limit_attempts >= RATE_LIMIT_MAX_ATTEMPTS {
                        return Err(AppError::Process(format!(
                            "DASH manifest HTTP {status} after {total_attempts} attempt(s)"
                        )));
                    }
                } else {
                    other_attempts += 1;
                    if other_attempts >= FRAGMENT_MAX_ATTEMPTS {
                        return Err(AppError::Process(format!(
                            "DASH manifest HTTP {status} after {total_attempts} attempt(s)"
                        )));
                    }
                }

                let decision = gate_ctx.gate.record_throttle_at(
                    &host,
                    Instant::now(),
                    gate_ctx.auto_mode,
                    rate_limited,
                    server_retry,
                    fallback_cooldown_jitter_ms(),
                );
                log_throttle_decision(
                    &gate_ctx,
                    &host,
                    &status.to_string(),
                    rate_limited,
                    &decision,
                );
                if rate_limited {
                    continue;
                }
                let delay = retry_delay_ms(other_attempts, server_retry);
                tokio::select!(
                    _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
                    _ = tokio::time::sleep(delay) => {}
                );
            }
            Err(err) => {
                drop(slot);
                other_attempts += 1;
                let total_attempts = rate_limit_attempts + other_attempts;
                if other_attempts >= FRAGMENT_MAX_ATTEMPTS {
                    return Err(AppError::Process(format!(
                        "Failed fetching DASH manifest after {total_attempts} attempt(s): {err}"
                    )));
                }
                let decision = gate_ctx.gate.record_throttle_at(
                    &host,
                    Instant::now(),
                    gate_ctx.auto_mode,
                    false,
                    None,
                    0,
                );
                log_throttle_decision(&gate_ctx, &host, &err.to_string(), false, &decision);
                let delay = retry_delay_ms(other_attempts, None);
                tokio::select!(
                    _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
                    _ = tokio::time::sleep(delay) => {}
                );
            }
        }
    }
}

struct HostGateState {
    in_flight: usize,
    auto_limit: usize,
    learned_ceiling: usize,
    clean_streak: usize,
    throttle_streak: u32,
    last_backoff_at: Option<Instant>,
    cooldown_until: Option<Instant>,
}

struct HostGateEntry {
    state: std::sync::Mutex<HostGateState>,
    notify: tokio::sync::Notify,
}

impl HostGateEntry {
    fn new() -> Self {
        Self {
            state: std::sync::Mutex::new(HostGateState {
                in_flight: 0,
                auto_limit: DashHostGate::AUTO_START,
                learned_ceiling: DashHostGate::AUTO_START,
                clean_streak: 0,
                throttle_streak: 0,
                last_backoff_at: None,
                cooldown_until: None,
            }),
            notify: tokio::sync::Notify::new(),
        }
    }
}

struct ThrottleDecision {
    cooldown: Duration,
    scaled: Option<(usize, usize)>,
    debounced: bool,
}

/// Shared per-host HTTP rate-limit coordinator and adaptive concurrency gate for Native DASH downloads.
#[derive(Default)]
pub struct DashHostGate {
    hosts: std::sync::Mutex<HashMap<String, Arc<HostGateEntry>>>,
}

struct HostSlotGuard {
    entry: Arc<HostGateEntry>,
}

impl Drop for HostSlotGuard {
    fn drop(&mut self) {
        if let Ok(mut st) = self.entry.state.lock() {
            st.in_flight = st.in_flight.saturating_sub(1);
        }
        self.entry.notify.notify_waiters();
    }
}

impl DashHostGate {
    const AUTO_START: usize = 16;
    const AUTO_MIN: usize = 2;
    const BACKOFF_DEBOUNCE: Duration = Duration::from_millis(1500);
    const RECOVERY_COOLDOWN: Duration = Duration::from_secs(4);
    const RECOVERY_STREAK: usize = 24;
    const PROBE_COOLDOWN: Duration = Duration::from_secs(20);
    const PROBE_STREAK: usize = 48;
    const FALLBACK_COOLDOWN_MS: [u64; 5] = [3_000, 6_000, 12_000, 20_000, 30_000];

    pub fn clear(&self) {
        if let Ok(mut map) = self.hosts.lock() {
            map.clear();
        }
    }

    fn entry(&self, host: &str) -> Arc<HostGateEntry> {
        let mut map = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(host.to_ascii_lowercase())
            .or_insert_with(|| Arc::new(HostGateEntry::new()))
            .clone()
    }

    fn host_limit(&self, host: &str, configured_n: u8) -> usize {
        let entry = self.entry(host);
        let auto_limit = entry
            .state
            .lock()
            .map(|s| s.auto_limit)
            .unwrap_or(Self::AUTO_MIN);
        if configured_n > 0 {
            return auto_limit.min(usize::from(configured_n.clamp(1, 16)));
        }
        auto_limit
    }

    fn remaining_cooldown(&self, host: &str, now: Instant) -> Option<Duration> {
        let entry = self.entry(host);
        let st = entry.state.lock().unwrap_or_else(|e| e.into_inner());
        st.cooldown_until
            .filter(|&until| until > now)
            .map(|until| until.saturating_duration_since(now))
    }

    async fn acquire(
        &self,
        host: &str,
        _auto_mode: bool,
        cancel_rx: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Result<HostSlotGuard, AppError> {
        let entry = self.entry(host);
        loop {
            if *cancel_rx.borrow() {
                return Err(AppError::Aborted);
            }

            let notified = entry.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            enum WaitFor {
                Cooldown(Duration),
                Slot,
            }

            let wait_for = {
                let mut st = entry.state.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                if let Some(until) = st.cooldown_until {
                    if now < until {
                        Some(WaitFor::Cooldown(until.saturating_duration_since(now)))
                    } else {
                        st.cooldown_until = None;
                        None
                    }
                } else {
                    None
                }
                .or_else(|| {
                    // Always enforce shared per-host limit across parallel downloads (even for fixed N).
                    if st.in_flight >= st.auto_limit {
                        Some(WaitFor::Slot)
                    } else {
                        st.in_flight += 1;
                        None
                    }
                })
            };

            match wait_for {
                None => {
                    return Ok(HostSlotGuard {
                        entry: Arc::clone(&entry),
                    });
                }
                Some(WaitFor::Cooldown(dur)) => {
                    tokio::select! {
                        _ = wait_for_cancel(cancel_rx) => return Err(AppError::Aborted),
                        _ = tokio::time::sleep(dur) => {}
                        _ = &mut notified => {}
                    }
                }
                Some(WaitFor::Slot) => {
                    tokio::select! {
                        _ = wait_for_cancel(cancel_rx) => return Err(AppError::Aborted),
                        _ = &mut notified => {}
                    }
                }
            }
        }
    }

    fn record_throttle_at(
        &self,
        host: &str,
        now: Instant,
        auto_mode: bool,
        rate_limited: bool,
        server_retry_after: Option<Duration>,
        jitter_ms: u64,
    ) -> ThrottleDecision {
        let entry = self.entry(host);
        let mut st = entry.state.lock().unwrap_or_else(|e| e.into_inner());
        let debounced = st
            .last_backoff_at
            .is_some_and(|prev| now.duration_since(prev) < Self::BACKOFF_DEBOUNCE);

        if !debounced {
            st.clean_streak = 0;
            st.last_backoff_at = Some(now);
            if rate_limited {
                st.throttle_streak = st.throttle_streak.saturating_add(1);
            }
        }

        let cooldown = if rate_limited {
            let idx = (st.throttle_streak.saturating_sub(1) as usize)
                .min(Self::FALLBACK_COOLDOWN_MS.len() - 1);
            let fallback = Duration::from_millis(Self::FALLBACK_COOLDOWN_MS[idx] + jitter_ms);
            let desired = server_retry_after.unwrap_or(fallback);
            let candidate = now + desired;
            let until = st
                .cooldown_until
                .map_or(candidate, |cur| cur.max(candidate));
            st.cooldown_until = Some(until);
            until.saturating_duration_since(now)
        } else {
            Duration::ZERO
        };

        let scaled = if (auto_mode || rate_limited) && !debounced {
            let old = st.auto_limit;
            let next = (old / 2).max(Self::AUTO_MIN);
            if rate_limited {
                st.learned_ceiling = old.saturating_sub(2).clamp(4, Self::AUTO_START);
            }
            st.auto_limit = next;
            (next < old).then_some((old, next))
        } else {
            None
        };

        ThrottleDecision {
            cooldown,
            scaled,
            debounced,
        }
    }

    fn record_success_at(
        &self,
        host: &str,
        now: Instant,
        auto_mode: bool,
        was_throttled: bool,
    ) -> Option<(usize, usize)> {
        let entry = self.entry(host);
        let mut st = entry.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.cooldown_until.is_some_and(|until| now >= until) {
            st.cooldown_until = None;
        }
        // Only reset throttle_streak after sustained stability, not on the first request past cooldown.
        if st
            .last_backoff_at
            .is_some_and(|prev| now.duration_since(prev) >= Self::RECOVERY_COOLDOWN * 4)
        {
            st.throttle_streak = 0;
        }
        if was_throttled || st.auto_limit >= Self::AUTO_START {
            return None;
        }
        let _ = auto_mode;
        let probing = st.auto_limit >= st.learned_ceiling;
        let required_cooldown = if probing {
            Self::PROBE_COOLDOWN
        } else {
            Self::RECOVERY_COOLDOWN
        };
        if st
            .last_backoff_at
            .is_some_and(|prev| now.duration_since(prev) < required_cooldown)
        {
            return None;
        }
        let required_streak = if probing {
            Self::PROBE_STREAK
        } else {
            Self::RECOVERY_STREAK
        };
        st.clean_streak += 1;
        if st.clean_streak < required_streak {
            return None;
        }
        st.clean_streak = 0;
        st.throttle_streak = 0;
        let old = st.auto_limit;
        let next = if probing {
            let bumped = (old + 1).min(Self::AUTO_START);
            st.learned_ceiling = bumped;
            bumped
        } else {
            (old + 2).min(st.learned_ceiling)
        };
        st.auto_limit = next;
        if next > old {
            drop(st);
            entry.notify.notify_waiters();
            Some((old, next))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
struct FetchGateCtx<'a> {
    gate: &'a DashHostGate,
    logger: &'a crate::logging::AppLogger,
    app: &'a AppHandle,
    active_tasks: &'a std::sync::Mutex<HashMap<u64, crate::state::ActiveTaskSnapshot>>,
    runtime_tasks: &'a std::sync::Mutex<HashMap<u64, crate::state::RuntimeTaskSnapshot>>,
    task_id: u64,
    auto_mode: bool,
}

fn format_throttle_ui_detail(reason: &str, decision: &ThrottleDecision) -> String {
    let wait_secs = decision.cooldown.as_secs_f64().ceil().max(1.0) as u64;
    let label = if reason.starts_with("503") {
        "HTTP 503"
    } else if reason.starts_with("429") {
        "HTTP 429"
    } else {
        "throttle.htm"
    };
    let conn_note = decision
        .scaled
        .map(|(_, next)| format!(" · {next} conns"))
        .unwrap_or_default();
    format!("{label} — retrying in {wait_secs}s{conn_note}")
}

fn log_throttle_decision(
    ctx: &FetchGateCtx<'_>,
    host: &str,
    reason: &str,
    rate_limited: bool,
    decision: &ThrottleDecision,
) {
    if decision.debounced {
        return;
    }
    let scale_note = decision
        .scaled
        .map(|(old, next)| format!(" and scaling {host} connections {old} -> {next}"))
        .unwrap_or_default();
    if rate_limited {
        let detail = format_throttle_ui_detail(reason, decision);
        let reason_label = if reason.starts_with("429") {
            "HTTP 429"
        } else if reason.starts_with("503") {
            "HTTP 503"
        } else {
            reason
        };
        ctx.logger.warn(format!(
            "[dash:{}] {reason_label} on {host}; pausing {:.1}s{scale_note}",
            ctx.task_id,
            decision.cooldown.as_secs_f64()
        ));
        let percent = ctx
            .runtime_tasks
            .lock()
            .ok()
            .and_then(|map| map.get(&ctx.task_id).map(|t| t.progress))
            .unwrap_or(0);
        AppState::update_task_progress(ctx.active_tasks, ctx.task_id, percent, &detail);
        emit_download_event(
            ctx.app,
            ctx.runtime_tasks,
            DownloadEvent::Progress {
                id: ctx.task_id,
                percent,
                detail,
            },
        );
    } else if !scale_note.is_empty() {
        ctx.logger.info(format!(
            "[dash:{}] Segment issue ({reason});{scale_note}",
            ctx.task_id
        ));
    }
}

async fn fetch_bytes_with_retry(
    client: &HttpClient,
    url: &str,
    gate_ctx: FetchGateCtx<'_>,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<(Vec<u8>, bool), AppError> {
    let host = url_host_key(url);
    let mut rate_limit_attempts = 0;
    let mut other_attempts = 0;
    let mut had_throttle = false;
    loop {
        if *cancel_rx.borrow() {
            return Err(AppError::Aborted);
        }

        let slot = gate_ctx
            .gate
            .acquire(&host, gate_ctx.auto_mode, &mut cancel_rx)
            .await?;

        let resp = tokio::select!(
            _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
            res = client.get(url).send() => res,
        );

        match resp {
            Ok(resp) if resp.status().is_success() => {
                if is_throttle_url(resp.url().as_str()) {
                    let server_retry = parse_retry_after(resp.headers());
                    drop(resp);
                    drop(slot);
                    rate_limit_attempts += 1;
                    let total_attempts = rate_limit_attempts + other_attempts;
                    if rate_limit_attempts >= RATE_LIMIT_MAX_ATTEMPTS {
                        return Err(AppError::Process(format!(
                            "SharePoint throttled segment (throttle.htm) after {total_attempts} attempt(s)"
                        )));
                    }
                    had_throttle = true;
                    let decision = gate_ctx.gate.record_throttle_at(
                        &host,
                        Instant::now(),
                        gate_ctx.auto_mode,
                        true,
                        server_retry,
                        fallback_cooldown_jitter_ms(),
                    );
                    log_throttle_decision(&gate_ctx, &host, "throttle.htm", true, &decision);
                    continue;
                }
                let bytes = tokio::select!(
                    _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
                    body = resp.bytes() => body,
                )
                .map(|b| b.to_vec())
                .map_err(|e| AppError::Process(format!("Failed reading DASH segment: {e}")))?;
                return Ok((bytes, had_throttle));
            }
            Ok(resp) => {
                let status = resp.status();
                let rate_limited = is_throttle_status(status);
                let server_retry = parse_retry_after(resp.headers());
                drop(resp);
                drop(slot);

                let total_attempts = rate_limit_attempts + other_attempts + 1;
                if !is_retriable_status(status) {
                    return Err(AppError::Process(format!(
                        "DASH segment HTTP {status} after {total_attempts} attempt(s)"
                    )));
                }
                if rate_limited {
                    rate_limit_attempts += 1;
                    if rate_limit_attempts >= RATE_LIMIT_MAX_ATTEMPTS {
                        return Err(AppError::Process(format!(
                            "DASH segment HTTP {status} after {total_attempts} attempt(s)"
                        )));
                    }
                } else {
                    other_attempts += 1;
                    if other_attempts >= FRAGMENT_MAX_ATTEMPTS {
                        return Err(AppError::Process(format!(
                            "DASH segment HTTP {status} after {total_attempts} attempt(s)"
                        )));
                    }
                }

                had_throttle = true;
                let decision = gate_ctx.gate.record_throttle_at(
                    &host,
                    Instant::now(),
                    gate_ctx.auto_mode,
                    rate_limited,
                    server_retry,
                    fallback_cooldown_jitter_ms(),
                );
                log_throttle_decision(
                    &gate_ctx,
                    &host,
                    &status.to_string(),
                    rate_limited,
                    &decision,
                );
                if rate_limited {
                    continue;
                }
                let delay = retry_delay_ms(other_attempts, server_retry);
                tokio::select!(
                    _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
                    _ = tokio::time::sleep(delay) => {}
                );
            }
            Err(err) => {
                drop(slot);
                other_attempts += 1;
                let total_attempts = rate_limit_attempts + other_attempts;
                if other_attempts >= FRAGMENT_MAX_ATTEMPTS {
                    return Err(AppError::Process(format!(
                        "DASH segment network error after {total_attempts} attempt(s): {err}"
                    )));
                }
                had_throttle = true;
                let decision = gate_ctx.gate.record_throttle_at(
                    &host,
                    Instant::now(),
                    gate_ctx.auto_mode,
                    false,
                    None,
                    0,
                );
                log_throttle_decision(&gate_ctx, &host, &err.to_string(), false, &decision);
                let delay = retry_delay_ms(other_attempts, None);
                tokio::select!(
                    _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
                    _ = tokio::time::sleep(delay) => {}
                );
            }
        }
    }
}

struct SegmentFetchReq {
    client: HttpClient,
    track_idx: usize,
    seg_idx: usize,
    url: String,
    cancel_rx: tokio::sync::watch::Receiver<bool>,
    gate: Arc<DashHostGate>,
    logger: crate::logging::AppLogger,
    app: AppHandle,
    active_tasks: Arc<std::sync::Mutex<HashMap<u64, crate::state::ActiveTaskSnapshot>>>,
    runtime_tasks: Arc<std::sync::Mutex<HashMap<u64, crate::state::RuntimeTaskSnapshot>>>,
    task_id: u64,
    auto_mode: bool,
}

async fn fetch_segment_task(
    req: SegmentFetchReq,
) -> Result<(usize, usize, String, Vec<u8>, bool), AppError> {
    let host = url_host_key(&req.url);
    let (data, throttled) = fetch_bytes_with_retry(
        &req.client,
        &req.url,
        FetchGateCtx {
            gate: &req.gate,
            logger: &req.logger,
            app: &req.app,
            active_tasks: &req.active_tasks,
            runtime_tasks: &req.runtime_tasks,
            task_id: req.task_id,
            auto_mode: req.auto_mode,
        },
        req.cancel_rx,
    )
    .await?;
    Ok((req.track_idx, req.seg_idx, host, data, throttled))
}

async fn download_parallel_tracks(
    ctx: &DashRunCtx<'_>,
    client: &HttpClient,
    tracks: &[ResolvedTrack],
    configured_n: u8,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<(Vec<PathBuf>, u64), AppError> {
    let gate = Arc::clone(&ctx.state.dash_host_gate);
    let auto_mode = configured_n == 0;
    let primary_host = tracks
        .first()
        .and_then(|t| t.segments.first().or(t.init_url.as_ref()))
        .map(|u| url_host_key(u))
        .unwrap_or_else(|| "default".to_string());

    let mut track_paths = Vec::with_capacity(tracks.len());
    let mut writers = Vec::with_capacity(tracks.len());
    let mut next_write = vec![0usize; tracks.len()];
    let mut pending: Vec<BTreeMap<usize, Vec<u8>>> = vec![BTreeMap::new(); tracks.len()];

    let total_units: usize = tracks
        .iter()
        .map(|t| usize::from(t.init_url.is_some()) + t.segments.len())
        .sum();
    let mut done_units: usize = 0;
    let mut total_bytes: u64 = 0;
    let started_at = Instant::now();
    let mut last_ui_emit = Instant::now() - Duration::from_secs(1);
    let mut last_log_emit = Instant::now() - Duration::from_secs(5);
    let mut last_ui_pct: Option<u8> = None;

    for (idx, track) in tracks.iter().enumerate() {
        let suffix = match track.kind {
            TrackKind::Video => format!("{}dash_video_{idx}.mp4", ctx.task_prefix),
            TrackKind::Audio => format!("{}dash_audio_{idx}.m4a", ctx.task_prefix),
        };
        let path = ctx.tmp_dir.join(suffix);
        let file = tokio::fs::File::create(&path).await?;
        writers.push(BufWriter::with_capacity(256 * 1024, file));
        track_paths.push(path);
    }

    let mut init_futs = FuturesUnordered::new();
    for (idx, track) in tracks.iter().enumerate() {
        if let Some(ref init_url) = track.init_url {
            let client_c = client.clone();
            let url_c = init_url.clone();
            let cancel_c = cancel_rx.clone();
            let gate_c = Arc::clone(&gate);
            let logger_c = ctx.state.logger.clone();
            let app_c = ctx.app.clone();
            let active_tasks_c = Arc::clone(&ctx.state.active_tasks);
            let runtime_tasks_c = Arc::clone(&ctx.state.runtime_tasks);
            let task_id = ctx.task_id;
            init_futs.push(async move {
                let (data, _) = fetch_bytes_with_retry(
                    &client_c,
                    &url_c,
                    FetchGateCtx {
                        gate: &gate_c,
                        logger: &logger_c,
                        app: &app_c,
                        active_tasks: &active_tasks_c,
                        runtime_tasks: &runtime_tasks_c,
                        task_id,
                        auto_mode,
                    },
                    cancel_c,
                )
                .await?;
                Ok::<(usize, Vec<u8>), AppError>((idx, data))
            });
        }
    }
    while let Some(res) = tokio::select! {
        _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
        item = init_futs.next() => item,
    } {
        let (idx, data) = res?;
        total_bytes = total_bytes.saturating_add(data.len() as u64);
        done_units += 1;
        writers[idx].write_all(&data).await?;
    }

    // Build interleaved segment queue so video + audio stream evenly under one global budget.
    let max_segs = tracks.iter().map(|t| t.segments.len()).max().unwrap_or(0);
    let mut queue: VecDeque<(usize, usize, String)> = VecDeque::new();
    for seg_idx in 0..max_segs {
        for (track_idx, track) in tracks.iter().enumerate() {
            if let Some(url) = track.segments.get(seg_idx) {
                queue.push_back((track_idx, seg_idx, url.clone()));
            }
        }
    }

    let mut seg_futs = FuturesUnordered::new();
    let mut deferred: VecDeque<(usize, usize, String)> = VecDeque::new();

    loop {
        let cur_limit = gate.host_limit(&primary_host, configured_n);
        let max_ahead = cur_limit.saturating_mul(3).max(6);

        while seg_futs.len() < cur_limit {
            let next_job = if let Some(front) = deferred.front()
                && front.1.saturating_sub(next_write[front.0]) < max_ahead
            {
                deferred.pop_front()
            } else {
                queue.pop_front()
            };
            let Some((track_idx, seg_idx, url)) = next_job else {
                break;
            };
            if seg_idx.saturating_sub(next_write[track_idx]) >= max_ahead {
                deferred.push_back((track_idx, seg_idx, url));
                if deferred.len() > tracks.len() * cur_limit && queue.is_empty() {
                    break;
                }
                continue;
            }
            seg_futs.push(fetch_segment_task(SegmentFetchReq {
                client: client.clone(),
                track_idx,
                seg_idx,
                url,
                cancel_rx: cancel_rx.clone(),
                gate: Arc::clone(&gate),
                logger: ctx.state.logger.clone(),
                app: ctx.app.clone(),
                active_tasks: Arc::clone(&ctx.state.active_tasks),
                runtime_tasks: Arc::clone(&ctx.state.runtime_tasks),
                task_id: ctx.task_id,
                auto_mode,
            }));
        }

        if seg_futs.is_empty() {
            if deferred.is_empty() && queue.is_empty() {
                break;
            }
            if let Some((track_idx, seg_idx, url)) = deferred.pop_front() {
                seg_futs.push(fetch_segment_task(SegmentFetchReq {
                    client: client.clone(),
                    track_idx,
                    seg_idx,
                    url,
                    cancel_rx: cancel_rx.clone(),
                    gate: Arc::clone(&gate),
                    logger: ctx.state.logger.clone(),
                    app: ctx.app.clone(),
                    active_tasks: Arc::clone(&ctx.state.active_tasks),
                    runtime_tasks: Arc::clone(&ctx.state.runtime_tasks),
                    task_id: ctx.task_id,
                    auto_mode,
                }));
            }
        }

        let Some(res) = tokio::select!(
            _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
            item = seg_futs.next() => item,
        ) else {
            break;
        };

        let (track_idx, seg_idx, host, data, throttled) = res?;
        if let Some((old, next)) =
            gate.record_success_at(&host, Instant::now(), auto_mode, throttled)
        {
            ctx.state.logger.info(format!(
                "[dash:{}] Stream stable on {host}; scaling connections {old} -> {next}",
                ctx.task_id
            ));
        }
        total_bytes = total_bytes.saturating_add(data.len() as u64);
        done_units += 1;
        pending[track_idx].insert(seg_idx, data);

        while let Some(ready) = pending[track_idx].remove(&next_write[track_idx]) {
            writers[track_idx].write_all(&ready).await?;
            next_write[track_idx] += 1;
        }

        let elapsed = started_at.elapsed().as_secs_f64();
        let pct = (done_units * 96)
            .checked_div(total_units)
            .unwrap_or(0)
            .min(96) as u8;
        let speed = if elapsed > 0.25 {
            total_bytes as f64 / elapsed
        } else {
            0.0
        };
        let est_total = if done_units > 0 {
            (total_bytes as f64 / done_units as f64) * total_units as f64
        } else {
            total_bytes as f64
        };
        let downloaded_text = format_bytes(total_bytes as f64);
        let speed_text = (speed > 0.0).then(|| format!("{}/s", format_bytes(speed)));
        let eta_text = if speed > 0.0 && total_units > done_units {
            let rem_bytes = (est_total - total_bytes as f64).max(0.0);
            format_remaining(rem_bytes / speed)
        } else {
            None
        };
        let detail = format_progress_detail(
            None,
            Some(&downloaded_text),
            speed_text.as_deref(),
            eta_text.as_deref(),
        );
        let est_size_text = format!("{downloaded_text} / ~{}", format_bytes(est_total));
        let log_detail = format_progress_detail(
            None,
            Some(&est_size_text),
            speed_text.as_deref(),
            eta_text.as_deref(),
        );

        let now = Instant::now();
        // Do not overwrite the active rate-limit UI countdown with in-flight segment completions.
        let in_cooldown = gate.remaining_cooldown(&host, now).is_some()
            || gate.remaining_cooldown(&primary_host, now).is_some();
        if !in_cooldown
            && (last_ui_pct != Some(pct)
                || now.duration_since(last_ui_emit) >= Duration::from_millis(200))
        {
            last_ui_emit = now;
            last_ui_pct = Some(pct);
            AppState::update_task_progress(&ctx.state.active_tasks, ctx.task_id, pct, &detail);
            emit_download_event(
                ctx.app,
                &ctx.state.runtime_tasks,
                DownloadEvent::Progress {
                    id: ctx.task_id,
                    percent: pct,
                    detail,
                },
            );
        }
        if now.duration_since(last_log_emit) >= Duration::from_secs(2) {
            last_log_emit = now;
            ctx.state.logger.info(format!(
                "[dash:{}] {done_units}/{total_units} segs · {log_detail}",
                ctx.task_id
            ));
        }
    }

    for mut w in writers {
        w.flush().await?;
    }

    Ok((track_paths, total_bytes))
}

fn build_local_mux_args(inputs: &[PathBuf], out_file: &str, format: OutputFormat) -> Vec<String> {
    let mut args = vec!["-y".to_string()];
    for input in inputs {
        args.push("-i".to_string());
        args.push(input.to_string_lossy().into_owned());
    }
    match format {
        OutputFormat::Webm => {
            args.extend([
                "-c:v".to_string(),
                "libvpx-vp9".to_string(),
                "-deadline".to_string(),
                "realtime".to_string(),
                "-cpu-used".to_string(),
                "5".to_string(),
                "-row-mt".to_string(),
                "1".to_string(),
                "-tile-columns".to_string(),
                "2".to_string(),
                "-threads".to_string(),
                "0".to_string(),
                "-crf".to_string(),
                "30".to_string(),
                "-b:v".to_string(),
                "0".to_string(),
                "-c:a".to_string(),
                "libopus".to_string(),
            ]);
        }
        OutputFormat::M4a => {
            args.extend(["-vn".to_string(), "-c:a".to_string(), "copy".to_string()]);
        }
        OutputFormat::Mp3 => {
            args.extend([
                "-vn".to_string(),
                "-c:a".to_string(),
                "libmp3lame".to_string(),
                "-q:a".to_string(),
                "2".to_string(),
            ]);
        }
        OutputFormat::Mp4 => {
            args.extend([
                "-c".to_string(),
                "copy".to_string(),
                "-movflags".to_string(),
                "+faststart".to_string(),
            ]);
        }
        OutputFormat::Mkv
        | OutputFormat::Mov
        | OutputFormat::Avi
        | OutputFormat::Flv
        | OutputFormat::Pdf
        | OutputFormat::Vtt
        | OutputFormat::Srt
        | OutputFormat::Txt
        | OutputFormat::Json => {
            args.extend(["-c".to_string(), "copy".to_string()]);
        }
    }
    args.push(out_file.to_string());
    args
}

async fn run_local_ffmpeg_mux(
    ffmpeg_bin: &str,
    inputs: &[PathBuf],
    tmp_out: &Path,
    format: OutputFormat,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<(), AppError> {
    let tmp_out_str = tmp_out.to_string_lossy().into_owned();
    let args = build_local_mux_args(inputs, &tmp_out_str, format);
    let mut child = crate::tokio_command(ffmpeg_bin)
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AppError::Process(format!("Failed to launch FFmpeg for muxing: {e}")))?;

    let stderr = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut lines = Vec::new();
        if let Some(err) = stderr {
            let mut reader = tokio::io::BufReader::new(err);
            let mut buf = Vec::with_capacity(512);
            while let Ok(Some(line)) = next_cr_or_lf_line(&mut reader, &mut buf).await {
                if !line.trim().is_empty() {
                    lines.push(line);
                }
            }
        }
        lines
    });

    let status = tokio::select! {
        res = child.wait() => res.map_err(AppError::Io)?,
        _ = wait_for_cancel(&mut cancel_rx) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(AppError::Aborted);
        }
    };
    let stderr_lines = stderr_task.await.unwrap_or_default();
    if !status.success() {
        let tail = stderr_lines
            .into_iter()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(AppError::Process(if tail.is_empty() {
            format!(
                "FFmpeg mux failed with exit code {}",
                status.code().unwrap_or(-1)
            )
        } else {
            format!("FFmpeg mux failed: {tail}")
        }));
    }
    Ok(())
}

async fn run_crate_fallback(
    ctx: &DashRunCtx<'_>,
    client: HttpClient,
    settings: &AppSettings,
    target: &DownloadTarget<'_>,
    tmp_out: &Path,
    ffmpeg_bin: &str,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<(), AppError> {
    let bridge = Arc::new(CrateProgressBridge {
        task_id: ctx.task_id,
        app: ctx.app.clone(),
        tasks_out: Arc::clone(&ctx.state.active_tasks),
        rt_out: Arc::clone(&ctx.state.runtime_tasks),
        last_pct: std::sync::Mutex::new(None),
    });

    let needs_post_transcode = matches!(target.format, OutputFormat::Webm | OutputFormat::Mp3);
    let stage_path = if needs_post_transcode {
        let ext = if target.format.is_audio() {
            "m4a"
        } else {
            "mp4"
        };
        tmp_out.with_extension(format!("stage.{ext}"))
    } else {
        tmp_out.to_path_buf()
    };

    let mut ddl = DashDownloader::new(target.media_url)
        .with_http_client(client)
        .with_ffmpeg(ffmpeg_bin)
        .with_muxer_preference(target.format.extension(), "ffmpeg")
        .without_content_type_checks()
        .conformity_checks(false)
        .record_metainformation(false)
        .fragment_retry_count(8)
        .max_error_count(15)
        .verbosity(0)
        .add_progress_observer(bridge);

    if target.format.is_audio() {
        ddl = ddl.audio_only();
    } else if let Some(max_h) = settings.max_quality.max_height() {
        ddl = ddl.prefer_video_height(u64::from(max_h));
    } else {
        ddl = ddl.best_quality();
    }

    tokio::select! {
        _ = wait_for_cancel(&mut cancel_rx) => return Err(AppError::Aborted),
        res = ddl.download_to(&stage_path) => {
            res.map_err(|e| AppError::Process(format!("dash-mpd failed: {e}")))?;
        }
    }

    if needs_post_transcode {
        let stage_inputs = vec![stage_path.clone()];
        run_local_ffmpeg_mux(ffmpeg_bin, &stage_inputs, tmp_out, target.format, cancel_rx).await?;
    }

    Ok(())
}

use crate::download::wait_for_cancel;

pub async fn run_dash_download(
    state: &AppState,
    settings: &AppSettings,
    target: &DownloadTarget<'_>,
    app: &AppHandle,
) -> Result<(), AppError> {
    let task_id = target.task_id;
    if state.is_task_canceled(task_id) {
        return Err(AppError::Aborted);
    }

    let aborted = Arc::new(AtomicBool::new(false));
    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel::<()>();
    let (watch_tx, watch_rx) = tokio::sync::watch::channel(false);

    if let Ok(mut map) = state.active_downloads.lock() {
        map.insert(
            task_id,
            ActiveDownloadHandle::new(None, Arc::clone(&aborted), Some(cancel_tx)),
        );
    }
    let _guard = ActiveTaskHandleGuard { state, task_id };

    let cancel_bridge = tokio::spawn(async move {
        if cancel_rx.await.is_ok() {
            let _ = watch_tx.send(true);
        }
    });
    if state.is_task_canceled(task_id) {
        cancel_bridge.abort();
        return Err(AppError::Aborted);
    }

    let out_path = Path::new(target.out_file);
    let out_dir = out_path.parent().unwrap_or_else(|| Path::new("."));
    let filename = out_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| AppError::Process("Invalid output filename".to_string()))?;
    let (tmp_dir, is_managed_default) = resolve_temp_dir(out_dir, &settings.ytdlp_tmp_out);
    std::fs::create_dir_all(&tmp_dir)?;
    let task_prefix = task_temp_prefix(task_id);
    remove_task_temp_files(&tmp_dir, &task_prefix);
    let tmp_out = tmp_dir.join(format!("{task_prefix}{filename}"));

    let ffmpeg_bin = crate::resolve_tool_binary(&settings.ffmpeg_path, "ffmpeg");
    let auto_mode = settings.ytdlp_n == 0;
    let host_key = url_host_key(target.media_url);
    let current_n = state.dash_host_gate.host_limit(&host_key, settings.ytdlp_n);
    let n_label = if auto_mode {
        format!("auto({current_n})")
    } else {
        current_n.to_string()
    };

    state.logger.info(format!(
        "[dash:{task_id}] Starting Native HTTP/2 download (ipv4={} N={n_label} clean={}) into {}",
        settings.force_ipv4, settings.clean_manifest, target.out_file
    ));

    let client = build_http_client(settings.force_ipv4)?;
    let (final_manifest_url, mpd_xml) = match fetch_manifest_with_retry(
        &client,
        target.media_url,
        FetchGateCtx {
            gate: &state.dash_host_gate,
            logger: &state.logger,
            app,
            active_tasks: &state.active_tasks,
            runtime_tasks: &state.runtime_tasks,
            task_id,
            auto_mode,
        },
        watch_rx.clone(),
    )
    .await
    {
        Ok(res) => res,
        Err(e) => {
            cancel_bridge.abort();
            remove_task_temp_files(&tmp_dir, &task_prefix);
            cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
            return Err(e);
        }
    };

    let outcome = match resolve_parallel_plan(
        &mpd_xml,
        &final_manifest_url,
        target.format,
        settings.max_quality,
    ) {
        Ok(o) => o,
        Err(e) => {
            cancel_bridge.abort();
            remove_task_temp_files(&tmp_dir, &task_prefix);
            cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
            return Err(e);
        }
    };

    let ctx = DashRunCtx {
        state,
        app,
        tmp_dir: &tmp_dir,
        task_prefix: &task_prefix,
        task_id,
    };

    let dl_result: Result<(), AppError> = match outcome {
        PlanOutcome::Parallel(tracks) => {
            let total_segs: usize = tracks.iter().map(|t| t.segments.len()).sum();
            let unique_hosts: HashSet<String> = tracks
                .iter()
                .filter_map(|t| t.segments.first())
                .filter_map(|u| Url::parse(u).ok())
                .filter_map(|u| u.host_str().map(ToString::to_string))
                .collect();
            state.logger.info(format!(
                "[dash:{task_id}] Parsed {} track(s), {} segments across {:?}",
                tracks.len(),
                total_segs,
                unique_hosts
            ));

            match download_parallel_tracks(
                &ctx,
                &client,
                &tracks,
                settings.ytdlp_n,
                watch_rx.clone(),
            )
            .await
            {
                Ok((track_paths, _bytes)) => {
                    let phase_detail = match target.format {
                        OutputFormat::Webm => "Converting to webm",
                        OutputFormat::Mp3 => "Extracting audio",
                        _ => "Merging streams",
                    };
                    AppState::update_task_progress(&state.active_tasks, task_id, 98, phase_detail);
                    emit_download_event(
                        app,
                        &state.runtime_tasks,
                        DownloadEvent::Progress {
                            id: task_id,
                            percent: 98,
                            detail: phase_detail.to_string(),
                        },
                    );
                    run_local_ffmpeg_mux(
                        &ffmpeg_bin,
                        &track_paths,
                        &tmp_out,
                        target.format,
                        watch_rx,
                    )
                    .await
                }
                Err(e) => Err(e),
            }
        }
        PlanOutcome::FallbackToCrate(reason) => {
            state.logger.info(format!(
                "[dash:{task_id}] Using dash-mpd::DashDownloader ({reason})"
            ));
            run_crate_fallback(
                &ctx,
                client,
                settings,
                target,
                &tmp_out,
                &ffmpeg_bin,
                watch_rx,
            )
            .await
        }
    };

    cancel_bridge.abort();
    let keep_on_fail = !aborted.load(Ordering::SeqCst)
        && !matches!(dl_result, Err(AppError::Aborted))
        && settings.keep_ytdlp_tmp_on_fail;

    match dl_result {
        Ok(()) => {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            move_file_with_fallback(&tmp_out, out_path)?;
            remove_task_temp_files(&tmp_dir, &task_prefix);
            cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
            state
                .logger
                .info(format!("[dash:{task_id}] Completed: {}", target.out_file));
            Ok(())
        }
        Err(e) => {
            if !keep_on_fail {
                remove_task_temp_files(&tmp_dir, &task_prefix);
                cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_segment_template_should_substitute_all_dash_tokens() {
        let out = expand_segment_template(
            "seg_$RepresentationID$_$Bandwidth$_$Number%05d$_$Time$_$$.m4s",
            "v1080p",
            725579,
            42,
            90000,
        );
        assert_eq!(out, "seg_v1080p_725579_00042_90000_$.m4s");
    }

    #[test]
    fn resolve_parallel_plan_should_resolve_sharepoint_timeline_and_quality_cap() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD type="static" mediaPresentationDuration="PT10S" xmlns="urn:mpeg:dash:schema:mpd:2011">
  <BaseURL>https://contoso.sharepoint.com/_api_cached/v2.1/drives/d/items/i/cdnmedia/</BaseURL>
  <Period>
    <AdaptationSet contentType="video" mimeType="video/mp4">
      <Representation id="v720p" width="1280" height="720" bandwidth="400000" codecs="avc1.4d401f">
        <SegmentTemplate initialization="init_$RepresentationID$.mp4" media="seg_$RepresentationID$_$Time$.mp4" startNumber="1">
          <SegmentTimeline>
            <S t="0" d="5000" r="1"/>
          </SegmentTimeline>
        </SegmentTemplate>
      </Representation>
      <Representation id="v1080p" width="1920" height="1080" bandwidth="800000" codecs="avc1.640028">
        <SegmentTemplate initialization="init_$RepresentationID$.mp4" media="seg_$RepresentationID$_$Time$.mp4" startNumber="1">
          <SegmentTimeline>
            <S t="0" d="5000" r="1"/>
          </SegmentTimeline>
        </SegmentTemplate>
      </Representation>
    </AdaptationSet>
    <AdaptationSet contentType="audio" mimeType="audio/mp4">
      <Representation id="audhigh" bandwidth="128000" codecs="mp4a.40.2">
        <SegmentTemplate initialization="init_$RepresentationID$.m4a" media="seg_$RepresentationID$_$Time$.m4a" startNumber="1">
          <SegmentTimeline>
            <S t="0" d="5000" r="1"/>
          </SegmentTimeline>
        </SegmentTemplate>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
        let manifest_url = Url::parse(
            "https://germanywestcentral1-mediap.svc.ms/transform/videomanifest?format=dash",
        )
        .unwrap();
        let outcome =
            resolve_parallel_plan(xml, &manifest_url, OutputFormat::Mp4, MaxQuality::P720).unwrap();
        let PlanOutcome::Parallel(tracks) = outcome else {
            panic!("expected parallel plan");
        };
        assert_eq!(tracks.len(), 2);
        assert_eq!(
            tracks[0].init_url.as_deref(),
            Some(
                "https://contoso.sharepoint.com/_api_cached/v2.1/drives/d/items/i/cdnmedia/init_v720p.mp4"
            )
        );
        assert_eq!(
            tracks[0].segments,
            vec![
                "https://contoso.sharepoint.com/_api_cached/v2.1/drives/d/items/i/cdnmedia/seg_v720p_0.mp4",
                "https://contoso.sharepoint.com/_api_cached/v2.1/drives/d/items/i/cdnmedia/seg_v720p_5000.mp4",
            ]
        );
        assert_eq!(
            tracks[1].segments,
            vec![
                "https://contoso.sharepoint.com/_api_cached/v2.1/drives/d/items/i/cdnmedia/seg_audhigh_0.m4a",
                "https://contoso.sharepoint.com/_api_cached/v2.1/drives/d/items/i/cdnmedia/seg_audhigh_5000.m4a",
            ]
        );

        let audio_only =
            resolve_parallel_plan(xml, &manifest_url, OutputFormat::M4a, MaxQuality::Best).unwrap();
        let PlanOutcome::Parallel(a_tracks) = audio_only else {
            panic!("expected parallel audio plan");
        };
        assert_eq!(a_tracks.len(), 1);
        assert_eq!(a_tracks[0].kind, TrackKind::Audio);
    }

    #[test]
    fn resolve_parallel_plan_should_reject_hard_drm_and_fallback_on_dynamic_mpd() {
        let drm_xml = r#"<?xml version="1.0"?>
<MPD type="static"><Period><AdaptationSet contentType="video">
  <ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/>
  <Representation id="v1" height="1080" bandwidth="500000"><BaseURL>v.mp4</BaseURL></Representation>
</AdaptationSet></Period></MPD>"#;
        let url = Url::parse("https://media.svc.ms/transform/videomanifest").unwrap();
        let err =
            resolve_parallel_plan(drm_xml, &url, OutputFormat::Mp4, MaxQuality::Best).unwrap_err();
        assert!(err.to_string().contains("DRM"));

        let dynamic_xml = r#"<?xml version="1.0"?>
<MPD type="dynamic"><Period><AdaptationSet contentType="video">
  <Representation id="v1" height="1080" bandwidth="500000"><BaseURL>v.mp4</BaseURL></Representation>
</AdaptationSet></Period></MPD>"#;
        assert_eq!(
            resolve_parallel_plan(dynamic_xml, &url, OutputFormat::Mp4, MaxQuality::Best).unwrap(),
            PlanOutcome::FallbackToCrate("dynamic MPD")
        );
    }

    #[test]
    fn build_local_mux_args_should_handle_mp4_webm_and_audio_formats() {
        let inputs = vec![PathBuf::from("/tmp/v.mp4"), PathBuf::from("/tmp/a.m4a")];
        let mp4 = build_local_mux_args(&inputs, "/tmp/out.mp4", OutputFormat::Mp4);
        assert!(mp4.windows(2).any(|w| w == ["-movflags", "+faststart"]));
        assert!(mp4.windows(2).any(|w| w == ["-c", "copy"]));

        let webm = build_local_mux_args(&inputs, "/tmp/out.webm", OutputFormat::Webm);
        assert!(webm.windows(2).any(|w| w == ["-c:v", "libvpx-vp9"]));

        let a_in = vec![PathBuf::from("/tmp/a.m4a")];
        let mp3 = build_local_mux_args(&a_in, "/tmp/out.mp3", OutputFormat::Mp3);
        assert!(mp3.contains(&"-vn".to_string()));
        assert!(mp3.windows(2).any(|w| w == ["-c:a", "libmp3lame"]));
    }

    #[test]
    fn dash_host_gate_should_coordinate_host_limits_and_cooldowns() {
        let gate = DashHostGate::default();
        let host = "cdn.sharepoint.test";
        assert_eq!(gate.host_limit(host, 8), 8);
        assert_eq!(gate.host_limit(host, 0), 16);

        let t0 = Instant::now();
        let d1 = gate.record_throttle_at(host, t0, true, true, None, 0);
        assert!(!d1.debounced);
        assert_eq!(d1.scaled, Some((16, 8)));
        assert_eq!(d1.cooldown, Duration::from_secs(3));
        assert_eq!(gate.host_limit(host, 0), 8);

        let d2 =
            gate.record_throttle_at(host, t0 + Duration::from_millis(200), true, true, None, 0);
        assert!(d2.debounced);
        assert_eq!(d2.scaled, None);
        assert_eq!(gate.host_limit(host, 0), 8);

        let t1 = t0 + Duration::from_secs(4);
        let d3 = gate.record_throttle_at(host, t1, true, true, None, 0);
        assert!(!d3.debounced);
        assert_eq!(d3.scaled, Some((8, 4)));
        assert_eq!(d3.cooldown, Duration::from_secs(6));
        assert_eq!(gate.host_limit(host, 0), 4);

        let after_cooldown = t1 + Duration::from_secs(7);
        for _ in 0..23 {
            assert_eq!(
                gate.record_success_at(host, after_cooldown, true, false),
                None
            );
        }
        assert_eq!(
            gate.record_success_at(host, after_cooldown, true, false),
            Some((4, 6))
        );

        let t2 = after_cooldown + Duration::from_secs(5);
        let d4 = gate.record_throttle_at(host, t2, true, true, None, 0);
        assert!(!d4.debounced);
        assert_eq!(d4.scaled, Some((6, 3)));
        assert_eq!(d4.cooldown, Duration::from_secs(3));
    }

    #[test]
    fn fixed_mode_should_still_back_off_on_rate_limits() {
        let gate = DashHostGate::default();
        let host = "fixed.sharepoint.test";
        let t0 = Instant::now();

        assert_eq!(gate.host_limit(host, 16), 16);
        let d1 = gate.record_throttle_at(host, t0, false, true, None, 0);
        assert_eq!(d1.scaled, Some((16, 8)));
        assert_eq!(gate.host_limit(host, 16), 8);
        assert_eq!(gate.host_limit(host, 4), 4);
    }

    #[test]
    fn dash_host_gate_should_probe_above_learned_ceiling_after_sustained_stability() {
        let gate = DashHostGate::default();
        let host = "recover.sharepoint.test";
        let t0 = Instant::now();

        // Throttle twice: 16 -> 8 (ceiling 14), then 8 -> 4 (ceiling 6).
        gate.record_throttle_at(host, t0, true, true, None, 0);
        let t1 = t0 + Duration::from_secs(4);
        let d2 = gate.record_throttle_at(host, t1, true, true, None, 0);
        assert_eq!(d2.scaled, Some((8, 4)));

        // Fast recovery back to learned_ceiling (4 -> 6) after RECOVERY_COOLDOWN + RECOVERY_STREAK.
        let t_recover = t1 + Duration::from_secs(5);
        for _ in 0..23 {
            assert_eq!(gate.record_success_at(host, t_recover, true, false), None);
        }
        assert_eq!(
            gate.record_success_at(host, t_recover, true, false),
            Some((4, 6))
        );

        // Should NOT probe past ceiling before PROBE_COOLDOWN.
        for _ in 0..48 {
            assert_eq!(gate.record_success_at(host, t_recover, true, false), None);
        }

        // After PROBE_COOLDOWN + PROBE_STREAK, gently probes upward (6 -> 7).
        let t_probe = t1 + Duration::from_secs(21);
        for _ in 0..47 {
            assert_eq!(gate.record_success_at(host, t_probe, true, false), None);
        }
        assert_eq!(
            gate.record_success_at(host, t_probe, true, false),
            Some((6, 7))
        );
    }

    #[test]
    fn throttle_streak_should_not_reset_on_first_success_after_cooldown() {
        let gate = DashHostGate::default();
        let host = "sticky.sharepoint.test";
        let t0 = Instant::now();
        let d1 = gate.record_throttle_at(host, t0, true, true, None, 0);
        assert_eq!(d1.cooldown, Duration::from_secs(3));

        // First success immediately after cooldown ends should not reset escalation.
        let after_cooldown = t0 + Duration::from_secs(4);
        assert_eq!(
            gate.record_success_at(host, after_cooldown, true, false),
            None
        );

        let d2 = gate.record_throttle_at(host, after_cooldown, true, true, None, 0);
        assert_eq!(d2.cooldown, Duration::from_secs(6));
    }

    #[test]
    fn format_throttle_ui_detail_should_match_reason_and_scale() {
        let d = ThrottleDecision {
            cooldown: Duration::from_millis(14_200),
            scaled: Some((16, 8)),
            debounced: false,
        };
        assert_eq!(
            super::format_throttle_ui_detail("429 Too Many Requests", &d),
            "HTTP 429 — retrying in 15s · 8 conns"
        );
        let d2 = ThrottleDecision {
            cooldown: Duration::from_secs(6),
            scaled: None,
            debounced: false,
        };
        assert_eq!(
            super::format_throttle_ui_detail("503 Service Unavailable", &d2),
            "HTTP 503 — retrying in 6s"
        );
        assert_eq!(
            super::format_throttle_ui_detail("throttle.htm", &d2),
            "throttle.htm — retrying in 6s"
        );
    }

    #[test]
    fn parse_retry_after_should_support_seconds_ms_and_http_dates() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::RETRY_AFTER, "7".parse().unwrap());
        assert_eq!(
            parse_retry_after_ms_with_now(&headers, 0),
            Some(Duration::from_secs(7))
        );

        headers.insert(reqwest::header::RETRY_AFTER, "120".parse().unwrap());
        assert_eq!(
            parse_retry_after_ms_with_now(&headers, 0),
            Some(Duration::from_secs(120))
        );

        headers.insert(reqwest::header::RETRY_AFTER, "300".parse().unwrap());
        assert_eq!(
            parse_retry_after_ms_with_now(&headers, 0),
            Some(Duration::from_secs(180))
        );

        headers.insert("x-ms-retry-after-ms", "4500".parse().unwrap());
        assert_eq!(
            parse_retry_after_ms_with_now(&headers, 0),
            Some(Duration::from_millis(4500))
        );

        let mut date_headers = reqwest::header::HeaderMap::new();
        let now_ms = chrono::DateTime::parse_from_rfc2822("Wed, 16 Dec 2026 10:00:00 GMT")
            .unwrap()
            .timestamp_millis();
        date_headers.insert(
            reqwest::header::RETRY_AFTER,
            "Wed, 16 Dec 2026 10:00:12 GMT".parse().unwrap(),
        );
        assert_eq!(
            parse_retry_after_ms_with_now(&date_headers, now_ms),
            Some(Duration::from_secs(12))
        );
    }

    #[tokio::test]
    async fn dash_host_gate_should_enforce_shared_slots_and_cooldown() {
        let gate = Arc::new(DashHostGate::default());
        let host = "shared.cdn.test";
        let (_tx, mut rx) = tokio::sync::watch::channel(false);

        gate.record_throttle_at(
            host,
            Instant::now(),
            true,
            true,
            Some(Duration::from_secs(2)),
            0,
        );
        // Set small cooldown on entry directly for fast test verification.
        {
            let entry = gate.entry(host);
            let mut st = entry.state.lock().unwrap();
            st.cooldown_until = Some(Instant::now() + Duration::from_millis(60));
            st.auto_limit = 1;
        }

        let start = Instant::now();
        let g1 = gate.acquire(host, true, &mut rx).await.unwrap();
        assert!(start.elapsed() >= Duration::from_millis(45));

        let gate2 = Arc::clone(&gate);
        let mut rx2 = rx.clone();
        let waiter = tokio::spawn(async move { gate2.acquire(host, true, &mut rx2).await });
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert!(!waiter.is_finished());
        drop(g1);
        let g2 = waiter.await.unwrap().unwrap();
        drop(g2);
    }
}
