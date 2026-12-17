import {
	checkDependencies,
	clearBrowserSession,
	getDefaultDownloadsDir,
	loadSettings,
	resetAppState,
	saveSettings,
} from "$lib/api/tauri";
import type { AppSettings, DependencyStatus } from "$lib/types";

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

	async refreshDependencies(): Promise<DependencyStatus> {
		this.deps = await checkDependencies(
			this.current.ffmpegPath,
			this.current.ytdlpPath,
			this.current.browserPath,
		);
		return this.deps;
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
