import { DEFAULT_SETTINGS } from "$lib/state/settings.svelte";
import type { ActiveDownloadApplyMode, AppSettings } from "$lib/types";

export const ACTIVE_AFFECTING_KEYS: readonly (keyof AppSettings)[] = [
	"outputPath",
	"downloader",
	"outputFormat",
	"maxQuality",
	"subtitles",
	"transcriptFormat",
	"transcriptSpeakerNames",
	"transcriptGroupedTimestamps",
	"ytdlpTmpOut",
	"ytdlpN",
	"forceIpv4",
	"httpChunkSizeMb",
	"cleanManifest",
	"ffmpegPath",
	"ytdlpPath",
	"browserPath",
];

export const APPLY_OPTIONS: readonly {
	value: ActiveDownloadApplyMode;
	label: string;
	hint: string;
}[] = [
	{
		value: "continue",
		label: "Keep active running",
		hint: "Next downloads use the new settings",
	},
	{
		value: "skip",
		label: "Skip current & start next",
		hint: "Stop active downloads and start queued items",
	},
	{
		value: "restart",
		label: "Restart active",
		hint: "Cancel running downloads and restart them",
	},
];

export function normalizeDraft(draft: AppSettings): AppSettings {
	const rawN = Number(draft.ytdlpN);
	return {
		...draft,
		outputPath: draft.outputPath.trim(),
		ytdlpTmpOut: draft.ytdlpTmpOut.trim(),
		ffmpegPath: draft.ffmpegPath.trim(),
		ytdlpPath: draft.ytdlpPath.trim(),
		browserPath: draft.browserPath.trim(),
		ytdlpN: Number.isFinite(rawN) ? Math.min(16, Math.max(0, Math.trunc(rawN))) : 0,
		httpChunkSizeMb: Math.min(64, Math.max(0, Number(draft.httpChunkSizeMb) || 0)),
		concurrency: Math.min(3, Math.max(1, Number(draft.concurrency) || 2)),
		retryCount: Math.min(4, Math.max(1, Number(draft.retryCount) || 3)),
	};
}

export function settingsEqual(a: AppSettings, b: AppSettings): boolean {
	const na = normalizeDraft(a);
	const nb = normalizeDraft(b);
	return (Object.keys(DEFAULT_SETTINGS) as (keyof AppSettings)[]).every(
		(key) => na[key] === nb[key],
	);
}

export function hasActiveAffectingChanges(next: AppSettings, saved: AppSettings): boolean {
	const na = normalizeDraft(next);
	const nb = normalizeDraft(saved);
	return ACTIVE_AFFECTING_KEYS.some((key) => na[key] !== nb[key]);
}
