pub mod dash;
pub mod ffmpeg;
pub mod http_file;
pub mod manager;
pub mod mpd;
pub mod ytdlp;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use crate::state::{OutputFormat, RuntimeTaskSnapshot};

pub const DEFAULT_TEMP_DIR_NAME: &str = "spoutTmp";

/// Resolves once `rx` becomes `true`, or pends forever if the sender is dropped.
pub async fn wait_for_cancel(rx: &mut tokio::sync::watch::Receiver<bool>) {
    if *rx.borrow_and_update() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

/// Resolves the single shared temp folder (`<out_dir>/spoutTmp` or custom override)
/// and returns `(path, is_managed_default)`.
pub fn resolve_temp_dir(out_dir: &Path, configured_tmp: &str) -> (PathBuf, bool) {
    let trimmed = configured_tmp.trim();
    if trimmed.is_empty() {
        return (out_dir.join(DEFAULT_TEMP_DIR_NAME), true);
    }
    let candidate = PathBuf::from(trimmed);
    if !candidate.is_absolute()
        || candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return (out_dir.join(DEFAULT_TEMP_DIR_NAME), true);
    }
    (candidate, false)
}

pub fn task_temp_prefix(task_id: u64) -> String {
    format!("spout_{task_id}_")
}

pub fn remove_task_temp_files(tmp_dir: &Path, prefix: &str) {
    let Ok(entries) = std::fs::read_dir(tmp_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with(prefix)
        {
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

pub fn cleanup_empty_managed_tmp(tmp_dir: &Path, is_managed_default: bool) {
    if is_managed_default {
        let _ = std::fs::remove_dir(tmp_dir);
    }
}

pub fn move_file_with_fallback(src: &Path, dst: &Path) -> std::io::Result<()> {
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    std::fs::copy(src, dst)?;
    let _ = std::fs::remove_file(src);
    Ok(())
}

pub struct DownloadTarget<'a> {
    pub task_id: u64,
    pub media_url: &'a str,
    pub out_file: &'a str,
    pub format: OutputFormat,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub enum DownloadEvent {
    #[serde(rename_all = "camelCase")]
    Extracting { id: u64, detail: String },
    #[serde(rename_all = "camelCase")]
    Metadata { id: u64, title: String },
    #[serde(rename_all = "camelCase")]
    Started { id: u64, output_path: String },
    #[serde(rename_all = "camelCase")]
    Progress {
        id: u64,
        percent: u8,
        detail: String,
    },
    #[serde(rename_all = "camelCase")]
    Completed { id: u64, output_path: String },
    #[serde(rename_all = "camelCase")]
    Warning { id: u64, warning: String },
    #[serde(rename_all = "camelCase")]
    Failed { id: u64, error: String },
    #[serde(rename_all = "camelCase")]
    AuthClosed { id: u64, error: String },
    #[serde(rename_all = "camelCase")]
    AccessDenied { id: u64, error: String },
    #[serde(rename_all = "camelCase")]
    Stopped { id: u64 },
}

pub fn emit_download_event(
    app: &AppHandle,
    runtime_tasks: &Mutex<HashMap<u64, RuntimeTaskSnapshot>>,
    ev: DownloadEvent,
) {
    if let Ok(mut map) = runtime_tasks.lock() {
        match &ev {
            DownloadEvent::Extracting { id, detail } => {
                if let Some(t) = map.get_mut(id) {
                    t.status = "extracting".to_string();
                    t.detail.clone_from(detail);
                }
            }
            DownloadEvent::Metadata { id, title } => {
                if let Some(t) = map.get_mut(id) {
                    t.title.clone_from(title);
                }
            }
            DownloadEvent::Started { id, output_path } => {
                if let Some(t) = map.get_mut(id) {
                    t.status = "downloading".to_string();
                    t.output_path.clone_from(output_path);
                }
            }
            DownloadEvent::Progress {
                id,
                percent,
                detail,
            } => {
                if let Some(t) = map.get_mut(id) {
                    t.status = "downloading".to_string();
                    t.progress = *percent;
                    t.detail.clone_from(detail);
                }
            }
            DownloadEvent::Completed { id, output_path } => {
                if let Some(t) = map.get_mut(id) {
                    t.status = "completed".to_string();
                    t.progress = 100;
                    t.detail.clear();
                    t.output_path.clone_from(output_path);
                }
            }
            DownloadEvent::Warning { id, warning } => {
                if let Some(t) = map.get_mut(id) {
                    if t.warning.is_empty() {
                        t.warning.clone_from(warning);
                    } else if !t.warning.contains(warning.as_str()) {
                        t.warning.push_str("; ");
                        t.warning.push_str(warning);
                    }
                }
            }
            DownloadEvent::Failed { id, error } => {
                if let Some(t) = map.get_mut(id) {
                    t.status = "failed".to_string();
                    t.progress = 0;
                    t.detail.clear();
                    t.error.clone_from(error);
                }
            }
            DownloadEvent::AuthClosed { id, error } => {
                if let Some(t) = map.get_mut(id) {
                    t.status = "stopped".to_string();
                    t.progress = 0;
                    t.detail.clear();
                    t.error.clone_from(error);
                }
            }
            DownloadEvent::AccessDenied { id, error } => {
                if let Some(t) = map.get_mut(id) {
                    t.status = "failed".to_string();
                    t.progress = 0;
                    t.detail.clear();
                    t.error.clone_from(error);
                }
            }
            DownloadEvent::Stopped { id } => {
                if let Some(t) = map.get_mut(id) {
                    t.status = "stopped".to_string();
                    t.progress = 0;
                    t.detail.clear();
                }
            }
        }
    }
    let _ = app.emit("download-event", &ev);
}

pub(crate) fn format_bytes(bytes: f64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    if bytes >= GB {
        format!("{:.2} GB", bytes / GB)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes / MB)
    } else if bytes >= KB {
        format!("{:.0} KB", bytes / KB)
    } else {
        format!("{:.0} B", bytes.max(0.0))
    }
}

pub(crate) fn format_remaining(secs: f64) -> Option<String> {
    if !secs.is_finite() || secs < 0.0 {
        return None;
    }
    let total = secs.round() as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let rem_secs = total % 60;
    if hours > 0 {
        Some(format!("{hours}h {mins:02}m left"))
    } else if mins > 0 {
        Some(format!("{mins}m {rem_secs:02}s left"))
    } else {
        Some(format!("{rem_secs}s left"))
    }
}

pub(crate) fn format_progress_detail(
    stage: Option<&str>,
    transferred: Option<&str>,
    speed: Option<&str>,
    eta: Option<&str>,
) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(4);
    for candidate in [stage, transferred, speed, eta].into_iter().flatten() {
        let trimmed = candidate.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed);
        }
    }
    if parts.is_empty() {
        "Downloading".to_string()
    } else {
        parts.join(" · ")
    }
}

/// Reads the next chunk terminated by either `\r` or `\n` so CLI tools updating progress in-place
/// (such as `yt-dlp` and `ffmpeg`) stream updates immediately instead of buffering until exit.
pub async fn next_cr_or_lf_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    buf: &mut Vec<u8>,
) -> std::io::Result<Option<String>> {
    loop {
        buf.clear();
        let bytes = reader.fill_buf().await?;
        if bytes.is_empty() {
            return Ok(None);
        }

        if let Some(pos) = bytes.iter().position(|&b| b == b'\n' || b == b'\r') {
            buf.extend_from_slice(&bytes[..pos]);
            reader.consume(pos + 1);
            let line = String::from_utf8_lossy(buf).trim().to_string();
            if line.is_empty() {
                continue;
            }
            return Ok(Some(line));
        }

        let mut accum = Vec::new();
        loop {
            let chunk = reader.fill_buf().await?;
            if chunk.is_empty() {
                if accum.is_empty() {
                    return Ok(None);
                }
                let line = String::from_utf8_lossy(&accum).trim().to_string();
                return Ok((!line.is_empty()).then_some(line));
            }
            if let Some(pos) = chunk.iter().position(|&b| b == b'\n' || b == b'\r') {
                accum.extend_from_slice(&chunk[..pos]);
                reader.consume(pos + 1);
                let line = String::from_utf8_lossy(&accum).trim().to_string();
                if line.is_empty() {
                    break;
                }
                return Ok(Some(line));
            }
            accum.extend_from_slice(chunk);
            let len = chunk.len();
            reader.consume(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::PathBuf;

    use tokio::io::BufReader;

    use super::{
        cleanup_empty_managed_tmp, next_cr_or_lf_line, remove_task_temp_files, resolve_temp_dir,
        task_temp_prefix,
    };

    #[test]
    fn resolve_temp_dir_should_use_single_default_or_custom_folder() {
        let out_dir = PathBuf::from("/downloads/Spout Downloads");
        assert_eq!(
            resolve_temp_dir(&out_dir, ""),
            (PathBuf::from("/downloads/Spout Downloads/spoutTmp"), true)
        );
        assert_eq!(
            resolve_temp_dir(&out_dir, "  /fast-ssd/spout-tmp  "),
            (PathBuf::from("/fast-ssd/spout-tmp"), false)
        );
        assert_eq!(
            resolve_temp_dir(&out_dir, "../escape"),
            (PathBuf::from("/downloads/Spout Downloads/spoutTmp"), true)
        );
    }

    #[test]
    fn remove_task_temp_files_only_removes_matching_task_prefix() {
        let dir = std::env::temp_dir().join(format!("spout-tmp-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let prefix1 = task_temp_prefix(1);
        let prefix12 = task_temp_prefix(12);
        std::fs::write(dir.join(format!("{prefix1}video.mp4.part")), b"a").unwrap();
        std::fs::write(dir.join(format!("{prefix12}video.mp4.part")), b"b").unwrap();

        remove_task_temp_files(&dir, &prefix1);
        assert!(!dir.join(format!("{prefix1}video.mp4.part")).exists());
        assert!(dir.join(format!("{prefix12}video.mp4.part")).exists());

        cleanup_empty_managed_tmp(&dir, true);
        assert!(dir.exists());

        remove_task_temp_files(&dir, &prefix12);
        cleanup_empty_managed_tmp(&dir, true);
        assert!(!dir.exists());
    }

    #[tokio::test]
    async fn next_cr_or_lf_line_should_split_carriage_returns_and_crlf() {
        let input = b"[download] 10.0%\r[download] 50.0%\r\n[Merger] Done\n";
        let mut reader = BufReader::new(Cursor::new(input.as_slice()));
        let mut buf = Vec::new();

        assert_eq!(
            next_cr_or_lf_line(&mut reader, &mut buf).await.unwrap(),
            Some("[download] 10.0%".to_string())
        );
        assert_eq!(
            next_cr_or_lf_line(&mut reader, &mut buf).await.unwrap(),
            Some("[download] 50.0%".to_string())
        );
        assert_eq!(
            next_cr_or_lf_line(&mut reader, &mut buf).await.unwrap(),
            Some("[Merger] Done".to_string())
        );
        assert_eq!(
            next_cr_or_lf_line(&mut reader, &mut buf).await.unwrap(),
            None
        );
    }

    #[test]
    fn format_progress_detail_builds_consistent_segments() {
        assert_eq!(
            super::format_progress_detail(None, Some("12.4 MB"), Some("4.8 MB/s"), Some("3s left")),
            "12.4 MB · 4.8 MB/s · 3s left"
        );
        assert_eq!(
            super::format_progress_detail(Some("Audio"), None, Some("200 KB/s"), Some("2s left")),
            "Audio · 200 KB/s · 2s left"
        );
        assert_eq!(
            super::format_progress_detail(None, None, None, None),
            "Downloading"
        );
    }
}
