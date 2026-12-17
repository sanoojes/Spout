import { isPdfUrl, splitTitleAndFormat } from "$lib/formats";
import type { PersistedQueueEntry } from "$lib/types";

interface ParsedQueueInput {
	entries: PersistedQueueEntry[];
	invalid: string[];
	parseError: string | null;
}

export interface AddInputResult {
	added: number;
	duplicates: number;
	accessDenied: number;
	invalid: string[];
	parseError: string | null;
}

export function redactSharePointUrl(rawUrl: string): string {
	try {
		const parsed = new URL(rawUrl);
		const parts = parsed.hostname.split(".");
		const maskedHost = parts.length >= 3 ? `••••.${parts.slice(-2).join(".")}` : "••••";
		return `${parsed.protocol}//${maskedHost}/••••`;
	} catch {
		return "https://••••/••••";
	}
}

export function isValidSharePointUrl(raw: string): boolean {
	const url = raw.trim();
	return url !== "" && url.startsWith("https://") && url.includes("sharepoint");
}

export function normalizePlayerUrl(raw: string): string {
	const clean = raw.trim().replaceAll("#", "%23");
	const parsed = new URL(clean);
	if (!parsed.searchParams.has("web")) {
		parsed.searchParams.set("web", "1");
	}
	return parsed.href;
}

export function parseQueueInput(rawText: string): ParsedQueueInput {
	const trimmed = rawText.trim();
	if (!trimmed) {
		return { entries: [], invalid: [], parseError: null };
	}

	if (trimmed.startsWith("[") || trimmed.startsWith("{")) {
		let parsedJson: unknown;
		try {
			parsedJson = JSON.parse(trimmed);
		} catch {
			return { entries: [], invalid: [], parseError: "Invalid JSON syntax" };
		}

		const records = Array.isArray(parsedJson) ? parsedJson : [parsedJson];
		const entries: PersistedQueueEntry[] = [];
		const invalid: string[] = [];

		for (const item of records) {
			if (!item || typeof item !== "object") {
				invalid.push(JSON.stringify(item));
				continue;
			}
			const record = item as Record<string, unknown>;
			const rawLink =
				typeof record.link === "string"
					? record.link
					: typeof record.url === "string"
						? record.url
						: "";
			const rawName =
				typeof record.filename === "string"
					? record.filename
					: typeof record.title === "string"
						? record.title
						: "";

			const escaped = rawLink.trim().replaceAll("#", "%23");
			if (!isValidSharePointUrl(escaped)) {
				invalid.push(rawLink || JSON.stringify(item));
				continue;
			}

			const normalizedUrl = normalizePlayerUrl(escaped);
			const parsedTitle = splitTitleAndFormat(rawName);
			const detectedFormat = parsedTitle.format ?? (isPdfUrl(normalizedUrl) ? "pdf" : undefined);
			entries.push({
				url: normalizedUrl,
				customTitle: parsedTitle.stem || undefined,
				...(detectedFormat ? { outputFormat: detectedFormat } : {}),
			});
		}

		return { entries, invalid, parseError: null };
	}

	const entries: PersistedQueueEntry[] = [];
	const invalid: string[] = [];

	for (const rawLine of rawText.split(/\r?\n/)) {
		const clean = rawLine.trim();
		if (!clean) continue;

		const escaped = clean.replaceAll("#", "%23");
		if (!isValidSharePointUrl(escaped)) {
			invalid.push(rawLine);
			continue;
		}
		const normalizedUrl = normalizePlayerUrl(escaped);
		entries.push({
			url: normalizedUrl,
			...(isPdfUrl(normalizedUrl) ? { outputFormat: "pdf" } : {}),
		});
	}

	return { entries, invalid, parseError: null };
}

export function countInputEntries(rawText: string): number {
	const trimmed = rawText.trim();
	if (!trimmed) return 0;

	if (trimmed.startsWith("[") || trimmed.startsWith("{")) {
		try {
			const parsed = JSON.parse(trimmed);
			return Array.isArray(parsed) ? parsed.length : 1;
		} catch {
			return 0;
		}
	}

	return rawText.split(/\r?\n/).filter((l) => l.trim() !== "").length;
}
