use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, Manager};

use crate::download::dash::run_dash_download;
use crate::download::ffmpeg::{SubtitleMetadata, embed_subtitle_file, run_ffmpeg_download};
use crate::download::http_file::run_http_file_download;
use crate::download::ytdlp::{format_bytes, run_ytdlp_download};
use crate::download::{
    DownloadEvent, DownloadTarget, cleanup_empty_managed_tmp, emit_download_event,
    move_file_with_fallback, remove_task_temp_files, resolve_temp_dir, task_temp_prefix,
    wait_for_cancel,
};
use crate::error::AppError;
use crate::sharepoint::extractor_window::{ExtractOptions, extract_video_data};
use crate::sharepoint::transcripts::{
    TranscriptPayload, TranscriptRenderOptions, has_cues, render_grouped_txt, render_json,
    render_srt, render_vtt,
};
use crate::state::{
    AppSettings, AppState, ConflictMode, DownloaderKind, FileConflictDecision, FileConflictPrompt,
    OutputFormat, SubtitleMode,
};

pub const DEFAULT_DOWNLOAD_SUBDIR: &str = "Spout Downloads";

pub fn default_output_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .download_dir()
        .map_err(|e| e.to_string())?
        .join(DEFAULT_DOWNLOAD_SUBDIR))
}

pub fn resolve_output_dir(app: &AppHandle, configured: &str) -> Result<PathBuf, String> {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        default_output_dir(app)
    } else {
        let candidate = PathBuf::from(trimmed);
        if !candidate.is_absolute()
            || candidate
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("Output directory must be an absolute path without '..'".to_string());
        }
        Ok(candidate)
    }
}

pub fn extract_explicit_format(title: &str) -> Option<OutputFormat> {
    let trimmed = title.trim();
    let (_, ext) = trimmed.rsplit_once('.')?;
    OutputFormat::from_extension(ext)
}

pub fn sanitize_file_stem(title: &str) -> String {
    let trimmed = title.trim();
    // Strip only a trailing known container/audio extension so dotted names like `v1.2` are preserved.
    let raw_stem = match trimmed.rsplit_once('.') {
        Some((stem, ext)) if OutputFormat::from_extension(ext).is_some() => stem.trim(),
        _ => trimmed,
    };

    let stem = if raw_stem.is_empty() || raw_stem.chars().all(|c| c == '.') {
        "spoutVideo"
    } else {
        raw_stem
    };

    stem.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect()
}

pub fn base_output_path(out_dir: &Path, title: &str, format: OutputFormat) -> PathBuf {
    let sanitized = sanitize_file_stem(title);
    out_dir.join(format!("{sanitized}.{}", format.extension()))
}

fn is_output_path_in_use(state: &AppState, task_id: u64, candidate: &Path) -> bool {
    let target = candidate.to_string_lossy();
    state.runtime_tasks.lock().is_ok_and(|map| {
        map.iter().any(|(&id, task)| {
            id != task_id
                && (task.status == "extracting" || task.status == "downloading")
                && task.output_path == target
        })
    })
}

fn make_unique_output_path_with_state(
    out_dir: &Path,
    title: &str,
    format: OutputFormat,
    state: Option<&AppState>,
    task_id: u64,
) -> PathBuf {
    let sanitized = sanitize_file_stem(title);
    let ext = format.extension();
    let mut candidate = out_dir.join(format!("{sanitized}.{ext}"));
    let mut idx = 1usize;
    while candidate.exists()
        || state.is_some_and(|st| is_output_path_in_use(st, task_id, &candidate))
    {
        candidate = out_dir.join(format!("{sanitized}_{idx}.{ext}"));
        idx += 1;
    }
    candidate
}

pub fn make_unique_output_path(out_dir: &Path, title: &str, format: OutputFormat) -> PathBuf {
    make_unique_output_path_with_state(out_dir, title, format, None, 0)
}

fn set_task_output_path(state: &AppState, task_id: u64, path: &Path) {
    let path_str = path.to_string_lossy().into_owned();
    if let Ok(mut map) = state.runtime_tasks.lock()
        && let Some(task) = map.get_mut(&task_id)
    {
        task.output_path = path_str;
    }
}

fn pick_unique_output(
    state: &AppState,
    task_id: u64,
    out_dir: &Path,
    title: &str,
    format: OutputFormat,
) -> (PathBuf, String, OutputFormat) {
    let final_path =
        make_unique_output_path_with_state(out_dir, title, format, Some(state), task_id);
    let chosen_stem = final_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(title)
        .to_string();
    set_task_output_path(state, task_id, &final_path);
    (final_path, chosen_stem, format)
}

struct TargetPathRequest<'a> {
    out_dir: &'a Path,
    initial_title: &'a str,
    initial_format: OutputFormat,
    conflict_mode: ConflictMode,
}

async fn resolve_target_output_path(
    app: &AppHandle,
    state: &AppState,
    task_id: u64,
    req: TargetPathRequest<'_>,
    cancel_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> Option<(PathBuf, String, OutputFormat)> {
    let TargetPathRequest {
        out_dir,
        initial_title,
        initial_format,
        conflict_mode,
    } = req;
    let _prompt_guard = tokio::select! {
        biased;
        () = wait_for_cancel(cancel_rx) => return None,
        guard = state.conflict_prompt_lock.lock() => guard,
    };
    let effective_conflict_mode = state
        .settings
        .lock()
        .map(|s| s.conflict_mode)
        .unwrap_or(conflict_mode);
    let mut current_title = initial_title.to_string();
    let mut current_format = initial_format;

    loop {
        if *cancel_rx.borrow() {
            return None;
        }
        let ext = current_format.extension();
        let base = base_output_path(out_dir, &current_title, current_format);
        let in_use = is_output_path_in_use(state, task_id, &base);
        if !base.exists() && !in_use {
            set_task_output_path(state, task_id, &base);
            return Some((base, current_title, current_format));
        }

        match effective_conflict_mode {
            ConflictMode::Rename => {
                return Some(pick_unique_output(
                    state,
                    task_id,
                    out_dir,
                    &current_title,
                    current_format,
                ));
            }
            ConflictMode::Overwrite if !in_use => {
                if *cancel_rx.borrow() {
                    return None;
                }
                if base.exists() {
                    let _ = std::fs::remove_file(&base);
                }
                set_task_output_path(state, task_id, &base);
                return Some((base, current_title, current_format));
            }
            ConflictMode::Overwrite => {
                return Some(pick_unique_output(
                    state,
                    task_id,
                    out_dir,
                    &current_title,
                    current_format,
                ));
            }
            ConflictMode::Ask => {}
        }

        let suggested_path = make_unique_output_path_with_state(
            out_dir,
            &current_title,
            current_format,
            Some(state),
            task_id,
        );
        let fallback_name = format!("file.{ext}");
        let fallback_suggested = format!("file_1.{ext}");
        let filename = base
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&fallback_name)
            .to_string();
        let suggested_name = suggested_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&fallback_suggested)
            .to_string();

        let prompt = FileConflictPrompt {
            task_id,
            filename,
            existing_path: base.to_string_lossy().into_owned(),
            suggested_name,
            directory: out_dir.to_string_lossy().into_owned(),
        };

        let (tx, rx) = tokio::sync::oneshot::channel();
        if let Ok(mut map) = state.pending_conflicts.lock() {
            map.insert(task_id, tx);
        }
        if let Ok(mut active) = state.active_conflicts.lock() {
            active.insert(task_id, prompt.clone());
        }

        state.upsert_task_status(
            task_id,
            Some(&current_title),
            "Conflict",
            0,
            "File already exists",
        );
        emit_download_event(
            app,
            &state.runtime_tasks,
            DownloadEvent::Extracting {
                id: task_id,
                detail: "Waiting for filename choice".to_string(),
            },
        );
        let _ = app.emit("file-conflict", &prompt);

        let decision = tokio::select! {
            biased;
            () = wait_for_cancel(cancel_rx) => Ok(FileConflictDecision::Cancel),
            res = rx => res,
        };
        state.clear_conflict(task_id);

        match decision {
            Ok(FileConflictDecision::Overwrite) if !in_use => {
                if base.exists() {
                    let _ = std::fs::remove_file(&base);
                }
                set_task_output_path(state, task_id, &base);
                return Some((base, current_title, current_format));
            }
            Ok(FileConflictDecision::Overwrite) => {
                // Another active download is currently writing to `base`; fall back to loop / unique name.
                continue;
            }
            Ok(FileConflictDecision::Increment) => {
                return Some(pick_unique_output(
                    state,
                    task_id,
                    out_dir,
                    &current_title,
                    current_format,
                ));
            }
            Ok(FileConflictDecision::Custom { name }) => {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    if !current_format.is_document()
                        && let Some(explicit_fmt) = extract_explicit_format(trimmed)
                    {
                        current_format = explicit_fmt;
                    }
                    current_title = sanitize_file_stem(trimmed);
                }
            }
            Ok(FileConflictDecision::Cancel) | Err(_) => return None,
        }
    }
}

struct TaskCancelGuard<'a> {
    state: &'a AppState,
    task_id: u64,
    sender: tokio::sync::watch::Sender<bool>,
}

impl Drop for TaskCancelGuard<'_> {
    fn drop(&mut self) {
        self.state
            .clear_task_cancel_if_matches(self.task_id, &self.sender);
    }
}

fn render_transcript_for_format(
    transcript: &TranscriptPayload,
    format: OutputFormat,
    settings: &AppSettings,
) -> Result<String, AppError> {
    let opts = TranscriptRenderOptions {
        speaker_names: settings.transcript_speaker_names,
        grouped_timestamps: settings.transcript_grouped_timestamps,
    };
    match format {
        OutputFormat::Vtt => render_vtt(transcript, opts),
        OutputFormat::Srt => render_srt(transcript, opts),
        OutputFormat::Txt => render_grouped_txt(transcript, opts),
        OutputFormat::Json => render_json(transcript),
        _ => render_vtt(transcript, opts),
    }
}

fn write_transcript_file_to_path(
    settings: &AppSettings,
    task_id: u64,
    out_file: &Path,
    content: &str,
) -> Result<(), AppError> {
    let out_dir = out_file.parent().unwrap_or_else(|| Path::new("."));
    let filename = out_file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("transcript.vtt");
    let (tmp_dir, is_managed_default) = resolve_temp_dir(out_dir, &settings.ytdlp_tmp_out);
    std::fs::create_dir_all(&tmp_dir)?;
    let prefix = format!("{}tr_", task_temp_prefix(task_id));
    remove_task_temp_files(&tmp_dir, &prefix);
    let tmp_path = tmp_dir.join(format!("{prefix}{filename}"));
    std::fs::write(&tmp_path, content.as_bytes())?;
    move_file_with_fallback(&tmp_path, out_file)?;
    remove_task_temp_files(&tmp_dir, &prefix);
    cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
    Ok(())
}

fn emit_task_warning(
    app: &AppHandle,
    state: &AppState,
    task_id: u64,
    warning: impl Into<String>,
    log_warning: bool,
) {
    let warning = warning.into();
    if log_warning {
        state.logger.warn(format!("[task:{task_id}] {warning}"));
    }
    emit_download_event(
        app,
        &state.runtime_tasks,
        DownloadEvent::Warning {
            id: task_id,
            warning,
        },
    );
}

async fn embed_transcript_subtitles(
    state: &AppState,
    settings: &AppSettings,
    out_file: &Path,
    tr: &TranscriptPayload,
    target_format: OutputFormat,
    task_id: u64,
    app: &AppHandle,
) -> Result<Option<String>, AppError> {
    let embed_fmt = match target_format {
        OutputFormat::Webm => OutputFormat::Vtt,
        OutputFormat::Mp4 | OutputFormat::Mov | OutputFormat::Mkv => OutputFormat::Srt,
        _ => {
            return Ok(Some(format!(
                "Subtitles were not embedded because .{} does not support embedded captions",
                target_format.extension()
            )));
        }
    };
    if !has_cues(tr)? {
        return Ok(Some(
            "Transcript had no cues; no subtitles were embedded".to_string(),
        ));
    }
    let rendered = render_transcript_for_format(tr, embed_fmt, settings)?;
    if rendered.trim().is_empty() {
        return Ok(Some(
            "Transcript was empty; no subtitles were embedded".to_string(),
        ));
    }
    let out_dir = out_file.parent().unwrap_or_else(|| Path::new("."));
    let (tmp_dir, is_managed_default) = resolve_temp_dir(out_dir, &settings.ytdlp_tmp_out);
    std::fs::create_dir_all(&tmp_dir)?;
    let prefix = format!("{}sub_", task_temp_prefix(task_id));
    remove_task_temp_files(&tmp_dir, &prefix);
    let sub_path = tmp_dir.join(format!("{prefix}subs.{}", embed_fmt.extension()));
    std::fs::write(&sub_path, rendered.as_bytes())?;

    emit_download_event(
        app,
        &state.runtime_tasks,
        DownloadEvent::Progress {
            id: task_id,
            percent: 98,
            detail: "Embedding subtitles".to_string(),
        },
    );
    let res = embed_subtitle_file(
        state,
        settings,
        out_file,
        &sub_path,
        target_format,
        SubtitleMetadata {
            language_tag: tr.language_tag.as_deref(),
            display_name: tr.display_name.as_deref(),
        },
        task_id,
    )
    .await;
    remove_task_temp_files(&tmp_dir, &prefix);
    cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);
    res?;
    state.logger.info(format!(
        "[task:{task_id}] Embedded {} subtitle track into {}",
        embed_fmt.extension(),
        out_file.display()
    ));
    Ok(None)
}

fn is_tool_missing_error(err: &AppError) -> bool {
    match err {
        AppError::Process(msg) => {
            let lower = msg.to_ascii_lowercase();
            lower.contains("no such file or directory")
                || lower.contains("not found")
                || lower.contains("cannot find the file")
                || lower.contains("failed to launch")
        }
        _ => false,
    }
}

fn is_non_retriable_auto_error(err: &AppError) -> bool {
    match err {
        AppError::Aborted | AppError::AuthWindowClosed | AppError::AccessDenied(_) => true,
        AppError::Extraction(msg) => {
            let lower = msg.to_ascii_lowercase();
            lower.contains("drm-protected")
                || lower.contains("html instead of")
                || lower.contains("access denied")
        }
        AppError::Process(msg) => {
            let lower = msg.to_ascii_lowercase();
            lower.contains("http 401")
                || lower.contains("http error 401")
                || lower.contains("401 unauthorized")
                || lower.contains("http 403")
                || lower.contains("http error 403")
                || lower.contains("403 forbidden")
                || lower.contains("http 404")
                || lower.contains("http error 404")
                || lower.contains("404 not found")
                || lower.contains("http 429")
                || lower.contains("http error 429")
                || lower.contains("too many requests")
                || lower.contains("http 503")
                || lower.contains("http error 503")
                || lower.contains("server too busy")
                || lower.contains("throttle.htm")
                || lower.contains("failed to launch")
                || lower.contains("no such file or directory")
        }
        AppError::InvalidUrl(_)
        | AppError::Http(_)
        | AppError::Xml(_)
        | AppError::Io(_)
        | AppError::Json(_)
        | AppError::Tauri(_) => false,
    }
}

async fn run_auto_video_download(
    state: &AppState,
    settings: &AppSettings,
    ytdlp_settings: &AppSettings,
    direct_fallback: Option<&crate::sharepoint::DirectFallback>,
    target: &DownloadTarget<'_>,
    app: &AppHandle,
) -> Result<(), AppError> {
    let task_id = target.task_id;
    let dash_err = match run_dash_download(state, ytdlp_settings, target, app).await {
        Ok(()) => return Ok(()),
        Err(err) if is_non_retriable_auto_error(&err) => return Err(err),
        Err(err) => err,
    };

    state.logger.warn(format!(
        "[task:{task_id}] Native failed ({dash_err}); retrying with yt-dlp"
    ));
    emit_download_event(
        app,
        &state.runtime_tasks,
        DownloadEvent::Progress {
            id: task_id,
            percent: 0,
            detail: "Retrying with yt-dlp".to_string(),
        },
    );
    let ytdlp_err = match run_ytdlp_download(state, ytdlp_settings, None, target, app).await {
        Ok(()) => return Ok(()),
        Err(err) if is_tool_missing_error(&err) => {
            state.logger.info(format!(
                "[task:{task_id}] yt-dlp not available; skipping to FFmpeg"
            ));
            err
        }
        Err(err) if is_non_retriable_auto_error(&err) => return Err(err),
        Err(err) => err,
    };

    state.logger.warn(format!(
        "[task:{task_id}] yt-dlp failed ({ytdlp_err}); retrying with FFmpeg"
    ));
    emit_download_event(
        app,
        &state.runtime_tasks,
        DownloadEvent::Progress {
            id: task_id,
            percent: 0,
            detail: "Retrying with FFmpeg".to_string(),
        },
    );
    let ffmpeg_err =
        match run_ffmpeg_download(state, &state.http_client, settings, target, app).await {
            Ok(()) => return Ok(()),
            Err(err) if direct_fallback.is_some() && is_tool_missing_error(&err) => {
                state.logger.info(format!(
                    "[task:{task_id}] FFmpeg not available; falling back to direct download"
                ));
                err
            }
            Err(err) if is_non_retriable_auto_error(&err) => return Err(err),
            Err(err) => err,
        };

    if let Some(fb) = direct_fallback {
        state.logger.warn(format!(
            "[task:{task_id}] FFmpeg failed ({ffmpeg_err}); falling back to direct download"
        ));
        emit_download_event(
            app,
            &state.runtime_tasks,
            DownloadEvent::Progress {
                id: task_id,
                percent: 0,
                detail: "Retrying direct download".to_string(),
            },
        );
        let direct_target = DownloadTarget {
            task_id,
            media_url: &fb.media_url,
            out_file: target.out_file,
            format: target.format,
        };
        return match run_ytdlp_download(
            state,
            ytdlp_settings,
            Some(&fb.cookies),
            &direct_target,
            app,
        )
        .await
        {
            Ok(()) => Ok(()),
            Err(AppError::Aborted) => Err(AppError::Aborted),
            Err(direct_err) => Err(AppError::Process(format!(
                "Native: {dash_err} | yt-dlp: {ytdlp_err} | FFmpeg: {ffmpeg_err} | Direct: {direct_err}"
            ))),
        };
    }

    Err(AppError::Process(format!(
        "Native: {dash_err} | yt-dlp: {ytdlp_err} | FFmpeg: {ffmpeg_err}"
    )))
}

pub struct VideoTaskRequest {
    pub task_id: u64,
    pub video_url: String,
    pub custom_title: Option<String>,
    pub output_format: Option<OutputFormat>,
    pub settings: AppSettings,
    pub cancel: (
        tokio::sync::watch::Sender<bool>,
        tokio::sync::watch::Receiver<bool>,
    ),
}

pub async fn execute_video_task(app: &AppHandle, state: &AppState, request: VideoTaskRequest) {
    let VideoTaskRequest {
        task_id,
        video_url,
        custom_title,
        output_format,
        settings,
        cancel: (cancel_tx, mut cancel_rx),
    } = request;
    let settings = settings.normalized();
    let requested_format = output_format
        .or_else(|| custom_title.as_deref().and_then(extract_explicit_format))
        .unwrap_or(settings.output_format);
    let transcript_only = requested_format.is_transcript();
    let fetch_transcript = transcript_only || settings.subtitles != SubtitleMode::Off;
    let cancel_guard = TaskCancelGuard {
        state,
        task_id,
        sender: cancel_tx,
    };

    if *cancel_rx.borrow() {
        state.remove_task_status(task_id);
        emit_download_event(
            app,
            &state.runtime_tasks,
            DownloadEvent::Stopped { id: task_id },
        );
        return;
    }

    state.upsert_task_status(task_id, None, "Loading", 0, "Starting Chromium");
    emit_download_event(
        app,
        &state.runtime_tasks,
        DownloadEvent::Extracting {
            id: task_id,
            detail: "Starting Chromium".to_string(),
        },
    );

    let extract_opts = ExtractOptions {
        prefer_direct: matches!(settings.downloader, DownloaderKind::Direct),
        allow_dash_fallback: true,
        allow_direct_fallback: matches!(settings.downloader, DownloaderKind::Auto),
        capture_direct_fallback: matches!(settings.downloader, DownloaderKind::Auto),
        clean_manifest: settings.clean_manifest,
        keep_auth_window_open: settings.keep_auth_window_open,
        fetch_transcript,
        transcript_only,
    };
    let extracted = match extract_video_data(
        app,
        state,
        &video_url,
        extract_opts,
        &mut cancel_rx,
        |status_msg| {
            state.upsert_task_status(task_id, None, "Loading", 0, status_msg);
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::Extracting {
                    id: task_id,
                    detail: status_msg.to_string(),
                },
            );
        },
    )
    .await
    {
        Ok(v) => v,
        Err(AppError::Aborted) => {
            state.remove_task_status(task_id);
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::Stopped { id: task_id },
            );
            return;
        }
        Err(AppError::AuthWindowClosed) => {
            state.remove_task_status(task_id);
            let msg = AppError::AuthWindowClosed.to_string();
            state.logger.warn(format!("[task:{task_id}] {msg}"));
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::AuthClosed {
                    id: task_id,
                    error: msg,
                },
            );
            return;
        }
        Err(AppError::AccessDenied(msg)) => {
            state.remove_task_status(task_id);
            state
                .logger
                .warn(format!("[task:{task_id}] No access: {msg}"));
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::AccessDenied {
                    id: task_id,
                    error: msg,
                },
            );
            return;
        }
        Err(err) => {
            state.remove_task_status(task_id);
            let msg = err.to_string();
            state
                .logger
                .error(format!("[task:{task_id}] Extraction failed: {msg}"));
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::Failed {
                    id: task_id,
                    error: msg,
                },
            );
            return;
        }
    };

    let override_title = custom_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let resolved_format =
        if let Some(doc_fmt) = extracted.detected_format.filter(|f| f.is_document()) {
            doc_fmt
        } else {
            output_format
                .or_else(|| override_title.as_deref().and_then(extract_explicit_format))
                .unwrap_or(settings.output_format)
        };

    let title = override_title.unwrap_or_else(|| {
        if extracted.title.trim().is_empty() {
            if resolved_format.is_document() {
                format!("spoutDocument{task_id}")
            } else {
                format!("spoutVideo{task_id}")
            }
        } else {
            extracted.title
        }
    });

    state.upsert_task_status(task_id, Some(&title), "Queued", 0, "");
    emit_download_event(
        app,
        &state.runtime_tasks,
        DownloadEvent::Metadata {
            id: task_id,
            title: title.clone(),
        },
    );

    let out_dir = match resolve_output_dir(app, &settings.output_path) {
        Ok(dir) => dir,
        Err(err) => {
            state.remove_task_status(task_id);
            state
                .logger
                .error(format!("[task:{task_id}] Output folder error: {err}"));
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::Failed {
                    id: task_id,
                    error: err,
                },
            );
            return;
        }
    };

    if let Err(err) = std::fs::create_dir_all(&out_dir) {
        state.remove_task_status(task_id);
        let msg = format!("Failed creating output folder {}: {err}", out_dir.display());
        state.logger.error(format!("[task:{task_id}] {msg}"));
        emit_download_event(
            app,
            &state.runtime_tasks,
            DownloadEvent::Failed {
                id: task_id,
                error: msg,
            },
        );
        return;
    }

    let Some((out_file, resolved_title, target_format)) = resolve_target_output_path(
        app,
        state,
        task_id,
        TargetPathRequest {
            out_dir: &out_dir,
            initial_title: &title,
            initial_format: resolved_format,
            conflict_mode: settings.conflict_mode,
        },
        &mut cancel_rx,
    )
    .await
    else {
        state.remove_task_status(task_id);
        emit_download_event(
            app,
            &state.runtime_tasks,
            DownloadEvent::Stopped { id: task_id },
        );
        return;
    };
    if resolved_title != title {
        emit_download_event(
            app,
            &state.runtime_tasks,
            DownloadEvent::Metadata {
                id: task_id,
                title: resolved_title.clone(),
            },
        );
    }
    let out_file_str = out_file.to_string_lossy().into_owned();

    let sem = state.current_semaphore();
    let permit = tokio::select! {
        biased;
        () = wait_for_cancel(&mut cancel_rx) => None,
        p = sem.acquire_owned() => p.ok(),
    };
    let Some(_permit) = permit else {
        state.remove_task_status(task_id);
        let ev = if *cancel_rx.borrow() {
            DownloadEvent::Stopped { id: task_id }
        } else {
            DownloadEvent::Failed {
                id: task_id,
                error: "Download queue semaphore closed".to_string(),
            }
        };
        emit_download_event(app, &state.runtime_tasks, ev);
        return;
    };

    state.upsert_task_status(task_id, Some(&resolved_title), "Downloading", 0, "");
    emit_download_event(
        app,
        &state.runtime_tasks,
        DownloadEvent::Started {
            id: task_id,
            output_path: out_file_str.clone(),
        },
    );
    if let Some(ref warn_msg) = extracted.transcript_warning
        && !target_format.is_transcript()
        && !target_format.is_audio()
        && !target_format.is_document()
    {
        emit_task_warning(app, state, task_id, warn_msg, false);
    }

    let target = DownloadTarget {
        task_id,
        media_url: &extracted.media_url,
        out_file: &out_file_str,
        format: target_format,
    };

    let res = if target_format.is_transcript() {
        match extracted.transcript.as_ref() {
            Some(tr) => match render_transcript_for_format(tr, target_format, &settings).and_then(
                |rendered| {
                    write_transcript_file_to_path(&settings, task_id, &out_file, &rendered)?;
                    Ok(rendered.len())
                },
            ) {
                Ok(byte_len) => {
                    let detail = format_bytes(byte_len as f64);
                    AppState::update_task_progress(&state.active_tasks, task_id, 100, &detail);
                    emit_download_event(
                        app,
                        &state.runtime_tasks,
                        DownloadEvent::Progress {
                            id: task_id,
                            percent: 100,
                            detail,
                        },
                    );
                    Ok(())
                }
                Err(e) => Err(e),
            },
            None => Err(AppError::Extraction(
                "No transcript available for this SharePoint item".to_string(),
            )),
        }
    } else if target_format.is_document() {
        run_http_file_download(
            state,
            &state.http_client,
            &target,
            &extracted.http_headers,
            extracted.expected_size,
            &settings.ytdlp_tmp_out,
            app,
        )
        .await
    } else {
        let mut ytdlp_settings = settings.clone();
        if extracted.transcript.is_some() {
            ytdlp_settings.subtitles = SubtitleMode::Off;
        }
        let mut dl_res = match settings.downloader {
            DownloaderKind::Auto => {
                if extracted.cookies.is_some() {
                    run_ytdlp_download(
                        state,
                        &ytdlp_settings,
                        extracted.cookies.as_ref(),
                        &target,
                        app,
                    )
                    .await
                } else {
                    run_auto_video_download(
                        state,
                        &settings,
                        &ytdlp_settings,
                        extracted.direct_fallback.as_ref(),
                        &target,
                        app,
                    )
                    .await
                }
            }
            DownloaderKind::DashMpd => {
                run_dash_download(state, &ytdlp_settings, &target, app).await
            }
            DownloaderKind::Ffmpeg => {
                run_ffmpeg_download(state, &state.http_client, &settings, &target, app).await
            }
            DownloaderKind::YtDlp | DownloaderKind::Direct => {
                run_ytdlp_download(
                    state,
                    &ytdlp_settings,
                    extracted.cookies.as_ref(),
                    &target,
                    app,
                )
                .await
            }
        };

        if dl_res.is_ok()
            && !target_format.is_audio()
            && let Some(ref tr) = extracted.transcript
        {
            match settings.subtitles {
                SubtitleMode::Save => {
                    let sidecar_fmt = settings.transcript_format.as_output_format();
                    let stem = out_file
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("transcript");
                    let suffix = if matches!(sidecar_fmt, OutputFormat::Txt | OutputFormat::Json) {
                        "_transcript"
                    } else {
                        ""
                    };
                    let sidecar_path =
                        out_dir.join(format!("{stem}{suffix}.{}", sidecar_fmt.extension()));
                    match render_transcript_for_format(tr, sidecar_fmt, &settings).and_then(
                        |text| {
                            write_transcript_file_to_path(&settings, task_id, &sidecar_path, &text)
                        },
                    ) {
                        Ok(()) => state.logger.info(format!(
                            "[task:{task_id}] Saved transcript sidecar: {}",
                            sidecar_path.display()
                        )),
                        Err(e) => emit_task_warning(
                            app,
                            state,
                            task_id,
                            format!("Failed saving transcript sidecar: {e}"),
                            true,
                        ),
                    }
                }
                SubtitleMode::Embed => {
                    match embed_transcript_subtitles(
                        state,
                        &settings,
                        &out_file,
                        tr,
                        target_format,
                        task_id,
                        app,
                    )
                    .await
                    {
                        Ok(None) => {}
                        Ok(Some(warn_msg)) => {
                            emit_task_warning(app, state, task_id, warn_msg, true);
                        }
                        Err(AppError::Aborted) => dl_res = Err(AppError::Aborted),
                        Err(e) => emit_task_warning(
                            app,
                            state,
                            task_id,
                            format!("Failed embedding transcript subtitles: {e}"),
                            true,
                        ),
                    }
                }
                SubtitleMode::Off => {}
            }
        }
        dl_res
    };

    drop(cancel_guard);
    state.remove_task_status(task_id);
    match res {
        Ok(()) => {
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::Completed {
                    id: task_id,
                    output_path: out_file_str,
                },
            );
        }
        Err(AppError::Aborted) => {
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::Stopped { id: task_id },
            );
        }
        Err(err) => {
            let msg = err.to_string();
            state
                .logger
                .error(format!("[task:{task_id}] Download failed: {msg}"));
            emit_download_event(
                app,
                &state.runtime_tasks,
                DownloadEvent::Failed {
                    id: task_id,
                    error: msg,
                },
            );
        }
    }
}

fn abort_download_handle(mut handle: crate::state::ActiveDownloadHandle) {
    handle.aborted.store(true, Ordering::SeqCst);
    if let Some(tx) = handle.cancel_tx.take() {
        let _ = tx.send(());
    }
    #[cfg(target_os = "windows")]
    if let Some(pid) = handle.pid {
        let _ = crate::std_command("taskkill")
            .args(["/PID", &pid.to_string(), "/F", "/T"])
            .spawn();
    }
}

pub fn cancel_task(state: &AppState, task_id: u64) {
    state.trigger_task_cancel(task_id);
    state.resolve_conflict(task_id, FileConflictDecision::Cancel);
    if let Ok(mut map) = state.active_downloads.lock()
        && let Some(handle) = map.remove(&task_id)
    {
        abort_download_handle(handle);
    }
}

pub fn cancel_all_tasks(state: &AppState) {
    state.trigger_all_task_cancels();
    let conflict_ids: Vec<u64> = state
        .pending_conflicts
        .lock()
        .map(|m| m.keys().copied().collect())
        .unwrap_or_default();
    for id in conflict_ids {
        state.resolve_conflict(id, FileConflictDecision::Cancel);
    }
    let handles: Vec<_> = state
        .active_downloads
        .lock()
        .map(|mut m| m.drain().map(|(_, h)| h).collect())
        .unwrap_or_default();
    for handle in handles {
        abort_download_handle(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::{extract_explicit_format, is_non_retriable_auto_error, make_unique_output_path};
    use crate::error::AppError;
    use crate::state::OutputFormat;

    #[test]
    fn non_retriable_auto_error_blocks_drm_auth_and_session_html() {
        assert!(is_non_retriable_auto_error(&AppError::Aborted));
        assert!(is_non_retriable_auto_error(&AppError::AccessDenied(
            "No access".to_string()
        )));
        assert!(is_non_retriable_auto_error(&AppError::Extraction(
            "This SharePoint video is DRM-protected".to_string()
        )));
        assert!(is_non_retriable_auto_error(&AppError::Extraction(
            "SharePoint returned HTML instead of DASH manifest".to_string()
        )));
        assert!(is_non_retriable_auto_error(&AppError::Process(
            "DASH manifest HTTP 403".to_string()
        )));
        assert!(is_non_retriable_auto_error(&AppError::Process(
            "yt-dlp failed (1): [generic] Unable to download webpage: HTTP Error 403: Forbidden"
                .to_string()
        )));
        assert!(is_non_retriable_auto_error(&AppError::Process(
            "DASH segment HTTP 429 Too Many Requests after 12 attempt(s)".to_string()
        )));
        assert!(is_non_retriable_auto_error(&AppError::Process(
            "Failed to launch FFmpeg for muxing: No such file or directory".to_string()
        )));
        assert!(is_non_retriable_auto_error(&AppError::Process(
            "DASH manifest HTTP 503".to_string()
        )));
        assert!(is_non_retriable_auto_error(&AppError::Process(
            "SharePoint throttled request (throttle.htm) after 12 attempt(s)".to_string()
        )));
        assert!(!is_non_retriable_auto_error(&AppError::Process(
            "DASH manifest HTTP 502".to_string()
        )));
    }

    #[test]
    fn make_unique_output_path_should_preserve_dotted_names_without_known_extension() {
        let dir = std::env::temp_dir();
        let path = make_unique_output_path(&dir, "01.2 Lecture: Intro?", OutputFormat::Mkv);
        assert_eq!(
            path.file_name().and_then(|s| s.to_str()),
            Some("01.2 Lecture_ Intro_.mkv")
        );
    }

    #[test]
    fn make_unique_output_path_should_strip_case_insensitive_known_suffix() {
        let dir = std::env::temp_dir();
        let path = make_unique_output_path(&dir, "Webinar 01.MP4", OutputFormat::Mov);
        assert_eq!(
            path.file_name().and_then(|s| s.to_str()),
            Some("Webinar 01.mov")
        );
    }

    #[test]
    fn extract_explicit_format_detects_supported_extensions() {
        assert_eq!(extract_explicit_format("clip.MKV"), Some(OutputFormat::Mkv));
        assert_eq!(
            extract_explicit_format("audio.mp3"),
            Some(OutputFormat::Mp3)
        );
        assert_eq!(extract_explicit_format("Module 01.2"), None);
    }

    #[tokio::test]
    async fn cancel_task_should_signal_watch_conflict_and_active_handle() {
        use crate::state::{ActiveDownloadHandle, AppState, FileConflictDecision};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let state = AppState::default();
        let (_cancel_tx, mut cancel_rx) = state.register_task_cancel(7);
        let (conflict_tx, conflict_rx) = tokio::sync::oneshot::channel();
        state
            .pending_conflicts
            .lock()
            .unwrap()
            .insert(7, conflict_tx);
        let aborted = Arc::new(AtomicBool::new(false));
        let (abort_tx, abort_rx) = tokio::sync::oneshot::channel();
        state.active_downloads.lock().unwrap().insert(
            7,
            ActiveDownloadHandle {
                aborted: Arc::clone(&aborted),
                cancel_tx: Some(abort_tx),
                #[cfg(target_os = "windows")]
                pid: None,
            },
        );

        super::cancel_task(&state, 7);

        assert!(*cancel_rx.borrow_and_update());
        assert!(matches!(
            conflict_rx.await.ok(),
            Some(FileConflictDecision::Cancel)
        ));
        assert!(aborted.load(Ordering::SeqCst));
        assert!(abort_rx.await.is_ok());
        assert!(state.active_downloads.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancel_all_tasks_should_abort_every_registered_task() {
        use crate::state::{ActiveDownloadHandle, AppState, FileConflictDecision};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let state = AppState::default();
        let (_tx1, rx1) = state.register_task_cancel(1);
        let (_tx2, rx2) = state.register_task_cancel(2);
        let (ctx1, crx1) = tokio::sync::oneshot::channel();
        let (ctx2, crx2) = tokio::sync::oneshot::channel();
        {
            let mut conflicts = state.pending_conflicts.lock().unwrap();
            conflicts.insert(1, ctx1);
            conflicts.insert(2, ctx2);
        }
        let aborted1 = Arc::new(AtomicBool::new(false));
        let aborted2 = Arc::new(AtomicBool::new(false));
        {
            let mut active = state.active_downloads.lock().unwrap();
            active.insert(
                1,
                ActiveDownloadHandle {
                    aborted: Arc::clone(&aborted1),
                    cancel_tx: None,
                    #[cfg(target_os = "windows")]
                    pid: None,
                },
            );
            active.insert(
                2,
                ActiveDownloadHandle {
                    aborted: Arc::clone(&aborted2),
                    cancel_tx: None,
                    #[cfg(target_os = "windows")]
                    pid: None,
                },
            );
        }

        super::cancel_all_tasks(&state);

        assert!(*rx1.borrow());
        assert!(*rx2.borrow());
        assert!(matches!(
            crx1.await.ok(),
            Some(FileConflictDecision::Cancel)
        ));
        assert!(matches!(
            crx2.await.ok(),
            Some(FileConflictDecision::Cancel)
        ));
        assert!(aborted1.load(Ordering::SeqCst));
        assert!(aborted2.load(Ordering::SeqCst));
        assert!(state.active_downloads.lock().unwrap().is_empty());
    }
}
