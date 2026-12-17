use serde::Serialize;
use tauri::AppHandle;

use crate::download::manager::default_output_dir;
use crate::sharepoint::chromium::probe_browser;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DependencyStatus {
    pub ffmpeg_ok: bool,
    pub ytdlp_ok: bool,
    pub browser_ok: bool,
    pub ffmpeg_version: String,
    pub ytdlp_version: String,
    pub browser_version: String,
}

fn probe_binary(custom_path: &str, default_bin: &str, args: &[&str]) -> (bool, String) {
    let bin = crate::resolve_tool_binary(custom_path, default_bin);

    match crate::std_command(&bin).args(args).output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("available")
                .to_string();
            (true, text)
        }
        _ => (false, String::new()),
    }
}

#[tauri::command]
pub async fn check_dependencies(
    ffmpeg_path: Option<String>,
    ytdlp_path: Option<String>,
    browser_path: Option<String>,
) -> Result<DependencyStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (ffmpeg_ok, ffmpeg_version) = probe_binary(
            ffmpeg_path.as_deref().unwrap_or_default(),
            "ffmpeg",
            &["-version"],
        );
        let (ytdlp_ok, ytdlp_version) = probe_binary(
            ytdlp_path.as_deref().unwrap_or_default(),
            "yt-dlp",
            &["--version"],
        );
        let (browser_ok, browser_version) =
            probe_browser(browser_path.as_deref().unwrap_or_default());

        DependencyStatus {
            ffmpeg_ok,
            ytdlp_ok,
            browser_ok,
            ffmpeg_version,
            ytdlp_version,
            browser_version,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_default_downloads_dir(app: AppHandle) -> Result<String, String> {
    default_output_dir(&app).map(|p| p.to_string_lossy().into_owned())
}
