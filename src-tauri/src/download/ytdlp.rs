use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use regex::Regex;
use tauri::AppHandle;
use tokio::io::BufReader;
use tokio::time::Instant;

use crate::download::{
    DownloadEvent, DownloadTarget, cleanup_empty_managed_tmp, emit_download_event,
    format_progress_detail, move_file_with_fallback, next_cr_or_lf_line, remove_task_temp_files,
    resolve_temp_dir, task_temp_prefix,
};
pub(crate) use crate::download::{format_bytes, format_remaining};
use crate::error::AppError;
use crate::sharepoint::AuthCookies;
use crate::state::{ActiveDownloadHandle, AppSettings, AppState, OutputFormat, SubtitleMode};

static YTDLP_PCT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s(\d+(?:\.\d+)?)%\s.*").expect("static regex is valid"));

fn detect_ytdlp_throttle_reason(line: &str) -> Option<&'static str> {
    let lower = line.to_ascii_lowercase();
    if lower.contains("http error 429") || lower.contains("429: too many requests") {
        Some("HTTP 429")
    } else if lower.contains("http error 503") || lower.contains("503: service unavailable") {
        Some("HTTP 503")
    } else if lower.contains("throttle.htm") {
        Some("throttle.htm")
    } else {
        None
    }
}

fn parse_ytdlp_sleep_secs(line: &str) -> Option<u64> {
    let trimmed = line.trim();
    let without_tag = trimmed
        .strip_prefix('[')
        .and_then(|s| s.split_once(']'))
        .map(|(_, rest)| rest.trim_start())
        .unwrap_or(trimmed);
    let rest = without_tag.strip_prefix("Sleeping ")?;
    let num = rest.split_whitespace().next()?;
    let secs = num.parse::<f64>().ok()?;
    if !secs.is_finite() || secs <= 0.0 {
        return None;
    }
    Some((secs.ceil() as u64).min(3600))
}

#[derive(Default)]
struct ThrottleUiState {
    pending_reason: Option<&'static str>,
    ui_until: Option<Instant>,
    last_ui_pct: u8,
}

fn handle_ytdlp_throttle_line(
    throttle: &Mutex<ThrottleUiState>,
    logger: &crate::logging::AppLogger,
    app: &AppHandle,
    tasks: &Mutex<std::collections::HashMap<u64, crate::state::ActiveTaskSnapshot>>,
    rt: &Mutex<std::collections::HashMap<u64, crate::state::RuntimeTaskSnapshot>>,
    task_id: u64,
    line: &str,
) -> bool {
    if let Some(reason) = detect_ytdlp_throttle_reason(line) {
        logger.warn(format!("[yt-dlp:{task_id}] {line}"));
        if let Ok(mut st) = throttle.lock() {
            st.pending_reason = Some(reason);
        }
        return true;
    }
    if let Some(secs) = parse_ytdlp_sleep_secs(line) {
        let emitted = throttle.lock().ok().and_then(|mut st| {
            let reason = st.pending_reason.take()?;
            st.ui_until = Some(Instant::now() + Duration::from_secs(secs));
            Some((reason, st.last_ui_pct))
        });
        if let Some((reason, pct)) = emitted {
            let detail = format!("{reason} — retrying in {secs}s");
            AppState::update_task_progress(tasks, task_id, pct, &detail);
            emit_download_event(
                app,
                rt,
                DownloadEvent::Progress {
                    id: task_id,
                    percent: pct,
                    detail,
                },
            );
        }
        logger.info(format!("[yt-dlp:{task_id}] {line}"));
        return true;
    }
    false
}

pub fn parse_ytdlp_progress_line(line: &str) -> Option<(u8, String)> {
    if !line.contains("[download]") {
        return None;
    }
    let caps = YTDLP_PCT_RE.captures(line)?;
    let pct_str = caps.get(1)?.as_str();
    let pct = pct_str.parse::<f64>().ok()?.floor().clamp(0.0, 100.0) as u8;
    let detail = caps.get(0)?.as_str().trim().to_string();
    Some((pct, detail))
}

fn format_speed(bytes_per_sec: f64) -> Option<String> {
    if bytes_per_sec.is_finite() && bytes_per_sec > 0.0 {
        Some(format!("{}/s", format_bytes(bytes_per_sec)))
    } else {
        None
    }
}

fn clean_str_metric(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty()
        || matches!(
            s,
            "NA" | "N/A" | "None" | "Unknown" | "~" | "Unknown B/s" | "Unknown speed"
        )
    {
        return None;
    }
    Some(s.to_string())
}

fn parse_optional_f64(raw: &str) -> Option<f64> {
    raw.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

#[derive(Debug, Default)]
pub struct YtdlpProgressTracker {
    expected_streams: usize,
    stream_index: usize,
    max_pct: u8,
    needs_transcode: bool,
    active_pp: Option<&'static str>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ProgressSnapshot {
    pub percent: u8,
    pub ui_detail: String,
    pub log_detail: String,
}

impl YtdlpProgressTracker {
    pub fn with_transcode(needs_transcode: bool) -> Self {
        Self {
            expected_streams: 1,
            stream_index: 0,
            max_pct: 0,
            needs_transcode,
            active_pp: None,
        }
    }

    fn clamp_monotonic(&mut self, pct: u8) -> u8 {
        self.max_pct = self.max_pct.max(pct.min(100));
        self.max_pct
    }

    fn map_stream_percent(&self, raw_pct: f64) -> u8 {
        let clamped = raw_pct.clamp(0.0, 100.0);
        let mapped = if self.needs_transcode {
            if self.expected_streams <= 1 {
                clamped * 0.75
            } else if self.expected_streams == 2 {
                if self.stream_index <= 1 {
                    clamped * 0.60
                } else {
                    60.0 + clamped * 0.15
                }
            } else {
                let band = 75.0 / self.expected_streams as f64;
                let idx = self
                    .stream_index
                    .saturating_sub(1)
                    .min(self.expected_streams - 1) as f64;
                idx * band + clamped * (band / 100.0)
            }
        } else if self.expected_streams <= 1 {
            clamped * 0.98
        } else if self.expected_streams == 2 {
            if self.stream_index <= 1 {
                clamped * 0.80
            } else {
                80.0 + clamped * 0.15
            }
        } else {
            let band = 95.0 / self.expected_streams as f64;
            let idx = self
                .stream_index
                .saturating_sub(1)
                .min(self.expected_streams - 1) as f64;
            idx * band + clamped * (band / 100.0)
        };
        mapped.floor().clamp(0.0, 99.0) as u8
    }

    fn stream_label(&self) -> &'static str {
        if self.expected_streams == 2 {
            if self.stream_index <= 1 {
                "Video"
            } else {
                "Audio"
            }
        } else {
            "Downloading"
        }
    }

    pub fn process_line(&mut self, line: &str) -> Option<ProgressSnapshot> {
        if let Some(rest) = line.strip_prefix("[sv-dl] ") {
            return self.parse_template_download(rest);
        }
        if let Some(rest) = line.strip_prefix("[sv-pp] ") {
            let status = rest.trim();
            let active = self.active_pp.unwrap_or("Merging streams");
            if status == "finished" {
                if self.needs_transcode && active != "Converting to webm" {
                    let pct = self.clamp_monotonic(78);
                    return Some(ProgressSnapshot {
                        percent: pct,
                        ui_detail: "Preparing conversion".to_string(),
                        log_detail: "Preparing conversion".to_string(),
                    });
                }
                let pct = self.clamp_monotonic(99);
                return Some(ProgressSnapshot {
                    percent: pct,
                    ui_detail: "Finishing".to_string(),
                    log_detail: "Finishing file".to_string(),
                });
            }
            let target_pct = if active == "Converting to webm" {
                80
            } else if self.needs_transcode {
                76
            } else {
                97
            };
            let pct = self.clamp_monotonic(target_pct);
            return Some(ProgressSnapshot {
                percent: pct,
                ui_detail: active.to_string(),
                log_detail: active.to_string(),
            });
        }

        if line.contains("[info]") && line.contains("Downloading") && line.contains("format(s):") {
            if let Some((_, fmt_part)) = line.split_once("format(s):") {
                let count = fmt_part.trim().split('+').filter(|s| !s.is_empty()).count();
                if count >= 1 {
                    self.expected_streams = count;
                }
            }
            return None;
        }

        if line.contains("[download] Destination:") {
            self.stream_index += 1;
            if self.stream_index > self.expected_streams {
                self.expected_streams = self.stream_index;
            }
            return None;
        }

        if let Some((raw_pct, detail)) = parse_ytdlp_progress_line(line) {
            if self.stream_index == 0 {
                self.stream_index = 1;
            }
            let mapped = self.map_stream_percent(f64::from(raw_pct));
            let pct = self.clamp_monotonic(mapped);
            return Some(ProgressSnapshot {
                percent: pct,
                ui_detail: detail.clone(),
                log_detail: detail,
            });
        }

        if line.contains("[ExtractAudio]") {
            self.active_pp = Some("Extracting audio");
            let pct = self.clamp_monotonic(97);
            return Some(ProgressSnapshot {
                percent: pct,
                ui_detail: "Extracting audio".to_string(),
                log_detail: "Extracting audio".to_string(),
            });
        }

        if line.contains("[VideoRemuxer]") {
            self.active_pp = Some("Remuxing video");
            let pct = self.clamp_monotonic(97);
            return Some(ProgressSnapshot {
                percent: pct,
                ui_detail: "Remuxing video".to_string(),
                log_detail: "Remuxing video".to_string(),
            });
        }

        if line.contains("[VideoConvertor]") {
            self.active_pp = Some("Converting to webm");
            let target_pct = if self.needs_transcode { 80 } else { 97 };
            let pct = self.clamp_monotonic(target_pct);
            return Some(ProgressSnapshot {
                percent: pct,
                ui_detail: "Converting to webm".to_string(),
                log_detail: "Converting to webm".to_string(),
            });
        }

        if line.contains("[Merger]") || line.contains("[Fixup") {
            self.active_pp = Some("Merging streams");
            let target_pct = if self.needs_transcode { 76 } else { 97 };
            let pct = self.clamp_monotonic(target_pct);
            return Some(ProgressSnapshot {
                percent: pct,
                ui_detail: "Merging streams".to_string(),
                log_detail: "Merging streams".to_string(),
            });
        }

        None
    }

    fn parse_template_download(&mut self, payload: &str) -> Option<ProgressSnapshot> {
        let mut parts = payload.split('|');
        let status = parts.next()?.trim();
        let pct_str = parts.next().unwrap_or("").trim();
        let frag_idx = parts.next().unwrap_or("").trim();
        let frag_cnt = parts.next().unwrap_or("").trim();
        let raw_speed = parts.next().unwrap_or("").trim();
        let raw_eta = parts.next().unwrap_or("").trim();
        let raw_downloaded = parts.next().unwrap_or("").trim();
        let raw_total = parts.next().unwrap_or("").trim();
        let raw_total_est = parts.next().unwrap_or("").trim();
        let fallback_speed = parts.next().unwrap_or("").trim();
        let fallback_eta = parts.next().unwrap_or("").trim();

        if self.stream_index == 0 {
            self.stream_index = 1;
        }

        let raw_pct = if status == "finished" {
            100.0
        } else if let Some(val) = pct_str
            .trim_end_matches('%')
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
        {
            val
        } else if let (Ok(idx), Ok(cnt)) = (frag_idx.parse::<f64>(), frag_cnt.parse::<f64>()) {
            if cnt > 0.0 { (idx / cnt) * 100.0 } else { 0.0 }
        } else {
            return None;
        };

        let mapped = self.map_stream_percent(raw_pct);
        let pct = self.clamp_monotonic(mapped);
        let label = self.stream_label();
        let stream_pct = raw_pct.floor().clamp(0.0, 100.0) as u8;

        let speed_text = parse_optional_f64(raw_speed)
            .and_then(format_speed)
            .or_else(|| clean_str_metric(fallback_speed));

        let eta_text = parse_optional_f64(raw_eta)
            .and_then(format_remaining)
            .or_else(|| clean_str_metric(fallback_eta).map(|e| format!("{e} left")));

        let downloaded_opt = parse_optional_f64(raw_downloaded)
            .filter(|&dl| dl > 0.0)
            .map(format_bytes);

        let size_text = match (
            parse_optional_f64(raw_downloaded),
            parse_optional_f64(raw_total).or_else(|| parse_optional_f64(raw_total_est)),
        ) {
            (Some(dl), Some(tot)) if tot > 0.0 => {
                Some(format!("{} / {}", format_bytes(dl), format_bytes(tot)))
            }
            (Some(dl), None) if dl > 0.0 => Some(format_bytes(dl)),
            _ => None,
        };

        let stage_label = (self.expected_streams == 2 && self.stream_index >= 2).then_some(label);
        let ui_transferred = downloaded_opt.as_deref().or_else(|| {
            if speed_text.is_none() {
                size_text.as_deref()
            } else {
                None
            }
        });
        let ui_detail = format_progress_detail(
            stage_label,
            ui_transferred,
            speed_text.as_deref(),
            eta_text.as_deref(),
        );

        let mut log_parts = vec![format!("{label} {stream_pct}%")];
        if let Some(sz) = size_text {
            log_parts.push(sz);
        }
        if let Some(s) = speed_text {
            log_parts.push(s);
        }
        if let Some(e) = eta_text {
            log_parts.push(e);
        }
        let log_detail = log_parts.join(" · ");

        Some(ProgressSnapshot {
            percent: pct,
            ui_detail,
            log_detail,
        })
    }
}

pub(crate) fn effective_ytdlp_n(settings: &AppSettings) -> u8 {
    if settings.ytdlp_n > 0 {
        return settings.ytdlp_n.clamp(1, 16);
    }
    match settings.concurrency {
        0 | 1 => 16,
        2 => 12,
        _ => 8,
    }
}

fn build_ytdlp_args(
    settings: &AppSettings,
    cookies: Option<&AuthCookies>,
    target_out: &str,
    format: OutputFormat,
    media_url: &str,
) -> Vec<String> {
    let mut args = Vec::with_capacity(16);
    if settings.force_ipv4 {
        args.push("-4".to_string());
    }
    args.extend([
        "--socket-timeout".to_string(),
        "10".to_string(),
        "--newline".to_string(),
        "--progress-template".to_string(),
        "download:[sv-dl] %(progress.status)s|%(progress._percent_str)s|%(progress.fragment_index)s|%(progress.fragment_count)s|%(progress.speed)s|%(progress.eta)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress._speed_str)s|%(progress._eta_str)s".to_string(),
        "--progress-template".to_string(),
        "postprocess:[sv-pp] %(progress.status)s".to_string(),
    ]);

    let effective_n = effective_ytdlp_n(settings);
    if cookies.is_none() {
        if effective_n > 1 {
            args.push("-N".to_string());
            args.push(effective_n.to_string());
        }
        args.push("--retry-sleep".to_string());
        args.push("fragment:exp=2:30".to_string());
    }

    if !settings.ffmpeg_path.trim().is_empty() {
        args.push("--ffmpeg-location".to_string());
        args.push(settings.ffmpeg_path.trim().to_string());
    }

    if let Some(c) = cookies {
        if !c.fedauth.is_empty() || !c.rtfa.is_empty() {
            args.push("--add-header".to_string());
            args.push(format!("Cookie: FedAuth={}; rtFa={}", c.fedauth, c.rtfa));
        }
        if settings.http_chunk_size_mb > 0 {
            args.push("--http-chunk-size".to_string());
            args.push(format!("{}M", settings.http_chunk_size_mb));
        }
    } else if !format.is_audio()
        && let Some(max_h) = settings.max_quality.max_height()
    {
        args.push("-S".to_string());
        args.push(format!("res:{max_h}"));
    }

    if !format.is_audio() {
        match settings.subtitles {
            SubtitleMode::Off => {}
            SubtitleMode::Save => {
                args.push("--write-subs".to_string());
                args.push("--sub-langs".to_string());
                args.push("all".to_string());
            }
            SubtitleMode::Embed => {
                args.push("--write-subs".to_string());
                args.push("--sub-langs".to_string());
                args.push("all".to_string());
                if matches!(
                    format,
                    OutputFormat::Mp4 | OutputFormat::Mov | OutputFormat::Mkv | OutputFormat::Webm
                ) {
                    args.push("--embed-subs".to_string());
                    if matches!(
                        format,
                        OutputFormat::Mp4 | OutputFormat::Mov | OutputFormat::Mkv
                    ) {
                        args.push("--convert-subs".to_string());
                        args.push("srt".to_string());
                    }
                }
            }
        }
    }

    let ext = format.extension();
    if format.is_audio() {
        args.push("-x".to_string());
        args.push("--audio-format".to_string());
        args.push(ext.to_string());
    } else if format.needs_transcode() {
        args.push("--merge-output-format".to_string());
        args.push("mkv".to_string());
        args.push("--recode-video".to_string());
        args.push(ext.to_string());
        args.push("--postprocessor-args".to_string());
        args.push(
            "VideoConvertor+ffmpeg:-c:v libvpx-vp9 -deadline realtime -cpu-used 5 -row-mt 1 -tile-columns 2 -threads 0 -crf 30 -b:v 0 -c:a libopus"
                .to_string(),
        );
    } else if !(cookies.is_some() && matches!(format, OutputFormat::Mp4)) {
        if cookies.is_none() && !matches!(format, OutputFormat::Mp4) {
            args.push("--merge-output-format".to_string());
            args.push(ext.to_string());
        }
        if cookies.is_some() || !matches!(format, OutputFormat::Mp4 | OutputFormat::Mkv) {
            args.push("--remux-video".to_string());
            args.push(ext.to_string());
        }
    }

    args.push("-o".to_string());
    args.push(target_out.to_string());
    args.push(media_url.to_string());
    args
}

pub async fn run_ytdlp_download(
    state: &AppState,
    settings: &AppSettings,
    cookies: Option<&AuthCookies>,
    target: &DownloadTarget<'_>,
    app: &AppHandle,
) -> Result<(), AppError> {
    let task_id = target.task_id;
    let media_url = target.media_url;
    let out_file = target.out_file;
    let format = target.format;
    let bin = crate::resolve_tool_binary(&settings.ytdlp_path, "yt-dlp");
    let mut effective_settings;
    let args_settings = if settings.ffmpeg_path.trim().is_empty() {
        let resolved_ffmpeg = crate::resolve_tool_binary("", "ffmpeg");
        if resolved_ffmpeg == "ffmpeg" {
            settings
        } else {
            effective_settings = settings.clone();
            effective_settings.ffmpeg_path = resolved_ffmpeg;
            &effective_settings
        }
    } else {
        settings
    };

    let out_path = Path::new(out_file);
    let out_dir = out_path.parent().unwrap_or_else(|| Path::new("."));
    let filename = out_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| AppError::Process("Invalid output filename".to_string()))?;
    let stem = out_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("video");

    let (tmp_dir, is_managed_default) = resolve_temp_dir(out_dir, &settings.ytdlp_tmp_out);
    std::fs::create_dir_all(&tmp_dir)?;
    let task_prefix = task_temp_prefix(task_id);
    remove_task_temp_files(&tmp_dir, &task_prefix);

    // Let yt-dlp substitute the final extension dynamically when remuxing, recoding, or extracting audio.
    let tmp_out = tmp_dir.join(format!("{task_prefix}{stem}.%(ext)s"));
    let tmp_out_str = tmp_out.to_string_lossy().into_owned();
    let args = build_ytdlp_args(args_settings, cookies, &tmp_out_str, format, media_url);

    let mode_label = if cookies.is_some() {
        format!(
            "direct ipv4={} chunk={}M timeout=10s",
            settings.force_ipv4, settings.http_chunk_size_mb
        )
    } else {
        let effective_n = effective_ytdlp_n(settings);
        let n_label = if settings.ytdlp_n == 0 {
            format!("auto({effective_n})")
        } else {
            effective_n.to_string()
        };
        format!(
            "dash ipv4={} N={n_label} clean={} timeout=10s",
            settings.force_ipv4, settings.clean_manifest
        )
    };
    state.logger.info(format!(
        "[yt-dlp:{task_id}] Starting download ({mode_label}) into {out_file}"
    ));

    if state.is_task_canceled(task_id) {
        return Err(AppError::Aborted);
    }

    let mut child = crate::tokio_command(bin)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AppError::Process(format!("Failed to launch yt-dlp: {e}")))?;

    if state.is_task_canceled(task_id) {
        let _ = child.kill().await;
        return Err(AppError::Aborted);
    }

    let aborted = Arc::new(AtomicBool::new(false));
    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel();
    let pid = child.id();

    if let Ok(mut map) = state.active_downloads.lock() {
        map.insert(
            task_id,
            ActiveDownloadHandle::new(pid, Arc::clone(&aborted), Some(cancel_tx)),
        );
    }
    if state.is_task_canceled(task_id) {
        if let Ok(mut map) = state.active_downloads.lock() {
            map.remove(&task_id);
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
        remove_task_temp_files(&tmp_dir, &task_prefix);
        cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
        return Err(AppError::Aborted);
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let logger_out = state.logger.clone();
    let logger_err = state.logger.clone();
    let aborted_out = Arc::clone(&aborted);
    let aborted_err = Arc::clone(&aborted);
    let app_out = app.clone();
    let app_err = app.clone();
    let tasks_out = Arc::clone(&state.active_tasks);
    let tasks_err = Arc::clone(&state.active_tasks);
    let rt_out = Arc::clone(&state.runtime_tasks);
    let rt_err = Arc::clone(&state.runtime_tasks);
    let throttle_out = Arc::new(Mutex::new(ThrottleUiState::default()));
    let throttle_err = Arc::clone(&throttle_out);

    let needs_transcode = format.needs_transcode();

    let out_task = tokio::spawn(async move {
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::with_capacity(512);
            let mut last_ui_emit = Instant::now() - Duration::from_secs(1);
            let mut last_log_emit = Instant::now() - Duration::from_secs(5);
            let mut last_ui_pct: Option<u8> = None;
            let mut last_ui_detail = String::new();
            let mut last_log_pct: Option<u8> = None;
            let mut tracker = YtdlpProgressTracker::with_transcode(needs_transcode);

            while let Ok(Some(line)) = next_cr_or_lf_line(&mut reader, &mut buf).await {
                if aborted_out.load(Ordering::SeqCst) {
                    continue;
                }

                if handle_ytdlp_throttle_line(
                    &throttle_out,
                    &logger_out,
                    &app_out,
                    &tasks_out,
                    &rt_out,
                    task_id,
                    &line,
                ) {
                    continue;
                }

                if let Some(snap) = tracker.process_line(&line) {
                    let is_template_line =
                        line.starts_with("[sv-dl] ") || line.starts_with("[sv-pp] ");
                    let now = Instant::now();
                    let in_throttle_sleep = throttle_out
                        .lock()
                        .ok()
                        .map(|mut st| {
                            if st.ui_until.is_some_and(|until| until > now) {
                                true
                            } else {
                                st.ui_until = None;
                                false
                            }
                        })
                        .unwrap_or(false);
                    let should_emit_ui = !in_throttle_sleep
                        && (snap.percent >= 97
                            || last_ui_pct != Some(snap.percent)
                            || last_ui_detail != snap.ui_detail
                            || now.duration_since(last_ui_emit) >= Duration::from_millis(200));
                    if should_emit_ui {
                        last_ui_emit = now;
                        last_ui_pct = Some(snap.percent);
                        if let Ok(mut st) = throttle_out.lock() {
                            st.last_ui_pct = snap.percent;
                        }
                        last_ui_detail.clone_from(&snap.ui_detail);
                        AppState::update_task_progress(
                            &tasks_out,
                            task_id,
                            snap.percent,
                            &snap.ui_detail,
                        );
                        emit_download_event(
                            &app_out,
                            &rt_out,
                            DownloadEvent::Progress {
                                id: task_id,
                                percent: snap.percent,
                                detail: snap.ui_detail,
                            },
                        );
                    }

                    let should_log = (snap.percent >= 97 && last_log_pct != Some(snap.percent))
                        || now.duration_since(last_log_emit) >= Duration::from_secs(2);
                    if should_log {
                        last_log_emit = now;
                        last_log_pct = Some(snap.percent);
                        logger_out.info(format!("[yt-dlp:{task_id}] {}", snap.log_detail));
                    }
                    if is_template_line || line.contains("[download]") {
                        continue;
                    }
                }

                logger_out.info(format!("[yt-dlp:{task_id}] {line}"));
            }
        }
    });

    let err_task = tokio::spawn(async move {
        let mut last_error: Option<String> = None;
        let mut last_line: Option<String> = None;
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::with_capacity(512);
            while let Ok(Some(line)) = next_cr_or_lf_line(&mut reader, &mut buf).await {
                if let Some(rest) = line.strip_prefix("ERROR:") {
                    let trimmed = rest.trim();
                    if !trimmed.is_empty() {
                        last_error = Some(trimmed.to_string());
                    }
                    if !aborted_err.load(Ordering::SeqCst)
                        && handle_ytdlp_throttle_line(
                            &throttle_err,
                            &logger_err,
                            &app_err,
                            &tasks_err,
                            &rt_err,
                            task_id,
                            &line,
                        )
                    {
                        continue;
                    }
                    logger_err.error(format!("[yt-dlp:{task_id}] {line}"));
                } else {
                    if !aborted_err.load(Ordering::SeqCst)
                        && handle_ytdlp_throttle_line(
                            &throttle_err,
                            &logger_err,
                            &app_err,
                            &tasks_err,
                            &rt_err,
                            task_id,
                            &line,
                        )
                    {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            last_line = Some(trimmed.to_string());
                        }
                        continue;
                    }
                    logger_err.warn(format!("[yt-dlp:{task_id}] {line}"));
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        last_line = Some(trimmed.to_string());
                    }
                }
            }
        }
        last_error.or(last_line)
    });

    let status = tokio::select! {
        res = child.wait() => res.map_err(AppError::Io),
        _ = &mut cancel_rx => {
            aborted.store(true, Ordering::SeqCst);
            let _ = child.kill().await;
            let _ = child.wait().await;
            Err(AppError::Aborted)
        }
    };

    let _ = out_task.await;
    let stderr_reason = err_task.await.ok().flatten();

    if let Ok(mut map) = state.active_downloads.lock() {
        map.remove(&task_id);
    }

    let was_aborted = aborted.load(Ordering::SeqCst);
    let keep_on_fail = !was_aborted && settings.keep_ytdlp_tmp_on_fail;
    let result = match status {
        Ok(st) if st.success() && !was_aborted => {
            let entries: Vec<std::path::PathBuf> = std::fs::read_dir(&tmp_dir)?
                .filter_map(|e| e.ok().map(|ent| ent.path()))
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(&task_prefix))
                })
                .collect();

            let is_sub_file = |p: &Path| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "vtt" | "srt" | "ass" | "ssa" | "lrc" | "ttml"
                    )
                })
            };
            let is_incomplete_file = |p: &Path| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(e.to_ascii_lowercase().as_str(), "part" | "ytdl" | "tmp")
                })
            };

            let prefixed_filename = format!("{task_prefix}{filename}");
            let exact = entries.iter().find(|p| {
                p.file_name().and_then(|n| n.to_str()) == Some(prefixed_filename.as_str())
            });
            let ext_match = entries.iter().find(|p| {
                !is_sub_file(p)
                    && !is_incomplete_file(p)
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case(format.extension()))
            });
            let partial = entries.iter().find(|p| {
                !is_sub_file(p)
                    && !is_incomplete_file(p)
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.contains(stem))
            });

            let matched = exact.or(ext_match).or(partial).ok_or_else(|| {
                AppError::Process(format!("Output file not found in {}", tmp_dir.display()))
            })?;

            move_file_with_fallback(matched, out_path)?;

            if settings.subtitles == SubtitleMode::Save {
                for entry in entries.iter().filter(|p| *p != matched && is_sub_file(p)) {
                    if let Some(sub_name) = entry.file_name().and_then(|n| n.to_str()) {
                        let clean_name = sub_name.strip_prefix(&task_prefix).unwrap_or(sub_name);
                        let _ = move_file_with_fallback(entry, &out_dir.join(clean_name));
                    }
                }
            }

            state
                .logger
                .info(format!("[yt-dlp:{task_id}] Completed: {out_file}"));
            Ok(())
        }
        Ok(st) => {
            let code_str = st
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".to_string());
            if was_aborted {
                Err(AppError::Aborted)
            } else {
                Err(AppError::Process(match stderr_reason {
                    Some(detail) => format!("yt-dlp failed ({code_str}): {detail}"),
                    None => format!("yt-dlp exited with code {code_str}"),
                }))
            }
        }
        Err(err) => Err(err),
    };

    if result.is_ok() || !keep_on_fail {
        remove_task_temp_files(&tmp_dir, &task_prefix);
        cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ytdlp_progress_line_should_parse_fractional_percentage() {
        let parsed =
            parse_ytdlp_progress_line("[download]  42.8% of ~ 120.00MiB at  4.50MiB/s ETA 00:15");
        assert_eq!(parsed.map(|(pct, _)| pct), Some(42));
    }

    #[test]
    fn parse_ytdlp_progress_line_should_parse_integer_hundred_percent() {
        let parsed = parse_ytdlp_progress_line("[download] 100% of 50.00MiB in 00:05");
        assert_eq!(parsed.map(|(pct, _)| pct), Some(100));
    }

    #[test]
    fn parse_ytdlp_progress_line_should_ignore_non_download_lines() {
        assert_eq!(parse_ytdlp_progress_line("[info] Writing manifest"), None);
    }

    #[test]
    fn build_ytdlp_args_should_include_ipv4_newline_and_ffmpeg_location() {
        let settings = AppSettings {
            ffmpeg_path: "/usr/bin/ffmpeg".to_string(),
            ytdlp_n: 3,
            ..Default::default()
        };

        let args = build_ytdlp_args(
            &settings,
            None,
            "/tmp/out.%(ext)s",
            OutputFormat::Mkv,
            "https://example.com/mpd",
        );
        assert!(args.contains(&"-4".to_string()));
        assert!(args.windows(2).any(|w| w == ["--socket-timeout", "10"]));
        assert!(args.contains(&"--newline".to_string()));
        assert!(args.contains(&"--ffmpeg-location".to_string()));
        assert!(args.contains(&"/usr/bin/ffmpeg".to_string()));
        assert!(
            args.windows(2)
                .any(|w| w == ["--merge-output-format", "mkv"])
        );
        assert!(!args.contains(&"--no-part".to_string()));
        assert!(!args.contains(&"--user-agent".to_string()));
        assert!(
            args.windows(2)
                .any(|w| w == ["--retry-sleep", "fragment:exp=2:30"])
        );
        assert!(!args.contains(&"--fragment-retries".to_string()));
        assert!(!args.contains(&"--remux-video".to_string()));

        let mp4_args = build_ytdlp_args(
            &settings,
            None,
            "/tmp/out.%(ext)s",
            OutputFormat::Mp4,
            "https://example.com/mpd",
        );
        assert!(!mp4_args.contains(&"--merge-output-format".to_string()));

        let mov_args = build_ytdlp_args(
            &settings,
            None,
            "/tmp/out.%(ext)s",
            OutputFormat::Mov,
            "https://example.com/mpd",
        );
        assert!(mov_args.windows(2).any(|w| w == ["--remux-video", "mov"]));
    }

    #[test]
    fn build_ytdlp_args_should_configure_audio_and_transcode_formats() {
        let settings = AppSettings::default();
        let mp3_args = build_ytdlp_args(
            &settings,
            None,
            "/tmp/out.%(ext)s",
            OutputFormat::Mp3,
            "https://example.com/mpd",
        );
        assert!(mp3_args.contains(&"-x".to_string()));
        assert!(mp3_args.windows(2).any(|w| w == ["--audio-format", "mp3"]));

        let webm_args = build_ytdlp_args(
            &settings,
            None,
            "/tmp/out.%(ext)s",
            OutputFormat::Webm,
            "https://example.com/mpd",
        );
        assert!(
            webm_args
                .windows(2)
                .any(|w| w == ["--recode-video", "webm"])
        );
        assert!(
            webm_args
                .windows(2)
                .any(|w| w[0] == "--postprocessor-args" && w[1].contains("-cpu-used 5"))
        );
    }

    #[test]
    fn tracker_should_keep_monotonic_progress_across_video_audio_and_merge() {
        let mut tracker = YtdlpProgressTracker::with_transcode(false);
        assert_eq!(
            tracker.process_line("[info] vid: Downloading 1 format(s): v1080p+audhigh"),
            None
        );
        assert_eq!(
            tracker.process_line("[download] Destination: /tmp/out.fv1080p.mp4"),
            None
        );
        let p1 = tracker
            .process_line(
                "[sv-dl] downloading| 50.0%|5|10|1048576|10|5242880|10485760|NA| 1.00MiB/s|00:10",
            )
            .unwrap();
        assert_eq!(p1.percent, 40);
        assert_eq!(p1.ui_detail, "5.0 MB · 1.0 MB/s · 10s left");
        assert!(p1.log_detail.contains("Video 50%"));
        assert!(p1.log_detail.contains("5.0 MB / 10.0 MB"));

        let p2 = tracker
            .process_line(
                "[sv-dl] finished|100%|10|10|1258291|0|10485760|10485760|NA| 1.20MiB/s|00:00",
            )
            .unwrap();
        assert_eq!(p2.percent, 80);

        assert_eq!(
            tracker.process_line("[download] Destination: /tmp/out.faudhigh.m4a"),
            None
        );
        let p3 = tracker
            .process_line("[sv-dl] downloading| 0.0%|0|10|NA|NA|NA|NA|NA| 100.00KiB/s|Unknown")
            .unwrap();
        assert_eq!(p3.percent, 80);

        let p4 = tracker
            .process_line("[sv-dl] downloading| 50.0%|5|10|204800|2|NA|NA|NA| 200.00KiB/s|00:02")
            .unwrap();
        assert_eq!(p4.percent, 87);
        assert_eq!(p4.ui_detail, "Audio · 200 KB/s · 2s left");

        let p5 = tracker.process_line("[sv-pp] started").unwrap();
        assert_eq!(p5.percent, 97);
        assert_eq!(p5.ui_detail, "Merging streams");

        let p6 = tracker.process_line("[sv-pp] finished").unwrap();
        assert_eq!(p6.percent, 99);
        assert_eq!(p6.ui_detail, "Finishing");
    }

    #[test]
    fn tracker_with_transcode_reserves_headroom_until_video_convertor_finishes() {
        let mut tracker = YtdlpProgressTracker::with_transcode(true);
        let p_dl = tracker
            .process_line("[sv-dl] finished|100%|10|10|1000|0|1000|1000|NA| 1.00MiB/s|00:00")
            .unwrap();
        assert_eq!(p_dl.percent, 75);

        let p_merge = tracker.process_line("[Merger] Merging formats").unwrap();
        assert_eq!(p_merge.percent, 76);

        let p_prep = tracker.process_line("[sv-pp] finished").unwrap();
        assert_eq!(p_prep.percent, 78);
        assert_eq!(p_prep.ui_detail, "Preparing conversion");

        let p_conv = tracker
            .process_line("[VideoConvertor] Converting video")
            .unwrap();
        assert_eq!(p_conv.percent, 80);
        assert_eq!(p_conv.ui_detail, "Converting to webm");

        let p_done = tracker.process_line("[sv-pp] finished").unwrap();
        assert_eq!(p_done.percent, 99);
        assert_eq!(p_done.ui_detail, "Finishing");
    }

    #[test]
    fn build_ytdlp_args_should_apply_quality_cap_subtitles_and_direct_http_chunks() {
        use crate::state::MaxQuality;
        let settings = AppSettings {
            max_quality: MaxQuality::P720,
            subtitles: SubtitleMode::Embed,
            ytdlp_n: 8,
            http_chunk_size_mb: 16,
            ..Default::default()
        };
        let dash_args = build_ytdlp_args(
            &settings,
            None,
            "/tmp/out.%(ext)s",
            OutputFormat::Mp4,
            "https://media.svc.ms/videomanifest",
        );
        assert!(dash_args.windows(2).any(|w| w == ["-S", "res:720"]));
        assert!(dash_args.windows(2).any(|w| w == ["-N", "8"]));
        assert!(dash_args.contains(&"--write-subs".to_string()));
        assert!(dash_args.contains(&"--embed-subs".to_string()));
        assert!(dash_args.windows(2).any(|w| w == ["--convert-subs", "srt"]));

        let cookies = AuthCookies {
            fedauth: "fa".to_string(),
            rtfa: "rt".to_string(),
        };
        let direct_args = build_ytdlp_args(
            &settings,
            Some(&cookies),
            "/tmp/out.mp4",
            OutputFormat::Mp4,
            "https://tenant.sharepoint.com/file.mp4",
        );
        assert!(direct_args.contains(&"-4".to_string()));
        assert!(!direct_args.contains(&"-N".to_string()));
        assert!(!direct_args.contains(&"--user-agent".to_string()));
        assert!(!direct_args.contains(&"--retry-sleep".to_string()));
        assert!(!direct_args.contains(&"--fragment-retries".to_string()));
        assert!(
            direct_args
                .windows(2)
                .any(|w| w == ["--http-chunk-size", "16M"])
        );

        let ipv6_settings = AppSettings {
            force_ipv4: false,
            ..Default::default()
        };
        let ipv6_args = build_ytdlp_args(
            &ipv6_settings,
            None,
            "/tmp/out.%(ext)s",
            OutputFormat::Mp4,
            "https://media.svc.ms/videomanifest",
        );
        assert!(!ipv6_args.contains(&"-4".to_string()));

        let auto_single = AppSettings {
            ytdlp_n: 0,
            concurrency: 1,
            ..Default::default()
        };
        assert_eq!(super::effective_ytdlp_n(&auto_single), 16);
        let auto_parallel = AppSettings {
            ytdlp_n: 0,
            concurrency: 2,
            ..Default::default()
        };
        assert_eq!(super::effective_ytdlp_n(&auto_parallel), 12);
    }

    #[test]
    fn throttle_helpers_should_detect_reasons_and_sleep_lines() {
        assert_eq!(
            super::detect_ytdlp_throttle_reason("WARNING: HTTP Error 429: Too Many Requests"),
            Some("HTTP 429")
        );
        assert_eq!(
            super::detect_ytdlp_throttle_reason("Got error: HTTP Error 503: Service Unavailable"),
            Some("HTTP 503")
        );
        assert_eq!(
            super::detect_ytdlp_throttle_reason("Redirected to throttle.htm"),
            Some("throttle.htm")
        );
        assert_eq!(
            super::detect_ytdlp_throttle_reason("Downloading fragment 4"),
            None
        );

        assert_eq!(
            super::parse_ytdlp_sleep_secs("Sleeping 2.50 seconds ..."),
            Some(3)
        );
        assert_eq!(
            super::parse_ytdlp_sleep_secs("[download] Sleeping 5.00 seconds ..."),
            Some(5)
        );
        assert_eq!(super::parse_ytdlp_sleep_secs("Sleeping 0 seconds"), None);
        assert_eq!(super::parse_ytdlp_sleep_secs("Sleeping NaN seconds"), None);
        assert_eq!(super::parse_ytdlp_sleep_secs("Sleeping inf seconds"), None);
    }
}
