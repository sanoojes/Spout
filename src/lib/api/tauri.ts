import { Channel, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow, ProgressBarStatus } from "@tauri-apps/api/window";
import { open, save } from "@tauri-apps/plugin-dialog";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { readTextFile, writeTextFile } from "@tauri-apps/plugin-fs";
import {
	isPermissionGranted,
	requestPermission,
	sendNotification,
} from "@tauri-apps/plugin-notification";
import { load } from "@tauri-apps/plugin-store";
import type {
	AppSettings,
	DependencyStatus,
	DownloadEvent,
	FileConflictDecision,
	FileConflictPrompt,
	LogEntry,
	OutputFormat,
	PersistedQueueState,
	RuntimeTaskSnapshot,
} from "$lib/types";

const QUEUE_STORE_FILE = "queue.json";
const QUEUE_STORE_KEY = "state";

export async function checkDependencies(
	ffmpegPath?: string,
	ytdlpPath?: string,
	browserPath?: string,
): Promise<DependencyStatus> {
	return invoke<DependencyStatus>("check_dependencies", {
		ffmpegPath: ffmpegPath ?? null,
		ytdlpPath: ytdlpPath ?? null,
		browserPath: browserPath ?? null,
	});
}

export async function getDefaultDownloadsDir(): Promise<string> {
	return invoke<string>("get_default_downloads_dir");
}

export async function loadSettings(): Promise<AppSettings> {
	return invoke<AppSettings>("load_settings");
}

export async function saveSettings(settings: AppSettings): Promise<void> {
	return invoke("save_settings", { settings });
}

export async function clearBrowserSession(): Promise<void> {
	return invoke("clear_browser_session");
}

export async function resetAppState(): Promise<AppSettings> {
	return invoke<AppSettings>("reset_app_state");
}

export async function focusBrowserWindow(): Promise<void> {
	return invoke("focus_browser_window");
}

export async function ensureOutputDir(path: string): Promise<string> {
	return invoke<string>("ensure_output_dir", { path });
}

export async function subscribeLogs(onLog: (entry: LogEntry) => void): Promise<LogEntry[]> {
	const channel = new Channel<LogEntry>();
	channel.onmessage = onLog;
	return invoke<LogEntry[]>("subscribe_logs", { channel });
}

export async function clearLogs(): Promise<void> {
	return invoke("clear_logs");
}

export async function saveLogsToFile(content: string): Promise<string | null> {
	const path = await save({
		defaultPath: "spout-logs.txt",
		filters: [{ name: "Log files", extensions: ["txt", "log"] }],
		title: "Save logs",
	});
	if (!path) return null;
	await writeTextFile(path, content);
	return path;
}

export async function loadLinksFromFile(): Promise<{ path: string; content: string } | null> {
	const selected = await open({
		directory: false,
		multiple: false,
		filters: [{ name: "Links or JSON", extensions: ["txt", "md", "json", "log"] }],
		title: "Load URLs file",
	});
	if (typeof selected !== "string" || !selected) return null;
	const content = await readTextFile(selected);
	return { path: selected, content };
}

export async function importFolderUrls(
	folderUrls: string[],
	recursive: boolean,
	sortType: number,
	keepAuthWindowOpen: boolean,
	onStatus?: (status: string) => void,
): Promise<string[]> {
	const channel = new Channel<string>();
	if (onStatus) {
		channel.onmessage = onStatus;
	}
	return invoke<string[]>("import_folder_urls", {
		folderUrls,
		recursive,
		sortType,
		keepAuthWindowOpen,
		channel,
	});
}

export async function startVideoDownload(
	taskId: number,
	videoUrl: string,
	customTitle: string | null,
	outputFormat: OutputFormat | null,
	settings: AppSettings,
): Promise<void> {
	return invoke("start_video_download", {
		taskId,
		videoUrl,
		customTitle,
		outputFormat,
		settings,
	});
}

export async function subscribeDownloadEvents(
	onEvent: (ev: DownloadEvent) => void,
): Promise<UnlistenFn> {
	return listen<DownloadEvent>("download-event", (e) => onEvent(e.payload));
}

export async function getRuntimeDownloads(): Promise<RuntimeTaskSnapshot[]> {
	return invoke<RuntimeTaskSnapshot[]>("get_runtime_downloads");
}

export async function clearRuntimeTasks(taskIds: number[]): Promise<void> {
	if (taskIds.length === 0) return;
	return invoke("clear_runtime_tasks", { taskIds });
}

export async function subscribeFileConflicts(
	onPrompt: (prompt: FileConflictPrompt) => void,
): Promise<UnlistenFn> {
	return listen<FileConflictPrompt>("file-conflict", (e) => onPrompt(e.payload));
}

export async function getPendingFileConflicts(): Promise<FileConflictPrompt[]> {
	return invoke<FileConflictPrompt[]>("get_pending_file_conflicts");
}

export async function resolveFileConflict(
	taskId: number,
	decision: FileConflictDecision,
): Promise<void> {
	return invoke("resolve_file_conflict", { taskId, decision });
}

export async function checkOutputConflict(
	outDir: string,
	title: string,
	outputFormat?: OutputFormat | null,
): Promise<boolean> {
	return invoke<boolean>("check_output_conflict", {
		outDir,
		title,
		outputFormat: outputFormat ?? null,
	});
}

export async function cancelDownload(taskId: number): Promise<void> {
	return invoke("cancel_download", { taskId });
}

export async function stopAllDownloads(): Promise<void> {
	return invoke("stop_all_downloads");
}

export type TrayAction =
	| "start-queue"
	| "stop-all"
	| "add-urls"
	| "import-folder"
	| "logs"
	| "settings";

export async function syncQueueSummary(
	queued: number,
	completed: number,
	failed: number,
	startable = 0,
): Promise<void> {
	return invoke("sync_queue_summary", { queued, completed, failed, startable });
}

export async function hideToTray(): Promise<void> {
	return invoke("hide_to_tray");
}

export async function showMainWindow(): Promise<void> {
	const win = getCurrentWindow();
	await win.show();
	await win.setFocus();
}

export async function confirmAppExit(): Promise<void> {
	return invoke("confirm_app_exit");
}

export async function subscribeTrayActions(
	onAction: (action: TrayAction) => void,
): Promise<UnlistenFn> {
	return listen<TrayAction>("tray-action", (e) => onAction(e.payload));
}

export async function subscribeAppCloseRequested(
	onCloseRequested: () => void,
): Promise<UnlistenFn> {
	return listen("app-close-requested", () => onCloseRequested());
}

export async function pickDirectory(title: string): Promise<string | null> {
	const selected = await open({
		directory: true,
		multiple: false,
		title,
	});
	return typeof selected === "string" ? selected : null;
}

export async function pickExecutable(title: string): Promise<string | null> {
	const selected = await open({
		directory: false,
		multiple: false,
		title,
	});
	return typeof selected === "string" ? selected : null;
}

export async function copyToClipboard(text: string): Promise<void> {
	await writeText(text);
}

export async function readFromClipboard(): Promise<string> {
	return (await readText()) ?? "";
}

export async function openSystemPath(path: string): Promise<void> {
	return invoke("open_output_path", { path });
}

export async function openToolDownloadUrl(tool: "ffmpeg" | "ytdlp" | "browser"): Promise<void> {
	return invoke("open_tool_download_url", { tool });
}

export async function saveQueueState(state: PersistedQueueState): Promise<void> {
	const store = await load(QUEUE_STORE_FILE);
	await store.set(QUEUE_STORE_KEY, state);
	await store.save();
}

export async function loadQueueState(): Promise<PersistedQueueState> {
	const store = await load(QUEUE_STORE_FILE);
	const val = await store.get<PersistedQueueState>(QUEUE_STORE_KEY);
	return val ?? { pendingUrls: [] };
}

export async function notifyOs(title: string, body: string): Promise<void> {
	try {
		let granted = await isPermissionGranted();
		if (!granted) {
			const perm = await requestPermission();
			granted = perm === "granted";
		}
		if (granted) {
			sendNotification({ title, body });
		}
	} catch {
		// Ignore notification errors in headless/restricted environments
	}
}

export async function setWindowProgress(
	percent: number | null,
	indeterminate = false,
): Promise<void> {
	try {
		const win = getCurrentWindow();
		if (percent === null) {
			await win.setProgressBar({ status: ProgressBarStatus.None });
		} else if (indeterminate) {
			await win.setProgressBar({ status: ProgressBarStatus.Indeterminate });
		} else {
			await win.setProgressBar({
				status: ProgressBarStatus.Normal,
				progress: Math.max(0, Math.min(100, Math.round(percent))),
			});
		}
	} catch {
		// Ignore window progress errors on unsupported compositors/platforms
	}
}
