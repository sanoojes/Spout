import {
	checkDependencies,
	clearBrowserSession,
	getDefaultDownloadsDir,
	loadSettings,
	resetAppState,
	saveSettings,
} from "$lib/api/tauri";
import type { AppSettings, DependencyStatus, DownloaderKind } from "$lib/types";

export type ToolKey = "ffmpeg" | "ytdlp" | "browser";

export type ToolRequirement = "required" | "optional" | "fallback";

const TOOL_DISPLAY_NAME: Record<ToolKey, string> = {
	ffmpeg: "FFmpeg",
	ytdlp: "yt-dlp",
	browser: "Chromium",
};

const LIST_FORMATTER = new Intl.ListFormat("en", { style: "long", type: "conjunction" });

export function getToolRequirement(downloader: DownloaderKind, tool: ToolKey): ToolRequirement {
	if (tool === "browser") return "required";
	if (tool === "ffmpeg") {
		if (downloader === "dash-mpd" || downloader === "ffmpeg") return "required";
		if (downloader === "auto") return "fallback";
		return "optional";
	}
	if (downloader === "yt-dlp" || downloader === "direct") return "required";
	if (downloader === "auto") return "fallback";
	return "optional";
}

export function getMissingRequiredTools(
	downloader: DownloaderKind,
	deps: DependencyStatus,
): ToolKey[] {
	const missing: ToolKey[] = [];
	if (!deps.browserOk) missing.push("browser");
	if (downloader === "auto") {
		if (!deps.ffmpegOk && !deps.ytdlpOk) {
			missing.push("ffmpeg", "ytdlp");
		}
		return missing;
	}
	if ((downloader === "dash-mpd" || downloader === "ffmpeg") && !deps.ffmpegOk) {
		missing.push("ffmpeg");
	}
	if ((downloader === "yt-dlp" || downloader === "direct") && !deps.ytdlpOk) {
		missing.push("ytdlp");
	}
	return missing;
}

export function formatMissingTools(tools: ToolKey[], downloader: DownloaderKind): string {
	const hasBothAuto = downloader === "auto" && tools.includes("ffmpeg") && tools.includes("ytdlp");
	const names = tools.map((t) => TOOL_DISPLAY_NAME[t]);
	if (hasBothAuto) {
		const others = tools
			.filter((t) => t !== "ffmpeg" && t !== "ytdlp")
			.map((t) => TOOL_DISPLAY_NAME[t]);
		return others.length > 0
			? `${LIST_FORMATTER.format(others)} and FFmpeg or yt-dlp`
			: "FFmpeg or yt-dlp";
	}
	return LIST_FORMATTER.format(names);
}

export const DEFAULT_SETTINGS: AppSettings = {
	outputPath: "",
	downloader: "auto",
	outputFormat: "mp4",
	maxQuality: "best",
	conflictMode: "ask",
	accessDeniedMode: "ask",
	queueLinkDisplay: "show",
	subtitles: "embed",
	transcriptFormat: "vtt",
	transcriptSpeakerNames: false,
	transcriptGroupedTimestamps: false,
	ytdlpTmpOut: "",
	keepYtdlpTmpOnFail: true,
	ytdlpN: 0,
	forceIpv4: true,
	httpChunkSizeMb: 0,
	cleanManifest: false,
	concurrency: 2,
	retryOnFail: true,
	retryCount: 3,
	logging: false,
	keepAuthWindowOpen: true,
	ffmpegPath: "",
	ytdlpPath: "",
	browserPath: "",
	minimizeToTray: false,
	closeWhileDownloading: "ask",
	notifyOnComplete: true,
};

export class SettingsState {
	current = $state<AppSettings>({ ...DEFAULT_SETTINGS });
	defaultDownloadsDir = $state<string>("");
	deps = $state<DependencyStatus>({
		ffmpegOk: true,
		ytdlpOk: true,
		browserOk: true,
		ffmpegVersion: "",
		ytdlpVersion: "",
		browserVersion: "",
		ffmpegPath: "",
		ytdlpPath: "",
		browserPath: "",
	});
	initialized = $state(false);
	saving = $state(false);

	async init(): Promise<void> {
		const [loaded, downloadsDir] = await Promise.all([loadSettings(), getDefaultDownloadsDir()]);
		this.current = loaded;
		this.defaultDownloadsDir = downloadsDir;
		await this.refreshDependencies();
		this.initialized = true;
	}

	async refreshDependencies(paths?: {
		ffmpegPath: string;
		ytdlpPath: string;
		browserPath: string;
	}): Promise<DependencyStatus> {
		const target = paths ?? this.current;
		const checked = await checkDependencies(
			target.ffmpegPath,
			target.ytdlpPath,
			target.browserPath,
		);
		if (!paths) {
			this.deps = checked;
		}
		return checked;
	}

	async save(next: AppSettings): Promise<DependencyStatus> {
		this.saving = true;
		try {
			await saveSettings(next);
			this.current = { ...next };
			return await this.refreshDependencies();
		} finally {
			this.saving = false;
		}
	}

	async clearSession(): Promise<void> {
		await clearBrowserSession();
	}

	async resetAll(): Promise<AppSettings> {
		this.saving = true;
		try {
			const defaults = await resetAppState();
			this.current = { ...defaults };
			await this.refreshDependencies();
			return defaults;
		} finally {
			this.saving = false;
		}
	}

	resolvedOutputDir(): string {
		return this.current.outputPath.trim() || this.defaultDownloadsDir;
	}
}
