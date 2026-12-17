import type { OutputFormat } from "$lib/types";

interface FormatOption {
	value: OutputFormat;
	label: string;
}

export const VIDEO_FORMAT_OPTIONS: FormatOption[] = [
	{ value: "mp4", label: "MP4" },
	{ value: "mkv", label: "MKV" },
	{ value: "mov", label: "MOV" },
	{ value: "webm", label: "WebM" },
	{ value: "avi", label: "AVI" },
	{ value: "flv", label: "FLV" },
];

export const AUDIO_FORMAT_OPTIONS: FormatOption[] = [
	{ value: "m4a", label: "M4A" },
	{ value: "mp3", label: "MP3" },
];

const DOCUMENT_FORMAT_OPTIONS: FormatOption[] = [{ value: "pdf", label: "PDF" }];

export const TRANSCRIPT_FORMAT_OPTIONS: FormatOption[] = [
	{ value: "vtt", label: "VTT" },
	{ value: "srt", label: "SRT" },
	{ value: "txt", label: "Grouped TXT" },
	{ value: "json", label: "RAW JSON" },
];

const OUTPUT_FORMAT_OPTIONS: FormatOption[] = [
	...VIDEO_FORMAT_OPTIONS,
	...AUDIO_FORMAT_OPTIONS,
	...DOCUMENT_FORMAT_OPTIONS,
	...TRANSCRIPT_FORMAT_OPTIONS,
];

const SUPPORTED_FORMAT_SET = new Set<string>(OUTPUT_FORMAT_OPTIONS.map((o) => o.value));

export function parseOutputFormat(ext: string | undefined | null): OutputFormat | undefined {
	if (!ext) return undefined;
	const clean = ext.trim().replace(/^\./, "").toLowerCase();
	return SUPPORTED_FORMAT_SET.has(clean) ? (clean as OutputFormat) : undefined;
}

export function splitTitleAndFormat(raw: string): { stem: string; format?: OutputFormat } {
	const trimmed = raw.trim();
	const dot = trimmed.lastIndexOf(".");
	if (dot > 0 && dot < trimmed.length - 1) {
		const candidate = parseOutputFormat(trimmed.slice(dot + 1));
		if (candidate) {
			return { stem: trimmed.slice(0, dot).trim(), format: candidate };
		}
	}
	return { stem: trimmed };
}

export function formatExtension(
	overrideFormat: OutputFormat | undefined,
	defaultFormat: OutputFormat,
): OutputFormat {
	return overrideFormat ?? defaultFormat;
}

export function isDocumentFormat(format: OutputFormat | undefined | null): boolean {
	return format === "pdf";
}

export function isTranscriptFormat(format: OutputFormat | undefined | null): boolean {
	return format === "vtt" || format === "srt" || format === "txt" || format === "json";
}

export function isTranscriptItem(item: {
	outputFormat?: OutputFormat;
	outputPath?: string;
	title?: string;
}): boolean {
	return (
		isTranscriptFormat(item.outputFormat) ||
		isTranscriptFormat(splitTitleAndFormat(item.outputPath ?? "").format)
	);
}

export function isPdfUrl(rawUrl: string | undefined | null): boolean {
	if (!rawUrl) return false;
	try {
		return new URL(rawUrl.trim()).pathname.toLowerCase().endsWith(".pdf");
	} catch {
		return false;
	}
}

export function isDocumentItem(item: {
	outputFormat?: OutputFormat;
	outputPath?: string;
	title?: string;
	url?: string;
}): boolean {
	return (
		isDocumentFormat(item.outputFormat) ||
		isDocumentFormat(splitTitleAndFormat(item.outputPath ?? "").format) ||
		isDocumentFormat(splitTitleAndFormat(item.title ?? "").format) ||
		isPdfUrl(item.url)
	);
}

export function formatLabel(format: OutputFormat): string {
	return OUTPUT_FORMAT_OPTIONS.find((o) => o.value === format)?.label ?? format.toUpperCase();
}
