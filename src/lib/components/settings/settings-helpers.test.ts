import { describe, expect, test } from "bun:test";
import { DEFAULT_SETTINGS } from "$lib/state/settings.svelte";
import { hasActiveAffectingChanges, normalizeDraft, settingsEqual } from "./settings-helpers";

describe("settings-helpers", () => {
	test("normalizes whitespace and clamps numeric bounds", () => {
		const out = normalizeDraft({
			...DEFAULT_SETTINGS,
			outputPath: "  /tmp/out  ",
			ffmpegPath: "  /usr/bin/ffmpeg ",
			ytdlpN: 99,
			httpChunkSizeMb: -5,
			concurrency: 10,
			retryCount: 0,
		});
		expect(out.outputPath).toBe("/tmp/out");
		expect(out.ffmpegPath).toBe("/usr/bin/ffmpeg");
		expect(out.ytdlpN).toBe(16);
		expect(out.httpChunkSizeMb).toBe(0);
		expect(out.concurrency).toBe(3);
		expect(out.retryCount).toBe(3);
	});

	test("treats whitespace-only differences as equal", () => {
		expect(
			settingsEqual(
				{ ...DEFAULT_SETTINGS, outputPath: "   " },
				{ ...DEFAULT_SETTINGS, outputPath: "" },
			),
		).toBe(true);
		expect(settingsEqual({ ...DEFAULT_SETTINGS, downloader: "dash-mpd" }, DEFAULT_SETTINGS)).toBe(
			false,
		);
	});

	test("detects only active-download-affecting changes", () => {
		expect(
			hasActiveAffectingChanges(
				{ ...DEFAULT_SETTINGS, retryCount: 4, conflictMode: "overwrite" },
				DEFAULT_SETTINGS,
			),
		).toBe(false);
		expect(
			hasActiveAffectingChanges({ ...DEFAULT_SETTINGS, downloader: "dash-mpd" }, DEFAULT_SETTINGS),
		).toBe(true);
		expect(
			hasActiveAffectingChanges({ ...DEFAULT_SETTINGS, outputFormat: "mkv" }, DEFAULT_SETTINGS),
		).toBe(true);
	});
});
