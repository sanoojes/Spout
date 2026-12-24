import { describe, expect, test } from "bun:test";
import type { VideoItem } from "$lib/types";
import {
	formatBatchCompleteSummary,
	isAccessDeniedError,
	isRateLimitedDetail,
	isRateLimitError,
	isRetriableFailure,
	retryBackoffMs,
} from "./queue-helpers";

function makeItem(overrides: Partial<VideoItem> = {}): VideoItem {
	return {
		id: 1,
		url: "https://example.sharepoint.com/video",
		customTitle: "",
		title: "Lesson",
		status: "completed",
		progress: 100,
		detail: "",
		outputPath: "/tmp/Lesson.mp4",
		error: "",
		warning: "",
		retries: 0,
		...overrides,
	};
}

describe("error classifiers", () => {
	test("detects rate limits", () => {
		expect(isRateLimitError("DASH segment HTTP 429")).toBe(true);
		expect(isRateLimitError("Too Many Requests")).toBe(true);
		expect(isRateLimitError("HTTP 503")).toBe(true);
		expect(isRateLimitError("Server Too Busy")).toBe(true);
		expect(isRateLimitError("SharePoint throttled request (throttle.htm)")).toBe(true);
		expect(isRateLimitError("HTTP 502 Bad Gateway")).toBe(false);
	});

	test("computes bounded backoff", () => {
		expect(retryBackoffMs(1)).toBe(2000);
		expect(retryBackoffMs(4)).toBe(12000);
		expect(retryBackoffMs(10)).toBe(12000);
		expect(retryBackoffMs(1, "HTTP 429")).toBe(15000);
		expect(retryBackoffMs(10, "Too many requests")).toBe(120000);
		expect(retryBackoffMs(3, "throttle.htm")).toBe(60000);
	});

	test("detects rate-limited progress details", () => {
		expect(isRateLimitedDetail("Rate-limited (429) — retrying in 15s · 8 conns")).toBe(true);
		expect(isRateLimitedDetail("Server busy (503) — retrying in 6s")).toBe(true);
		expect(isRateLimitedDetail("Rate-limited (throttle.htm) — retrying in 15s")).toBe(true);
		expect(isRateLimitedDetail("2.4 MB/s · 12s left")).toBe(false);
	});

	test("detects access denied errors", () => {
		expect(isAccessDeniedError("You don't have access to this item")).toBe(true);
		expect(isAccessDeniedError("Redirected to AccessDenied.aspx")).toBe(true);
		expect(isAccessDeniedError("HTTP 502 Bad Gateway")).toBe(false);
	});

	test("blocks non-retriable failures and allows transient errors", () => {
		expect(isRetriableFailure("This SharePoint video is DRM-protected")).toBe(false);
		expect(isRetriableFailure("HTTP Error 403: Forbidden")).toBe(false);
		expect(isRetriableFailure("You don't have access")).toBe(false);
		expect(isRetriableFailure("No space left on device")).toBe(false);
		expect(isRetriableFailure("HTTP 503 Service Unavailable")).toBe(true);
		expect(isRetriableFailure("Connection reset by peer")).toBe(true);
	});
});

describe("formatBatchCompleteSummary", () => {
	test("formats homogeneous batches", () => {
		expect(formatBatchCompleteSummary([makeItem()], "mp4", "/out")).toBe("1 video ready in /out");
		expect(formatBatchCompleteSummary([makeItem(), makeItem({ id: 2 })], "mp4", "/out", 1)).toBe(
			"2 videos ready in /out (1 failed)",
		);
		expect(
			formatBatchCompleteSummary(
				[makeItem({ outputFormat: "mp3", outputPath: "/out/a.mp3" })],
				"mp4",
				"/out",
			),
		).toBe("1 audio file ready in /out");
		expect(
			formatBatchCompleteSummary(
				[makeItem({ outputFormat: "pdf", outputPath: "/out/doc.pdf" })],
				"mp4",
				"/out",
			),
		).toBe("1 PDF ready in /out");
		expect(
			formatBatchCompleteSummary(
				[makeItem({ outputFormat: "vtt", outputPath: "/out/a.vtt" })],
				"mp4",
				"/out",
			),
		).toBe("1 transcript ready in /out");
	});

	test("formats mixed media and mixed file batches", () => {
		expect(
			formatBatchCompleteSummary(
				[
					makeItem({ id: 1, outputFormat: "mp4", outputPath: "/out/v.mp4" }),
					makeItem({ id: 2, outputFormat: "m4a", outputPath: "/out/a.m4a" }),
				],
				"mp4",
				"/out",
			),
		).toBe("2 media files ready in /out");
		expect(
			formatBatchCompleteSummary(
				[
					makeItem({ id: 1, outputFormat: "mp4", outputPath: "/out/v.mp4" }),
					makeItem({ id: 2, outputFormat: "m4a", outputPath: "/out/a.m4a" }),
					makeItem({ id: 3, outputFormat: "pdf", outputPath: "/out/d.pdf" }),
					makeItem({ id: 4, outputFormat: "srt", outputPath: "/out/t.srt" }),
				],
				"mp4",
				"/out",
				2,
			),
		).toBe("4 files ready (1 video, 1 audio, 1 PDF, 1 transcript) in /out (2 failed)");
	});
});
