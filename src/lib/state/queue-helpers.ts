import {
	isDocumentItem,
	isTranscriptFormat,
	isTranscriptItem,
	splitTitleAndFormat,
} from "$lib/formats";
import type { OutputFormat, VideoItem } from "$lib/types";

const NON_RETRIABLE_PATTERNS = [
	"drm-protected",
	"drm",
	"no transcript",
	"returned html",
	"returned an html page",
	"http 400",
	"http error 400",
	"http 401",
	"http error 401",
	"401 unauthorized",
	"http 403",
	"http error 403",
	"403 forbidden",
	"http 404",
	"http error 404",
	"404 not found",
	"http 410",
	"http error 410",
	"unsupported url",
	"invalid output filename",
	"not found. install",
	"failed to launch",
	"no such file or directory",
	"permission denied",
	"no space left on device",
	"read-only file system",
	"not a valid pdf",
	"chromium/chrome/edge not found",
] as const;

const ACCESS_DENIED_PATTERNS = [
	"don't have access",
	"need access",
	"access denied",
	"accessdenied.aspx",
] as const;

const RATE_LIMIT_PATTERNS = [
	"http 429",
	"too many requests",
	"http 503",
	"server too busy",
	"throttle.htm",
	"sharepoint throttled",
] as const;

export function isRateLimitError(error: string): boolean {
	const lower = error.toLowerCase();
	return RATE_LIMIT_PATTERNS.some((pattern) => lower.includes(pattern));
}

export function isRateLimitedDetail(detail: string): boolean {
	const lower = detail.toLowerCase();
	return (
		lower.includes("http 429") ||
		lower.includes("http 503") ||
		lower.includes("throttle.htm") ||
		lower.includes("rate-limit") ||
		lower.includes("rate limit") ||
		lower.includes("server busy") ||
		lower.includes("throttled")
	);
}

const THROTTLE_REASON_RULES: ReadonlyArray<{ label: string; patterns: readonly string[] }> = [
	{
		label: "HTTP 429",
		patterns: ["http 429", "http error 429", "429:", "too many requests"],
	},
	{
		label: "HTTP 503",
		patterns: ["http 503", "http error 503", "503:", "server too busy"],
	},
	{
		label: "throttle.htm",
		patterns: ["throttle.htm", "sharepoint throttled"],
	},
];

export function throttleReasonLabel(error: string): string | null {
	const lower = error.toLowerCase();
	return (
		THROTTLE_REASON_RULES.find((rule) => rule.patterns.some((pattern) => lower.includes(pattern)))
			?.label ?? null
	);
}

export function formatCountdownSeconds(totalSecs: number): string {
	const secs = Math.max(0, Math.ceil(totalSecs));
	if (secs < 60) return `${secs}s`;
	const mins = Math.floor(secs / 60);
	const rem = secs % 60;
	return rem === 0 ? `${mins}m` : `${mins}m ${rem}s`;
}

const RETRY_IN_SECONDS_RE = /(retrying|retry\s+\d+\/\d+)\s+in\s+(\d+)s/i;

export function parseRetryCountdown(
	detail: string,
): { remainingSecs: number; format: (secs: number) => string } | null {
	const match = RETRY_IN_SECONDS_RE.exec(detail);
	if (!match) return null;
	const remainingSecs = Number(match[2]);
	if (!Number.isFinite(remainingSecs) || remainingSecs <= 0) return null;
	const full = match[0];
	const prefix = match[1];
	const start = match.index;
	const before = detail.slice(0, start);
	const after = detail.slice(start + full.length);
	return {
		remainingSecs,
		format: (secs: number) =>
			secs <= 0
				? `${before}${prefix} now…${after}`
				: `${before}${prefix} in ${formatCountdownSeconds(secs)}${after}`,
	};
}

export function retryBackoffMs(attempt: number, error = ""): number {
	const table = isRateLimitError(error) ? [15000, 30000, 60000, 120000] : [2000, 4000, 8000, 12000];
	return table[Math.min(table.length - 1, Math.max(0, attempt - 1))];
}

export function isAccessDeniedError(error: string): boolean {
	const lower = error.toLowerCase();
	return ACCESS_DENIED_PATTERNS.some((pattern) => lower.includes(pattern));
}

export function isRetriableFailure(error: string): boolean {
	const lower = error.toLowerCase();
	if (isAccessDeniedError(lower)) return false;
	return !NON_RETRIABLE_PATTERNS.some((pattern) => lower.includes(pattern));
}

function plural(count: number, singular: string, pluralForm = `${singular}s`): string {
	return `${count} ${count === 1 ? singular : pluralForm}`;
}

function classifyCompletedItem(
	item: VideoItem,
	defaultFormat: OutputFormat,
): "pdf" | "transcript" | "audio" | "video" {
	if (isDocumentItem(item)) return "pdf";
	if (isTranscriptItem(item)) return "transcript";
	const fmt = item.outputFormat ?? splitTitleAndFormat(item.outputPath).format ?? defaultFormat;
	if (fmt === "m4a" || fmt === "mp3") return "audio";
	if (isTranscriptFormat(fmt)) return "transcript";
	return "video";
}

export function formatBatchCompleteSummary(
	completed: VideoItem[],
	defaultFormat: OutputFormat,
	dir: string,
	failedCount = 0,
): string {
	const failedSuffix = failedCount > 0 ? ` (${failedCount} failed)` : "";
	const counts = { video: 0, audio: 0, pdf: 0, transcript: 0 };
	for (const item of completed) {
		counts[classifyCompletedItem(item, defaultFormat)] += 1;
	}

	const total = completed.length;
	const onlyMedia = counts.pdf === 0 && counts.transcript === 0;
	if (counts.pdf === total) return `${plural(total, "PDF")} ready in ${dir}${failedSuffix}`;
	if (counts.transcript === total) {
		return `${plural(total, "transcript")} ready in ${dir}${failedSuffix}`;
	}
	if (onlyMedia) {
		if (counts.audio === total) {
			return `${plural(total, "audio file")} ready in ${dir}${failedSuffix}`;
		}
		if (counts.audio === 0) return `${plural(total, "video")} ready in ${dir}${failedSuffix}`;
		return `${total} media files ready in ${dir}${failedSuffix}`;
	}

	const parts: string[] = [];
	if (counts.video > 0) parts.push(plural(counts.video, "video"));
	if (counts.audio > 0) parts.push(`${counts.audio} audio`);
	if (counts.pdf > 0) parts.push(plural(counts.pdf, "PDF"));
	if (counts.transcript > 0) parts.push(plural(counts.transcript, "transcript"));
	return `${total} files ready (${parts.join(", ")}) in ${dir}${failedSuffix}`;
}
