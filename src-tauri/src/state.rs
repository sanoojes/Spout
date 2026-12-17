use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex as AsyncMutex, Notify, OnceCell, Semaphore, oneshot, watch};

use crate::logging::AppLogger;
use crate::sharepoint::chromium::ChromiumSession;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DownloaderKind {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "dash-mpd")]
    DashMpd,
    #[serde(rename = "yt-dlp")]
    YtDlp,
    #[serde(rename = "ffmpeg")]
    Ffmpeg,
    #[serde(rename = "direct")]
    Direct,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[default]
    Mp4,
    Mkv,
    Mov,
    Webm,
    Avi,
    Flv,
    M4a,
    Mp3,
    Pdf,
    Vtt,
    Srt,
    Txt,
    Json,
}

impl OutputFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Mov => "mov",
            Self::Webm => "webm",
            Self::Avi => "avi",
            Self::Flv => "flv",
            Self::M4a => "m4a",
            Self::Mp3 => "mp3",
            Self::Pdf => "pdf",
            Self::Vtt => "vtt",
            Self::Srt => "srt",
            Self::Txt => "txt",
            Self::Json => "json",
        }
    }

    pub fn is_audio(self) -> bool {
        matches!(self, Self::M4a | Self::Mp3)
    }

    pub fn is_document(self) -> bool {
        matches!(self, Self::Pdf)
    }

    pub fn is_transcript(self) -> bool {
        matches!(self, Self::Vtt | Self::Srt | Self::Txt | Self::Json)
    }

    /// Returns true when H.264/AAC source streams must be transcoded rather than stream-copied.
    pub fn needs_transcode(self) -> bool {
        matches!(self, Self::Webm)
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "mp4" => Some(Self::Mp4),
            "mkv" => Some(Self::Mkv),
            "mov" => Some(Self::Mov),
            "webm" => Some(Self::Webm),
            "avi" => Some(Self::Avi),
            "flv" => Some(Self::Flv),
            "m4a" => Some(Self::M4a),
            "mp3" => Some(Self::Mp3),
            "pdf" => Some(Self::Pdf),
            "vtt" => Some(Self::Vtt),
            "srt" => Some(Self::Srt),
            "txt" => Some(Self::Txt),
            "json" => Some(Self::Json),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseWhileDownloading {
    #[default]
    Ask,
    Tray,
    Quit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConflictMode {
    #[default]
    Ask,
    Rename,
    Overwrite,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessDeniedMode {
    #[default]
    Ask,
    Retry,
    Skip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MaxQuality {
    #[default]
    Best,
    #[serde(rename = "1080")]
    P1080,
    #[serde(rename = "720")]
    P720,
    #[serde(rename = "480")]
    P480,
}

impl MaxQuality {
    pub fn max_height(self) -> Option<u16> {
        match self {
            Self::Best => None,
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleMode {
    Off,
    #[default]
    Embed,
    Save,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueLinkDisplay {
    #[default]
    Show,
    Redact,
    Hide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TranscriptSidecarFormat {
    #[default]
    Vtt,
    Srt,
    Txt,
    Json,
}

impl TranscriptSidecarFormat {
    pub fn as_output_format(self) -> OutputFormat {
        match self {
            Self::Vtt => OutputFormat::Vtt,
            Self::Srt => OutputFormat::Srt,
            Self::Txt => OutputFormat::Txt,
            Self::Json => OutputFormat::Json,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub output_path: String,
    pub downloader: DownloaderKind,
    pub output_format: OutputFormat,
    pub max_quality: MaxQuality,
    pub conflict_mode: ConflictMode,
    pub access_denied_mode: AccessDeniedMode,
    pub queue_link_display: QueueLinkDisplay,
    pub subtitles: SubtitleMode,
    pub transcript_format: TranscriptSidecarFormat,
    pub transcript_speaker_names: bool,
    pub transcript_grouped_timestamps: bool,
    pub ytdlp_tmp_out: String,
    pub keep_ytdlp_tmp_on_fail: bool,
    pub ytdlp_n: u8,
    pub force_ipv4: bool,
    pub http_chunk_size_mb: u8,
    pub clean_manifest: bool,
    pub concurrency: u8,
    pub retry_on_fail: bool,
    pub retry_count: u8,
    pub logging: bool,
    pub keep_auth_window_open: bool,
    pub ffmpeg_path: String,
    pub ytdlp_path: String,
    pub browser_path: String,
    pub minimize_to_tray: bool,
    pub close_while_downloading: CloseWhileDownloading,
    pub notify_on_complete: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            output_path: String::new(),
            downloader: DownloaderKind::Auto,
            output_format: OutputFormat::Mp4,
            max_quality: MaxQuality::Best,
            conflict_mode: ConflictMode::Ask,
            access_denied_mode: AccessDeniedMode::Ask,
            queue_link_display: QueueLinkDisplay::Show,
            subtitles: SubtitleMode::Embed,
            transcript_format: TranscriptSidecarFormat::Vtt,
            transcript_speaker_names: false,
            transcript_grouped_timestamps: false,
            ytdlp_tmp_out: String::new(),
            keep_ytdlp_tmp_on_fail: true,
            ytdlp_n: 0,
            force_ipv4: true,
            http_chunk_size_mb: 0,
            clean_manifest: false,
            concurrency: 2,
            retry_on_fail: true,
            retry_count: 3,
            logging: false,
            keep_auth_window_open: true,
            ffmpeg_path: String::new(),
            ytdlp_path: String::new(),
            browser_path: String::new(),
            minimize_to_tray: false,
            close_while_downloading: CloseWhileDownloading::Ask,
            notify_on_complete: true,
        }
    }
}

impl AppSettings {
    pub fn normalized(mut self) -> Self {
        self.ytdlp_n = self.ytdlp_n.min(16);
        self.http_chunk_size_mb = self.http_chunk_size_mb.min(64);
        self.concurrency = self.concurrency.clamp(1, 3);
        self.retry_count = self.retry_count.clamp(1, 4);
        self
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractorPayload {
    pub kind: String,
    pub page_url: String,
    pub transform_url: Option<String>,
    pub download_url: Option<String>,
    pub sp_item_url: Option<String>,
    pub name: Option<String>,
    pub file_ref: Option<String>,
    #[serde(default)]
    pub extension: Option<String>,
    #[serde(default)]
    pub is_download_blocked: Option<bool>,
    #[serde(default)]
    pub drive_access_token: Option<String>,
    #[serde(default)]
    pub expected_size: Option<u64>,
    #[serde(default)]
    pub auth_header: Option<String>,
    #[serde(default)]
    pub has_transcripts: Option<bool>,
    #[serde(default)]
    pub transcript_url: Option<String>,
    #[serde(default)]
    pub sp_api_bearer: Option<String>,
    #[serde(default)]
    pub transcript_display_name: Option<String>,
    #[serde(default)]
    pub transcript_language_tag: Option<String>,
    pub donor_json: Option<serde_json::Value>,
    pub player_ready: Option<bool>,
    pub message: Option<String>,
}

pub struct ActiveDownloadHandle {
    #[cfg(target_os = "windows")]
    pub pid: Option<u32>,
    pub aborted: Arc<AtomicBool>,
    pub cancel_tx: Option<oneshot::Sender<()>>,
}

impl ActiveDownloadHandle {
    pub fn new(
        pid: Option<u32>,
        aborted: Arc<AtomicBool>,
        cancel_tx: Option<oneshot::Sender<()>>,
    ) -> Self {
        #[cfg(not(target_os = "windows"))]
        let _ = pid;
        Self {
            #[cfg(target_os = "windows")]
            pid,
            aborted,
            cancel_tx,
        }
    }
}

pub struct DownloadPool {
    pub concurrency: u8,
    pub semaphore: Arc<Semaphore>,
}

impl Default for DownloadPool {
    fn default() -> Self {
        Self {
            concurrency: 2,
            semaphore: Arc::new(Semaphore::new(2)),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeTaskSnapshot {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub status: String,
    pub progress: u8,
    pub detail: String,
    pub output_path: String,
    pub error: String,
    pub warning: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSummary {
    pub queued: usize,
    pub completed: usize,
    pub failed: usize,
    pub startable: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTaskSnapshot {
    pub id: u64,
    pub title: String,
    pub phase: String,
    pub progress: u8,
    pub detail: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum FileConflictDecision {
    Overwrite,
    Increment,
    Custom { name: String },
    Cancel,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileConflictPrompt {
    pub task_id: u64,
    pub filename: String,
    pub existing_path: String,
    pub suggested_name: String,
    pub directory: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserStatusSnapshot {
    pub state: &'static str,
    pub queued: usize,
    pub active: usize,
    pub completed: usize,
    pub failed: usize,
    pub tasks: Vec<ActiveTaskSnapshot>,
}

pub struct AppState {
    pub logger: AppLogger,
    pub http_client: Client,
    pub settings: Mutex<AppSettings>,
    pub extractor_lock: AsyncMutex<()>,
    pub auth_gate: AsyncMutex<()>,
    pub auth_verified: AtomicBool,
    pub allow_exit: AtomicBool,
    pub persistent_browser: AsyncMutex<Option<Arc<ChromiumSession>>>,
    pub active_browser_tabs: AtomicUsize,
    pub last_attention_notify_ms: AtomicU64,
    pub browser_child_pid: Mutex<Option<u32>>,
    pub status_server_url: OnceCell<String>,
    pub status_notify: Arc<Notify>,
    pub status_shutdown: watch::Sender<bool>,
    pub queue_summary: Mutex<QueueSummary>,
    pub active_tasks: Arc<Mutex<HashMap<u64, ActiveTaskSnapshot>>>,
    pub runtime_tasks: Arc<Mutex<HashMap<u64, RuntimeTaskSnapshot>>>,
    pub download_pool: Mutex<DownloadPool>,
    pub active_downloads: Mutex<HashMap<u64, ActiveDownloadHandle>>,
    pub task_cancels: Mutex<HashMap<u64, watch::Sender<bool>>>,
    pub conflict_prompt_lock: AsyncMutex<()>,
    pub pending_conflicts: Mutex<HashMap<u64, oneshot::Sender<FileConflictDecision>>>,
    pub active_conflicts: Mutex<HashMap<u64, FileConflictPrompt>>,
    pub dash_host_gate: Arc<crate::download::dash::DashHostGate>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        Self {
            logger: AppLogger::default(),
            // Share one reqwest Client so TLS roots and connection pools are reused across requests.
            http_client: Client::new(),
            settings: Mutex::new(AppSettings::default()),
            extractor_lock: AsyncMutex::new(()),
            auth_gate: AsyncMutex::new(()),
            auth_verified: AtomicBool::new(false),
            allow_exit: AtomicBool::new(false),
            persistent_browser: AsyncMutex::new(None),
            active_browser_tabs: AtomicUsize::new(0),
            last_attention_notify_ms: AtomicU64::new(0),
            browser_child_pid: Mutex::new(None),
            status_server_url: OnceCell::new(),
            status_notify: Arc::new(Notify::new()),
            status_shutdown: watch::channel(false).0,
            queue_summary: Mutex::new(QueueSummary::default()),
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
            runtime_tasks: Arc::new(Mutex::new(HashMap::new())),
            download_pool: Mutex::new(DownloadPool::default()),
            active_downloads: Mutex::new(HashMap::new()),
            task_cancels: Mutex::new(HashMap::new()),
            conflict_prompt_lock: AsyncMutex::new(()),
            pending_conflicts: Mutex::new(HashMap::new()),
            active_conflicts: Mutex::new(HashMap::new()),
            dash_host_gate: Arc::new(crate::download::dash::DashHostGate::default()),
        }
    }

    pub fn upsert_task_status(
        &self,
        id: u64,
        title: Option<&str>,
        phase: &str,
        progress: u8,
        detail: &str,
    ) {
        if let Ok(mut map) = self.active_tasks.lock() {
            let entry = map.entry(id).or_insert_with(|| ActiveTaskSnapshot {
                id,
                title: format!("Item #{id}"),
                phase: phase.to_string(),
                progress,
                detail: detail.to_string(),
            });
            if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
                entry.title = t.to_string();
            }
            entry.phase = phase.to_string();
            entry.progress = progress;
            entry.detail = detail.to_string();
        }
        self.notify_status_change();
    }

    pub fn notify_status_change(&self) {
        self.status_notify.notify_waiters();
    }

    pub fn shutdown_status_server(&self) {
        let _ = self.status_shutdown.send(true);
    }

    pub fn update_task_progress(
        tasks: &Mutex<HashMap<u64, ActiveTaskSnapshot>>,
        id: u64,
        progress: u8,
        detail: &str,
    ) {
        if let Ok(mut map) = tasks.lock()
            && let Some(entry) = map.get_mut(&id)
        {
            entry.phase = "Downloading".to_string();
            entry.progress = progress;
            entry.detail = detail.to_string();
        }
    }

    pub fn remove_task_status(&self, id: u64) {
        if let Ok(mut map) = self.active_tasks.lock() {
            map.remove(&id);
        }
        self.notify_status_change();
    }

    pub fn begin_runtime_task(&self, id: u64, url: &str) -> bool {
        if let Ok(mut map) = self.runtime_tasks.lock() {
            if let Some(existing) = map.get(&id)
                && (existing.status == "extracting" || existing.status == "downloading")
            {
                return false;
            }
            map.insert(
                id,
                RuntimeTaskSnapshot {
                    id,
                    url: url.to_string(),
                    title: String::new(),
                    status: "extracting".to_string(),
                    progress: 0,
                    detail: "Starting Chromium...".to_string(),
                    output_path: String::new(),
                    error: String::new(),
                    warning: String::new(),
                },
            );
            return true;
        }
        false
    }

    pub fn runtime_task_snapshots(&self) -> Vec<RuntimeTaskSnapshot> {
        let mut out: Vec<RuntimeTaskSnapshot> = self
            .runtime_tasks
            .lock()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        out.sort_by_key(|t| t.id);
        out
    }

    pub fn clear_runtime_tasks(&self, ids: &[u64]) {
        if let Ok(mut map) = self.runtime_tasks.lock() {
            for id in ids {
                if map
                    .get(id)
                    .is_some_and(|t| t.status != "extracting" && t.status != "downloading")
                {
                    map.remove(id);
                }
            }
        }
    }

    pub fn resolve_conflict(&self, task_id: u64, decision: FileConflictDecision) {
        if let Ok(mut active) = self.active_conflicts.lock() {
            active.remove(&task_id);
        }
        if let Ok(mut pending) = self.pending_conflicts.lock()
            && let Some(tx) = pending.remove(&task_id)
        {
            let _ = tx.send(decision);
        }
    }

    pub fn clear_conflict(&self, task_id: u64) {
        if let Ok(mut active) = self.active_conflicts.lock() {
            active.remove(&task_id);
        }
        if let Ok(mut pending) = self.pending_conflicts.lock() {
            pending.remove(&task_id);
        }
    }

    pub fn pending_conflict_prompts(&self) -> Vec<FileConflictPrompt> {
        let mut prompts: Vec<FileConflictPrompt> = self
            .active_conflicts
            .lock()
            .map_or_default(|m| m.values().cloned().collect());
        prompts.sort_by_key(|p| p.task_id);
        prompts
    }

    pub fn browser_status_snapshot(&self) -> BrowserStatusSnapshot {
        let summary = self.queue_summary.lock().map_or_default(|s| s.clone());
        let mut tasks: Vec<ActiveTaskSnapshot> = self
            .active_tasks
            .lock()
            .map_or_default(|m| m.values().cloned().collect());
        tasks.sort_by_key(|t| t.id);

        let needs_sign_in = tasks
            .iter()
            .any(|t| t.detail.to_ascii_lowercase().contains("sign-in"));
        let state = if needs_sign_in {
            "signin"
        } else if !tasks.is_empty() {
            "active"
        } else {
            "idle"
        };

        BrowserStatusSnapshot {
            state,
            queued: summary.queued,
            active: tasks.len(),
            completed: summary.completed,
            failed: summary.failed,
            tasks,
        }
    }

    pub fn update_concurrency(&self, concurrency: u8) {
        let clamped = concurrency.clamp(1, 3);
        if let Ok(mut pool) = self.download_pool.lock()
            && pool.concurrency != clamped
        {
            pool.concurrency = clamped;
            pool.semaphore = Arc::new(Semaphore::new(clamped as usize));
        }
    }

    pub fn current_semaphore(&self) -> Arc<Semaphore> {
        self.download_pool.lock().map_or_else(
            |_| Arc::new(Semaphore::new(1)),
            |p| Arc::clone(&p.semaphore),
        )
    }

    pub fn register_task_cancel(
        &self,
        task_id: u64,
    ) -> (watch::Sender<bool>, watch::Receiver<bool>) {
        let (tx, rx) = watch::channel(false);
        if let Ok(mut map) = self.task_cancels.lock() {
            map.insert(task_id, tx.clone());
        }
        (tx, rx)
    }

    pub fn subscribe_task_cancel(&self, task_id: u64) -> Option<watch::Receiver<bool>> {
        self.task_cancels
            .lock()
            .ok()
            .and_then(|map| map.get(&task_id).map(watch::Sender::subscribe))
    }

    pub fn trigger_task_cancel(&self, task_id: u64) {
        if let Ok(map) = self.task_cancels.lock()
            && let Some(tx) = map.get(&task_id)
        {
            let _ = tx.send(true);
        }
    }

    pub fn trigger_all_task_cancels(&self) {
        if let Ok(map) = self.task_cancels.lock() {
            for tx in map.values() {
                let _ = tx.send(true);
            }
        }
    }

    pub fn is_task_canceled(&self, task_id: u64) -> bool {
        self.task_cancels
            .lock()
            .ok()
            .and_then(|map| map.get(&task_id).map(|tx| *tx.borrow()))
            .unwrap_or(false)
    }

    pub fn clear_task_cancel_if_matches(&self, task_id: u64, sender: &watch::Sender<bool>) {
        if let Ok(mut map) = self.task_cancels.lock()
            && map
                .get(&task_id)
                .is_some_and(|cur| cur.same_channel(sender))
        {
            map.remove(&task_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AppSettings, CloseWhileDownloading, SubtitleMode};

    #[test]
    fn default_settings_should_embed_subtitles_and_close_normally_when_idle() {
        let defaults = AppSettings::default();
        assert_eq!(SubtitleMode::default(), SubtitleMode::Embed);
        assert_eq!(defaults.subtitles, SubtitleMode::Embed);
        assert!(!defaults.minimize_to_tray);
        assert_eq!(defaults.close_while_downloading, CloseWhileDownloading::Ask);
    }
}
