export type DownloaderKind = "auto" | "dash-mpd" | "yt-dlp" | "ffmpeg" | "direct";

export type OutputFormat =
	| "mp4"
	| "mkv"
	| "mov"
	| "webm"
	| "avi"
	| "flv"
	| "m4a"
	| "mp3"
	| "pdf"
	| "vtt"
	| "srt"
	| "txt"
	| "json";

export type ConflictMode = "ask" | "rename" | "overwrite";

export type AccessDeniedMode = "ask" | "retry" | "skip";

export type AccessDeniedChoice = "retry" | "skip";

export type CloseWhileDownloading = "ask" | "tray" | "quit";

export type QueueLinkDisplay = "show" | "redact" | "hide";

export type MaxQuality = "best" | "1080" | "720" | "480";

export type SubtitleMode = "off" | "embed" | "save";

export type TranscriptSidecarFormat = "vtt" | "srt" | "txt" | "json";

export interface AppSettings {
	outputPath: string;
	downloader: DownloaderKind;
	outputFormat: OutputFormat;
	maxQuality: MaxQuality;
	conflictMode: ConflictMode;
	accessDeniedMode: AccessDeniedMode;
	queueLinkDisplay: QueueLinkDisplay;
	subtitles: SubtitleMode;
	transcriptFormat: TranscriptSidecarFormat;
	transcriptSpeakerNames: boolean;
	transcriptGroupedTimestamps: boolean;
	ytdlpTmpOut: string;
	keepYtdlpTmpOnFail: boolean;
	ytdlpN: number;
	forceIpv4: boolean;
	httpChunkSizeMb: number;
	cleanManifest: boolean;
	concurrency: number;
	retryOnFail: boolean;
	retryCount: number;
	logging: boolean;
	keepAuthWindowOpen: boolean;
	ffmpegPath: string;
	ytdlpPath: string;
	browserPath: string;
	minimizeToTray: boolean;
	closeWhileDownloading: CloseWhileDownloading;
	notifyOnComplete: boolean;
}

export interface DependencyStatus {
	ffmpegOk: boolean;
	ytdlpOk: boolean;
	browserOk: boolean;
	ffmpegVersion: string;
	ytdlpVersion: string;
	browserVersion: string;
	ffmpegPath: string;
	ytdlpPath: string;
	browserPath: string;
}

export type VideoStatus =
	| "idle"
	| "queued"
	| "paused"
	| "extracting"
	| "downloading"
	| "completed"
	| "failed"
	| "stopped";

export interface VideoItem {
	id: number;
	url: string;
	title: string;
	customTitle: string;
	outputFormat?: OutputFormat;
	status: VideoStatus;
	progress: number;
	detail: string;
	outputPath: string;
	error: string;
	warning?: string;
	retries: number;
	accessDenied?: boolean;
	skipOnStartAll?: boolean;
}

export type DownloadEvent =
	| { event: "extracting"; data: { id: number; detail: string } }
	| { event: "metadata"; data: { id: number; title: string } }
	| { event: "started"; data: { id: number; outputPath: string } }
	| { event: "progress"; data: { id: number; percent: number; detail: string } }
	| { event: "completed"; data: { id: number; outputPath: string } }
	| { event: "warning"; data: { id: number; warning: string } }
	| { event: "failed"; data: { id: number; error: string } }
	| { event: "authClosed"; data: { id: number; error: string } }
	| { event: "accessDenied"; data: { id: number; error: string } }
	| { event: "stopped"; data: { id: number } };

export type ActiveDownloadApplyMode = "continue" | "skip" | "restart";

export interface LogEntry {
	timestamp: string;
	level: string;
	message: string;
}

export interface RuntimeTaskSnapshot {
	id: number;
	url: string;
	title: string;
	status: VideoStatus;
	progress: number;
	detail: string;
	outputPath: string;
	error: string;
	warning?: string;
}

export interface PersistedQueueEntry {
	id?: number;
	url: string;
	title?: string;
	customTitle?: string;
	outputFormat?: OutputFormat;
	status?: VideoStatus;
	progress?: number;
	detail?: string;
	outputPath?: string;
	error?: string;
	warning?: string;
	accessDenied?: boolean;
	skipOnStartAll?: boolean;
}

export interface PersistedAccessDeniedEntry {
	url: string;
	error: string;
	deniedAt: number;
}

export interface PersistedQueueState {
	pendingUrls?: string[];
	items?: PersistedQueueEntry[];
	accessDeniedUrls?: PersistedAccessDeniedEntry[];
}

export interface FileConflictPrompt {
	taskId: number;
	filename: string;
	existingPath: string;
	suggestedName: string;
	directory: string;
}

export type FileConflictDecision =
	| { action: "overwrite" }
	| { action: "increment" }
	| { action: "custom"; name: string }
	| { action: "cancel" };

export interface AccessDeniedPrompt {
	taskId: number;
	title: string;
	url: string;
	error: string;
}
