use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::Client;
use tauri::AppHandle;
use tokio::io::AsyncWriteExt;
use tokio::time::Instant;

use crate::download::ytdlp::{format_bytes, format_remaining};
use crate::download::{
    DownloadEvent, DownloadTarget, cleanup_empty_managed_tmp, emit_download_event,
    format_progress_detail, move_file_with_fallback, remove_task_temp_files, resolve_temp_dir,
    task_temp_prefix,
};
use crate::error::AppError;
use crate::sharepoint::g_file_info::has_pdf_magic;
use crate::state::{ActiveDownloadHandle, AppState, OutputFormat};

const CHROME_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

struct ActiveHttpDownloadGuard<'a> {
    state: &'a AppState,
    task_id: u64,
}

impl Drop for ActiveHttpDownloadGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.state.active_downloads.lock() {
            map.remove(&self.task_id);
        }
    }
}

fn format_http_progress_detail(
    downloaded: u64,
    total: Option<u64>,
    elapsed_secs: f64,
) -> (u8, String) {
    let speed_bps =
        (elapsed_secs > 0.25 && downloaded > 0).then(|| downloaded as f64 / elapsed_secs);
    let speed_text = speed_bps.map(|bps| format!("{}/s", format_bytes(bps)));
    let dl_text = format_bytes(downloaded as f64);

    if let Some(total_bytes) = total.filter(|&t| t > 0) {
        let pct = ((downloaded as f64 / total_bytes as f64) * 100.0)
            .floor()
            .clamp(0.0, 100.0) as u8;
        let eta_text = speed_bps
            .and_then(|bps| format_remaining(total_bytes.saturating_sub(downloaded) as f64 / bps));
        let size_label = if speed_text.is_some() {
            dl_text
        } else {
            format!("{dl_text} / {}", format_bytes(total_bytes as f64))
        };
        let detail = format_progress_detail(
            None,
            Some(&size_label),
            speed_text.as_deref(),
            eta_text.as_deref(),
        );
        (pct, detail)
    } else {
        let detail = format_progress_detail(None, Some(&dl_text), speed_text.as_deref(), None);
        (0, detail)
    }
}

pub async fn run_http_file_download(
    state: &AppState,
    client: &Client,
    target: &DownloadTarget<'_>,
    headers: &[(String, String)],
    expected_size: Option<u64>,
    tmp_dir_setting: &str,
    app: &AppHandle,
) -> Result<(), AppError> {
    if state.is_task_canceled(target.task_id) {
        return Err(AppError::Aborted);
    }

    let aborted = Arc::new(AtomicBool::new(false));
    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel();
    if let Ok(mut map) = state.active_downloads.lock() {
        map.insert(
            target.task_id,
            ActiveDownloadHandle::new(None, Arc::clone(&aborted), Some(cancel_tx)),
        );
    }
    let _guard = ActiveHttpDownloadGuard {
        state,
        task_id: target.task_id,
    };
    if state.is_task_canceled(target.task_id) {
        return Err(AppError::Aborted);
    }

    let mut req = client
        .get(target.media_url)
        .header("User-Agent", CHROME_USER_AGENT)
        .header("Accept", "application/pdf, application/octet-stream, */*");
    for (name, value) in headers {
        req = req.header(name.as_str(), value.as_str());
    }

    state.logger.info(format!(
        "[http:{}] Starting download into {}",
        target.task_id, target.out_file
    ));

    let resp = tokio::select! {
        res = req.send() => res?,
        _ = &mut cancel_rx => {
            aborted.store(true, Ordering::SeqCst);
            return Err(AppError::Aborted);
        }
    };

    if crate::sharepoint::g_file_info::is_throttle_url(resp.url().as_str()) {
        return Err(AppError::Process(
            "SharePoint throttled request (throttle.htm). Try again shortly.".to_string(),
        ));
    }

    if !resp.status().is_success() {
        return Err(AppError::Process(format!(
            "HTTP {} while downloading file",
            resp.status()
        )));
    }

    if let Some(ct) = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("text/html") || lower.contains("application/xhtml") {
            return Err(AppError::Extraction(
                "Server returned HTML instead of the expected file".to_string(),
            ));
        }
    }

    let content_len = resp.content_length();
    let total_bytes = content_len.or(expected_size);
    let out_path = Path::new(target.out_file);
    let out_dir = out_path.parent().unwrap_or_else(|| Path::new("."));
    let filename = out_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    let (tmp_dir, is_managed_default) = resolve_temp_dir(out_dir, tmp_dir_setting);
    tokio::fs::create_dir_all(&tmp_dir).await?;
    let task_prefix = task_temp_prefix(target.task_id);
    remove_task_temp_files(&tmp_dir, &task_prefix);
    let part_path = tmp_dir.join(format!("{task_prefix}{filename}.part"));
    if let Some(parent) = out_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut file = tokio::fs::File::create(&part_path).await?;

    let result: Result<(), AppError> = async {
        let mut resp = resp;
        let mut downloaded: u64 = 0;
        let mut header_buf = Vec::with_capacity(1024);
        let mut verified_pdf = target.format != OutputFormat::Pdf;
        let started = Instant::now();
        let mut last_ui_emit = Instant::now() - Duration::from_secs(1);

        loop {
            let chunk_opt = tokio::select! {
                res = resp.chunk() => res?,
                _ = &mut cancel_rx => {
                    aborted.store(true, Ordering::SeqCst);
                    return Err(AppError::Aborted);
                }
            };
            let Some(chunk) = chunk_opt else {
                break;
            };
            if chunk.is_empty() {
                continue;
            }

            if !verified_pdf {
                let remaining = 1024 - header_buf.len();
                let take = chunk.len().min(remaining);
                header_buf.extend_from_slice(&chunk[..take]);
                if has_pdf_magic(&header_buf) {
                    verified_pdf = true;
                } else if header_buf.len() >= 1024 {
                    return Err(AppError::Extraction(
                        "Downloaded response is not a valid PDF document".to_string(),
                    ));
                }
            }

            file.write_all(&chunk).await?;
            downloaded += chunk.len() as u64;

            let now = Instant::now();
            if now.duration_since(last_ui_emit) >= Duration::from_millis(150) {
                last_ui_emit = now;
                let (pct, detail) = format_http_progress_detail(
                    downloaded,
                    total_bytes,
                    started.elapsed().as_secs_f64(),
                );
                AppState::update_task_progress(&state.active_tasks, target.task_id, pct, &detail);
                emit_download_event(
                    app,
                    &state.runtime_tasks,
                    DownloadEvent::Progress {
                        id: target.task_id,
                        percent: pct,
                        detail,
                    },
                );
            }
        }

        if downloaded == 0 {
            return Err(AppError::Extraction(
                "Downloaded file was empty".to_string(),
            ));
        }
        if let Some(expected) = content_len
            && downloaded < expected
        {
            return Err(AppError::Process(format!(
                "Download interrupted early ({downloaded} of {expected} bytes received)"
            )));
        }
        if !verified_pdf {
            return Err(AppError::Extraction(
                "Downloaded response is not a valid PDF document".to_string(),
            ));
        }

        file.flush().await?;
        drop(file);
        move_file_with_fallback(&part_path, out_path)?;

        let done_detail = format_bytes(downloaded as f64);
        AppState::update_task_progress(&state.active_tasks, target.task_id, 100, &done_detail);
        emit_download_event(
            app,
            &state.runtime_tasks,
            DownloadEvent::Progress {
                id: target.task_id,
                percent: 100,
                detail: done_detail,
            },
        );
        state.logger.info(format!(
            "[http:{}] Completed ({} bytes)",
            target.task_id, downloaded
        ));
        Ok(())
    }
    .await;

    if result.is_err() {
        let _ = tokio::fs::remove_file(&part_path).await;
    }
    cleanup_empty_managed_tmp(&tmp_dir, is_managed_default);

    result
}

#[cfg(test)]
mod tests {
    use super::format_http_progress_detail;

    #[test]
    fn format_http_progress_detail_computes_percentage_from_known_total() {
        let (pct, detail) = format_http_progress_detail(160_900, Some(321_801), 0.1);
        assert_eq!(pct, 49);
        assert!(detail.contains('/'));

        let (pct2, detail2) = format_http_progress_detail(160_900, Some(321_801), 2.0);
        assert_eq!(pct2, 49);
        assert_eq!(detail2, "157 KB · 79 KB/s · 2s left");
    }
}
