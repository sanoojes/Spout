use std::path::Path;

use serde::Serialize;
use tauri::AppHandle;

use crate::download::manager::default_output_dir;
use crate::sharepoint::chromium::{find_in_path, probe_browser, resolve_browser_binary};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DependencyStatus {
    pub ffmpeg_ok: bool,
    pub ytdlp_ok: bool,
    pub browser_ok: bool,
    pub ffmpeg_version: String,
    pub ytdlp_version: String,
    pub browser_version: String,
    pub ffmpeg_path: String,
    pub ytdlp_path: String,
    pub browser_path: String,
}

fn parse_ffmpeg_version(first_line: &str) -> String {
    let trimmed = first_line.trim();
    if let Some(rest) = trimmed.strip_prefix("ffmpeg version ") {
        let token = rest.split_whitespace().next().unwrap_or(rest).trim();
        if !token.is_empty() {
            return token.to_string();
        }
    }
    trimmed.to_string()
}

fn resolve_display_path(custom_path: &str, default_bin: &str) -> String {
    let trimmed = custom_path.trim();
    if !trimmed.is_empty() {
        return Path::new(trimmed).to_string_lossy().into_owned();
    }
    find_in_path(default_bin)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn probe_binary(
    custom_path: &str,
    default_bin: &str,
    args: &[&str],
    parse_version: fn(&str) -> String,
) -> (bool, String, String) {
    let bin = crate::resolve_tool_binary(custom_path, default_bin);
    let resolved_path = resolve_display_path(custom_path, default_bin);

    match crate::std_command(&bin).args(args).output() {
        Ok(out) if out.status.success() => {
            let line = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("Ready")
                .trim()
                .to_string();
            let version = parse_version(&line);
            (true, version, resolved_path)
        }
        _ => (false, String::new(), String::new()),
    }
}

#[tauri::command]
pub async fn check_dependencies(
    ffmpeg_path: Option<String>,
    ytdlp_path: Option<String>,
    browser_path: Option<String>,
) -> Result<DependencyStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (ffmpeg_ok, ffmpeg_version, resolved_ffmpeg) = probe_binary(
            ffmpeg_path.as_deref().unwrap_or_default(),
            "ffmpeg",
            &["-version"],
            parse_ffmpeg_version,
        );
        let (ytdlp_ok, ytdlp_version, resolved_ytdlp) = probe_binary(
            ytdlp_path.as_deref().unwrap_or_default(),
            "yt-dlp",
            &["--version"],
            |s| s.trim().to_string(),
        );
        let browser_arg = browser_path.as_deref().unwrap_or_default();
        let (browser_ok, browser_version) = probe_browser(browser_arg);
        let resolved_browser = if browser_ok {
            resolve_browser_binary(browser_arg)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };

        DependencyStatus {
            ffmpeg_ok,
            ytdlp_ok,
            browser_ok,
            ffmpeg_version,
            ytdlp_version,
            browser_version,
            ffmpeg_path: resolved_ffmpeg,
            ytdlp_path: resolved_ytdlp,
            browser_path: resolved_browser,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_default_downloads_dir(app: AppHandle) -> Result<String, String> {
    default_output_dir(&app).map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::parse_ffmpeg_version;

    #[test]
    fn parse_ffmpeg_version_should_extract_version_token() {
        assert_eq!(
            parse_ffmpeg_version(
                "ffmpeg version n7.1.1-1-gabcdef Copyright (c) 2000-2025 the FFmpeg developers"
            ),
            "n7.1.1-1-gabcdef"
        );
        assert_eq!(
            parse_ffmpeg_version("ffmpeg version 6.1.1 Copyright (c) 2000-2023"),
            "6.1.1"
        );
        assert_eq!(parse_ffmpeg_version("7.0"), "7.0");
    }
}
