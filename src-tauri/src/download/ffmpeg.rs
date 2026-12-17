use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use tauri::AppHandle;
use tokio::io::BufReader;
use tokio::time::Instant;

use crate::download::mpd::fetch_mpd_duration_seconds;
use crate::download::ytdlp::format_remaining;
use crate::download::{
    DownloadEvent, DownloadTarget, cleanup_empty_managed_tmp, emit_download_event,
    move_file_with_fallback, next_cr_or_lf_line, remove_task_temp_files, resolve_temp_dir,
    task_temp_prefix,
};
use crate::error::AppError;
use crate::state::{ActiveDownloadHandle, AppSettings, AppState, OutputFormat};

static FFMPEG_TIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"time=([0-9:]+)").expect("static regex is valid"));
static FFMPEG_SPEED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"speed=\s*([0-9]+(?:\.[0-9]+)?)x").expect("static regex is valid")
});

pub fn parse_ffmpeg_progress_detail(line: &str, total_secs: u64) -> Option<(u8, String)> {
    if !line.starts_with("frame") || total_secs == 0 {
        return None;
    }
    let caps = FFMPEG_TIME_RE.captures(line)?;
    let mut parts = caps
        .get(1)?
        .as_str()
        .split(':')
        .filter_map(|p| p.parse::<u64>().ok());
    let (Some(hours), Some(mins), Some(secs), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };

    let elapsed = hours * 3600 + mins * 60 + secs;
    let pct = ((elapsed as f64 / total_secs as f64) * 100.0)
        .floor()
        .min(100.0) as u8;

    let speed_x = FFMPEG_SPEED_RE
        .captures(line)
        .and_then(|c| c.get(1)?.as_str().parse::<f64>().ok())
        .filter(|&v| v.is_finite() && v > 0.0);

    let remaining_secs = total_secs.saturating_sub(elapsed) as f64;
    let eta_text = speed_x.and_then(|sx| format_remaining(remaining_secs / sx));

    let mut detail_parts = Vec::with_capacity(2);
    if let Some(sx) = speed_x {
        detail_parts.push(format!("{sx:.1}x"));
    }
    if let Some(eta) = eta_text {
        detail_parts.push(eta);
    }
    let detail = if detail_parts.is_empty() {
        "Downloading".to_string()
    } else {
        detail_parts.join(" · ")
    };

    Some((pct, detail))
}

fn build_ffmpeg_args(media_url: &str, out_file: &str, format: OutputFormat) -> Vec<String> {
    let mut args = vec!["-y".to_string(), "-i".to_string(), media_url.to_string()];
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
        OutputFormat::Mp4
        | OutputFormat::Mkv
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

pub async fn run_ffmpeg_download(
    state: &AppState,
    client: &Client,
    settings: &AppSettings,
    target: &DownloadTarget<'_>,
    app: &AppHandle,
) -> Result<(), AppError> {
    let task_id = target.task_id;
    let total_secs = fetch_mpd_duration_seconds(client, target.media_url).await;
    let bin = crate::resolve_tool_binary(&settings.ffmpeg_path, "ffmpeg");
    let out_path = Path::new(target.out_file);
    let out_dir = out_path.parent().unwrap_or_else(|| Path::new("."));
    let filename = out_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("output.mp4");
    let (tmp_dir, is_managed_default) = resolve_temp_dir(out_dir, &settings.ytdlp_tmp_out);
    std::fs::create_dir_all(&tmp_dir)?;
    let task_prefix = task_temp_prefix(task_id);
    remove_task_temp_files(&tmp_dir, &task_prefix);
    let tmp_out = tmp_dir.join(format!("{task_prefix}{filename}"));
    let tmp_out_str = tmp_out.to_string_lossy().into_owned();
    let args = build_ffmpeg_args(target.media_url, &tmp_out_str, target.format);

    if state.is_task_canceled(task_id) {
        cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
        return Err(AppError::Aborted);
    }

    let mut child = crate::tokio_command(&bin)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AppError::Process(format!("Failed to launch ffmpeg: {e}")))?;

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
    let aborted_err = Arc::clone(&aborted);
    let app_err = app.clone();
    let tasks_err = Arc::clone(&state.active_tasks);
    let rt_err = Arc::clone(&state.runtime_tasks);

    let out_task = tokio::spawn(async move {
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::with_capacity(512);
            while let Ok(Some(line)) = next_cr_or_lf_line(&mut reader, &mut buf).await {
                logger_out.info(format!("[ffmpeg:{task_id}] {line}"));
            }
        }
    });

    let err_task = tokio::spawn(async move {
        let mut tail = std::collections::VecDeque::with_capacity(4);
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::with_capacity(512);
            let mut last_log_emit = Instant::now() - Duration::from_secs(5);
            while let Ok(Some(line)) = next_cr_or_lf_line(&mut reader, &mut buf).await {
                if aborted_err.load(Ordering::SeqCst) {
                    continue;
                }
                if let Some((pct, detail)) = parse_ffmpeg_progress_detail(&line, total_secs) {
                    AppState::update_task_progress(&tasks_err, task_id, pct, &detail);
                    emit_download_event(
                        &app_err,
                        &rt_err,
                        DownloadEvent::Progress {
                            id: task_id,
                            percent: pct,
                            detail: detail.clone(),
                        },
                    );
                    let now = Instant::now();
                    if now.duration_since(last_log_emit) >= Duration::from_secs(2) {
                        last_log_emit = now;
                        logger_err.info(format!("[ffmpeg:{task_id}] {pct}% · {detail}"));
                    }
                } else {
                    logger_err.info(format!("[ffmpeg:{task_id}] {line}"));
                    let trimmed = line.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with("frame") {
                        if tail.len() >= 3 {
                            tail.pop_front();
                        }
                        tail.push_back(trimmed.to_string());
                    }
                }
            }
        }
        tail.into_iter().collect::<Vec<_>>().join(" | ")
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
    let stderr_tail = err_task.await.unwrap_or_default();

    if let Ok(mut map) = state.active_downloads.lock() {
        map.remove(&task_id);
    }

    let was_aborted = aborted.load(Ordering::SeqCst);
    let result = match status {
        Ok(st) if st.success() && !was_aborted => {
            move_file_with_fallback(&tmp_out, out_path)?;
            Ok(())
        }
        Ok(st) => {
            if was_aborted {
                Err(AppError::Aborted)
            } else {
                let code_str = st
                    .code()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "signal".to_string());
                Err(AppError::Process(if stderr_tail.is_empty() {
                    format!("FFmpeg exited with code {code_str}")
                } else {
                    format!("FFmpeg failed ({code_str}): {stderr_tail}")
                }))
            }
        }
        Err(err) => {
            if was_aborted {
                Err(AppError::Aborted)
            } else {
                Err(err)
            }
        }
    };

    if result.is_ok() || was_aborted || !settings.keep_ytdlp_tmp_on_fail {
        remove_task_temp_files(&tmp_dir, &task_prefix);
        cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
    }

    result
}

fn subtitle_codec_for_format(format: OutputFormat) -> Option<&'static str> {
    match format {
        OutputFormat::Mp4 | OutputFormat::Mov => Some("mov_text"),
        OutputFormat::Mkv => Some("srt"),
        OutputFormat::Webm => Some("webvtt"),
        _ => None,
    }
}

fn normalize_subtitle_language(raw: Option<&str>) -> Option<String> {
    let tag = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .split(['-', '_'])
        .next()?
        .to_ascii_lowercase();
    if tag.len() == 3 && tag.bytes().all(|b| b.is_ascii_lowercase()) {
        return Some(tag);
    }
    let mapped = match tag.as_str() {
        "ar" => "ara",
        "cs" => "ces",
        "da" => "dan",
        "de" => "deu",
        "el" => "ell",
        "en" => "eng",
        "es" => "spa",
        "fi" => "fin",
        "fr" => "fra",
        "he" | "iw" => "heb",
        "hi" => "hin",
        "hu" => "hun",
        "id" | "in" => "ind",
        "it" => "ita",
        "ja" => "jpn",
        "ko" => "kor",
        "ms" => "msa",
        "nb" | "nn" | "no" => "nor",
        "nl" => "nld",
        "pl" => "pol",
        "pt" => "por",
        "ro" => "ron",
        "ru" => "rus",
        "sv" => "swe",
        "th" => "tha",
        "tr" => "tur",
        "uk" => "ukr",
        "vi" => "vie",
        "zh" => "zho",
        _ => return None,
    };
    Some(mapped.to_string())
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SubtitleMetadata<'a> {
    pub language_tag: Option<&'a str>,
    pub display_name: Option<&'a str>,
}

pub fn build_embed_subtitle_args(
    video_str: &str,
    sub_str: &str,
    out_str: &str,
    format: OutputFormat,
    meta: SubtitleMetadata<'_>,
) -> Option<Vec<String>> {
    let sub_codec = subtitle_codec_for_format(format)?;
    let mut args = vec![
        "-y".to_string(),
        "-i".to_string(),
        video_str.to_string(),
        "-i".to_string(),
        sub_str.to_string(),
        "-map".to_string(),
        "0:v".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
        "-map".to_string(),
        "1:0".to_string(),
        "-c:v".to_string(),
        "copy".to_string(),
        "-c:a".to_string(),
        "copy".to_string(),
        "-c:s".to_string(),
        sub_codec.to_string(),
    ];
    if let Some(lang) = normalize_subtitle_language(meta.language_tag) {
        args.push("-metadata:s:s:0".to_string());
        args.push(format!("language={lang}"));
    }
    if let Some(title) = meta.display_name.map(str::trim).filter(|t| !t.is_empty()) {
        args.push("-metadata:s:s:0".to_string());
        args.push(format!("title={title}"));
    }
    args.push(out_str.to_string());
    Some(args)
}

/// Muxes an external subtitle file (`.vtt` or `.srt`) into an existing video container in place.
pub async fn embed_subtitle_file(
    state: &AppState,
    settings: &AppSettings,
    video_path: &Path,
    sub_path: &Path,
    format: OutputFormat,
    meta: SubtitleMetadata<'_>,
    task_id: u64,
) -> Result<(), AppError> {
    if state.is_task_canceled(task_id) {
        return Err(AppError::Aborted);
    }
    let bin = crate::resolve_tool_binary(&settings.ffmpeg_path, "ffmpeg");
    let out_dir = video_path.parent().unwrap_or_else(|| Path::new("."));
    let filename = video_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("video.mp4");
    let (tmp_dir, is_managed_default) = resolve_temp_dir(out_dir, &settings.ytdlp_tmp_out);
    std::fs::create_dir_all(&tmp_dir)?;
    let prefix = format!("{}sub_mux_", task_temp_prefix(task_id));
    remove_task_temp_files(&tmp_dir, &prefix);
    let tmp_out = tmp_dir.join(format!("{prefix}{filename}"));

    let video_str = video_path.to_string_lossy().into_owned();
    let sub_str = sub_path.to_string_lossy().into_owned();
    let tmp_str = tmp_out.to_string_lossy().into_owned();
    let Some(args) = build_embed_subtitle_args(&video_str, &sub_str, &tmp_str, format, meta) else {
        return Ok(());
    };

    let mut child = crate::tokio_command(&bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AppError::Process(format!("Failed to launch ffmpeg for subtitles: {e}")))?;

    let mut watch_rx = state.subscribe_task_cancel(task_id);
    let stderr_handle = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut lines = Vec::new();
        if let Some(err) = stderr_handle {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::with_capacity(512);
            while let Ok(Some(line)) = next_cr_or_lf_line(&mut reader, &mut buf).await {
                if !line.trim().is_empty() {
                    lines.push(line);
                }
            }
        }
        lines
    });

    let wait_res = tokio::select! {
        res = child.wait() => res.map_err(AppError::Io),
        _ = async {
            if let Some(ref mut rx) = watch_rx {
                if *rx.borrow() {
                    return;
                }
                while rx.changed().await.is_ok() {
                    if *rx.borrow() {
                        return;
                    }
                }
            }
            std::future::pending::<()>().await;
        } => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            Err(AppError::Aborted)
        }
    };
    let stderr_lines = stderr_task.await.unwrap_or_default();

    let status = match wait_res {
        Ok(st) => st,
        Err(err) => {
            remove_task_temp_files(&tmp_dir, &prefix);
            cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
            return Err(err);
        }
    };

    if status.success() {
        move_file_with_fallback(&tmp_out, video_path)?;
        remove_task_temp_files(&tmp_dir, &prefix);
        cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
        Ok(())
    } else {
        remove_task_temp_files(&tmp_dir, &prefix);
        cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
        let tail = stderr_lines
            .into_iter()
            .rev()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        Err(AppError::Process(if tail.is_empty() {
            "FFmpeg failed while embedding subtitles".to_string()
        } else {
            format!("FFmpeg failed while embedding subtitles: {tail}")
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ffmpeg_progress_detail_should_calculate_percentage_from_time() {
        let line =
            "frame=  120 fps= 30 q=-1.0 size= 1024kB time=00:01:30.50 bitrate=100k speed=2.0x";
        let (pct, detail) = parse_ffmpeg_progress_detail(line, 180).unwrap();
        assert_eq!(pct, 50);
        assert_eq!(detail, "2.0x · 45s left");
    }

    #[test]
    fn parse_ffmpeg_progress_detail_should_ignore_non_frame_lines() {
        assert_eq!(parse_ffmpeg_progress_detail("Input #0, dash", 180), None);
    }

    #[test]
    fn build_ffmpeg_args_handles_containers_and_audio() {
        let mkv = build_ffmpeg_args("https://example.com/mpd", "/tmp/out.mkv", OutputFormat::Mkv);
        assert!(mkv.windows(2).any(|w| w == ["-c", "copy"]));

        let mp3 = build_ffmpeg_args("https://example.com/mpd", "/tmp/out.mp3", OutputFormat::Mp3);
        assert!(mp3.contains(&"-vn".to_string()));
        assert!(mp3.windows(2).any(|w| w == ["-c:a", "libmp3lame"]));

        let webm = build_ffmpeg_args(
            "https://example.com/mpd",
            "/tmp/out.webm",
            OutputFormat::Webm,
        );
        assert!(webm.windows(2).any(|w| w == ["-c:v", "libvpx-vp9"]));
    }

    #[test]
    fn build_embed_subtitle_args_configures_codecs_maps_and_metadata() {
        let mp4 = build_embed_subtitle_args(
            "/tmp/video.mp4",
            "/tmp/subs.srt",
            "/tmp/out.mp4",
            OutputFormat::Mp4,
            SubtitleMetadata {
                language_tag: Some("en-US"),
                display_name: Some("English"),
            },
        )
        .unwrap();
        assert!(mp4.windows(2).any(|w| w == ["-map", "0:v"]));
        assert!(mp4.windows(2).any(|w| w == ["-map", "0:a?"]));
        assert!(mp4.windows(2).any(|w| w == ["-map", "1:0"]));
        assert!(mp4.windows(2).any(|w| w == ["-c:s", "mov_text"]));
        assert!(
            mp4.windows(2)
                .any(|w| w == ["-metadata:s:s:0", "language=eng"])
        );
        assert!(
            mp4.windows(2)
                .any(|w| w == ["-metadata:s:s:0", "title=English"])
        );

        let mkv = build_embed_subtitle_args(
            "/tmp/video.mkv",
            "/tmp/subs.srt",
            "/tmp/out.mkv",
            OutputFormat::Mkv,
            SubtitleMetadata::default(),
        )
        .unwrap();
        assert!(mkv.windows(2).any(|w| w == ["-c:s", "srt"]));

        assert!(
            build_embed_subtitle_args(
                "/tmp/video.avi",
                "/tmp/subs.srt",
                "/tmp/out.avi",
                OutputFormat::Avi,
                SubtitleMetadata::default(),
            )
            .is_none()
        );
    }

    #[test]
    fn subtitle_mux_temp_prefix_does_not_collide_with_staged_subtitle_file() {
        let dir = std::env::temp_dir().join(format!("spout-sub-prefix-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let staged_sub = dir.join(format!("{}sub_subs.srt", task_temp_prefix(42)));
        let stale_mux = dir.join(format!("{}sub_mux_video.mp4", task_temp_prefix(42)));
        std::fs::write(&staged_sub, b"1\n00:00:00,000 --> 00:00:01,000\nHi\n\n").unwrap();
        std::fs::write(&stale_mux, b"stale").unwrap();

        let mux_prefix = format!("{}sub_mux_", task_temp_prefix(42));
        remove_task_temp_files(&dir, &mux_prefix);

        assert!(staged_sub.exists());
        assert!(!stale_mux.exists());

        let cleanup_prefix = format!("{}sub_", task_temp_prefix(42));
        remove_task_temp_files(&dir, &cleanup_prefix);
        assert!(!staged_sub.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
