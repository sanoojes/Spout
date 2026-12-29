import type { UnlistenFn } from "@tauri-apps/api/event";
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { toast } from "svelte-sonner";
import { formatError } from "$lib/utils";
import {
	cancelDownload,
	clearRuntimeTasks,
	getPendingFileConflicts,
	getRuntimeDownloads,
	loadQueueState,
	notifyOs,
	resolveFileConflict,
	saveQueueState,
	setWindowProgress,
	startVideoDownload,
	stopAllDownloads,
	subscribeDownloadEvents,
	subscribeFileConflicts,
	syncQueueSummary,
} from "$lib/api/tauri";
import {
	isDocumentFormat,
	isDocumentItem,
	isPdfUrl,
	isTranscriptItem,
	parseOutputFormat,
	splitTitleAndFormat,
} from "$lib/formats";
import {
	formatBatchCompleteSummary,
	formatCountdownSeconds,
	isAccessDeniedError,
	isRetriableFailure,
	parseRetryCountdown,
	retryBackoffMs,
	throttleReasonLabel,
} from "$lib/state/queue-helpers";
import {
	isValidSharePointUrl,
	normalizePlayerUrl,
	parseQueueInput,
	type AddInputResult,
} from "$lib/state/queue-input";
import {
	formatMissingTools,
	getMissingRequiredTools,
	type SettingsState,
} from "$lib/state/settings.svelte";
import type {
	AccessDeniedChoice,
	AccessDeniedPrompt,
	ActiveDownloadApplyMode,
	AppSettings,
	DownloadEvent,
	FileConflictDecision,
	FileConflictPrompt,
	OutputFormat,
	PersistedAccessDeniedEntry,
	PersistedQueueEntry,
	VideoItem,
} from "$lib/types";

type PendingTaskAction = "pause" | "stop" | "skip" | "restart";

const STALE_WHILE_STOPPED_EVENTS = new Set<DownloadEvent["event"]>([
	"extracting",
	"started",
	"progress",
]);

function isStoppedOrIdle(item: VideoItem): boolean {
	return item.status === "stopped" || item.status === "idle" || item.status === "paused";
}

export class QueueState {
	items = $state<VideoItem[]>([]);
	conflictQueue = $state<FileConflictPrompt[]>([]);
	activeConflict = $derived(this.conflictQueue[0] ?? null);
	accessDeniedPrompt = $state<AccessDeniedPrompt[] | null>(null);
	paused = $state(false);
	private batchIds = $state<number[]>([]);
	private scheduledQueue = $state<number[]>([]);
	private retryCount = $state(0);
	private pendingAction = new Map<number, PendingTaskAction>();
	private retryTimers = new Map<number, ReturnType<typeof setTimeout>>();
	private countdowns = new Map<number, { endsAt: number; format: (secs: number) => string }>();
	private countdownInterval: ReturnType<typeof setInterval> | null = null;
	private knownAccessDenied = new SvelteMap<string, PersistedAccessDeniedEntry>();
	private pendingStartTargetIds: number[] | null = null;
	private sessionAuthVerified = false;
	private runGeneration = 0;
	private nextId = 1;
	private unlistenEvents: UnlistenFn | null = null;
	private unlistenConflicts: UnlistenFn | null = null;
	private persistChain: Promise<void> = Promise.resolve();
	private initializing = false;
	private bufferedEvents: DownloadEvent[] = [];

	pendingItems = $derived(
		this.items.filter(
			(i) =>
				i.status === "idle" ||
				i.status === "stopped" ||
				(i.status === "failed" && !i.skipOnStartAll),
		),
	);
	queuedItems = $derived.by(() => {
		const queued = this.items.filter((i) => i.status === "queued");
		if (queued.length <= 1) return queued;
		const byId = new Map(queued.map((i) => [i.id, i]));
		const ordered: VideoItem[] = [];
		for (const id of this.scheduledQueue) {
			const item = byId.get(id);
			if (item) {
				ordered.push(item);
				byId.delete(id);
			}
		}
		for (const item of byId.values()) {
			ordered.push(item);
		}
		return ordered;
	});
	queuePositions = $derived.by(() => {
		const map = new Map<number, number>();
		this.queuedItems.forEach((item, index) => {
			map.set(item.id, index + 1);
		});
		return map;
	});
	accessDeniedItems = $derived(
		this.items.filter((i) => i.status === "failed" && Boolean(i.accessDenied)),
	);
	knownAccessDeniedCount = $derived.by(() => {
		if (this.accessDeniedItems.length === 0) return this.knownAccessDenied.size;
		const urls = new Set<string>(this.knownAccessDenied.keys());
		for (const item of this.accessDeniedItems) {
			urls.add(item.url);
		}
		return urls.size;
	});
	activeItems = $derived(
		this.items.filter((i) => i.status === "extracting" || i.status === "downloading"),
	);
	pausedItems = $derived(this.items.filter((i) => i.status === "paused"));
	completedItems = $derived(this.items.filter((i) => i.status === "completed"));

	pendingCount = $derived(this.pendingItems.length);
	queuedCount = $derived(this.queuedItems.length);
	activeCount = $derived(this.activeItems.length);
	pausedCount = $derived(this.pausedItems.length);
	completedCount = $derived(this.completedItems.length);
	downloadingCount = $derived(this.items.filter((i) => i.status === "downloading").length);
	isRunning = $derived(this.activeCount > 0 || this.queuedCount > 0 || this.retryCount > 0);
	canPause = $derived(!this.paused && this.isRunning);
	canResume = $derived(this.paused || this.pausedCount > 0);
	batchItems = $derived.by(() => {
		if (this.batchIds.length === 0) return [];
		const idSet = new Set(this.batchIds);
		return this.items.filter((i) => idSet.has(i.id));
	});
	batchCompletedCount = $derived(this.batchItems.filter((i) => i.status === "completed").length);
	batchTotalCount = $derived(this.batchItems.length);
	overallProgress = $derived.by(() => {
		if (this.batchItems.length === 0) return 0;
		const sum = this.batchItems.reduce((acc, item) => {
			if (item.status === "completed") return acc + 100;
			if (item.status === "downloading") return acc + item.progress;
			return acc;
		}, 0);
		return Math.round(sum / this.batchItems.length);
	});
	hasGlobalProgress = $derived(
		this.batchTotalCount > 0 &&
			(this.activeCount > 0 || this.queuedCount > 0 || this.retryCount > 0),
	);

	get canStart(): boolean {
		if (this.paused) return false;
		return (
			this.pendingCount > 0 ||
			(this.settingsState.current.accessDeniedMode !== "skip" && this.accessDeniedItems.length > 0)
		);
	}
	canStop = $derived(this.isRunning || this.pausedCount > 0);
	signInPending = $derived(
		this.items.some((i) => {
			if (i.status !== "extracting") return false;
			const d = i.detail.toLowerCase();
			return d.includes("sign-in") || d.includes("verification") || d.includes("attention needed");
		}),
	);
	attentionDetail = $derived(
		this.items.find((i) => {
			if (i.status !== "extracting") return false;
			const d = i.detail.toLowerCase();
			return d.includes("sign-in") || d.includes("verification") || d.includes("attention needed");
		})?.detail ?? "",
	);

	constructor(private settingsState: SettingsState) {}

	async init(): Promise<void> {
		this.destroy();
		this.initializing = true;
		this.bufferedEvents = [];

		this.unlistenEvents = await subscribeDownloadEvents((ev) => {
			if (this.initializing) {
				this.bufferedEvents.push(ev);
				return;
			}
			this.handleEventById(ev);
		});
		this.unlistenConflicts = await subscribeFileConflicts((prompt) => {
			this.enqueueConflict(prompt);
		});

		const [saved, runtimeTasks, pendingConflicts] = await Promise.all([
			loadQueueState(),
			getRuntimeDownloads().catch(() => []),
			getPendingFileConflicts().catch(() => []),
		]);

		const entries: PersistedQueueEntry[] =
			saved.items ?? (saved.pendingUrls ?? []).map((url) => ({ url }));
		this.knownAccessDenied.clear();
		for (const denied of saved.accessDeniedUrls ?? []) {
			if (isValidSharePointUrl(denied.url)) {
				const normalized = normalizePlayerUrl(denied.url);
				this.knownAccessDenied.set(normalized, {
					url: normalized,
					error: denied.error || "You don't have access to this item.",
					deniedAt: denied.deniedAt || Date.now(),
				});
			}
		}

		const usedIds = new Set<number>();
		let maxExplicitId = 0;
		for (const entry of entries) {
			if (typeof entry.id === "number" && entry.id > 0 && !usedIds.has(entry.id)) {
				usedIds.add(entry.id);
				if (entry.id > maxExplicitId) maxExplicitId = entry.id;
			}
		}
		for (const rt of runtimeTasks) {
			if (rt.id > maxExplicitId) maxExplicitId = rt.id;
		}
		let fallbackId = maxExplicitId + 1;
		const seenIds = new Set<number>();
		const allocateId = (rawId?: number): number => {
			if (typeof rawId === "number" && rawId > 0 && !seenIds.has(rawId)) {
				seenIds.add(rawId);
				return rawId;
			}
			while (seenIds.has(fallbackId)) {
				fallbackId += 1;
			}
			seenIds.add(fallbackId);
			return fallbackId++;
		};

		const runtimeById = new Map(runtimeTasks.map((t) => [t.id, t]));
		const runtimeByUrl = new Map(runtimeTasks.map((t) => [t.url, t]));

		const restored: VideoItem[] = [];
		for (const entry of entries) {
			if (!isValidSharePointUrl(entry.url)) continue;
			const normalizedUrl = normalizePlayerUrl(entry.url);
			const id = allocateId(entry.id);
			const detectedFormat =
				parseOutputFormat(entry.outputFormat) ??
				(isPdfUrl(normalizedUrl) ||
				isDocumentFormat(splitTitleAndFormat(entry.outputPath ?? "").format) ||
				isDocumentFormat(splitTitleAndFormat(entry.title ?? "").format)
					? "pdf"
					: undefined);
			const item = this.makeItem(normalizedUrl, entry.customTitle ?? "", id, detectedFormat);
			if (entry.title) item.title = entry.title;
			if (entry.outputPath) item.outputPath = entry.outputPath;
			if (entry.error) item.error = entry.error;
			if (entry.warning) item.warning = entry.warning;
			if (entry.detail) item.detail = entry.detail;

			if (entry.status === "completed") {
				item.status = "completed";
				item.progress = 100;
			} else if (entry.status === "failed" || entry.status === "stopped") {
				item.status = entry.status;
				if (entry.status === "failed") {
					const denied = Boolean(entry.accessDenied) || isAccessDeniedError(item.error);
					if (denied) {
						item.accessDenied = true;
						item.skipOnStartAll = entry.skipOnStartAll ?? true;
						if (!this.knownAccessDenied.has(normalizedUrl)) {
							this.knownAccessDenied.set(normalizedUrl, {
								url: normalizedUrl,
								error: item.error || "You don't have access to this item.",
								deniedAt: Date.now(),
							});
						}
					} else if (entry.skipOnStartAll) {
						item.skipOnStartAll = true;
					}
				}
			} else if (entry.status === "paused") {
				item.status = "paused";
				item.progress = Math.max(0, Math.min(100, entry.progress ?? 0));
				item.detail = entry.detail || "Paused";
			} else if (entry.status === "extracting" || entry.status === "downloading") {
				item.status = "stopped";
			} else if (entry.status === "queued") {
				item.status = "idle";
				item.detail = "";
			}

			const rt = runtimeById.get(id) ?? runtimeByUrl.get(normalizedUrl);
			if (rt) {
				if (rt.title) item.title = rt.title;
				item.status = rt.status;
				item.progress = rt.progress;
				item.detail = rt.detail;
				if (rt.outputPath) item.outputPath = rt.outputPath;
				item.error = rt.error;
				item.warning = rt.warning ?? "";
				if (rt.status === "failed" && isAccessDeniedError(rt.error)) {
					item.accessDenied = true;
					item.skipOnStartAll = true;
					this.knownAccessDenied.set(normalizedUrl, {
						url: normalizedUrl,
						error: rt.error,
						deniedAt: Date.now(),
					});
				}
			}

			restored.push(item);
		}

		this.nextId = Math.max(fallbackId, maxExplicitId + 1);
		this.items = restored;
		this.initializing = false;

		for (const ev of this.bufferedEvents) {
			this.handleEventById(ev);
		}
		this.bufferedEvents = [];

		if (this.activeCount > 0) {
			this.batchIds = this.activeItems.map((i) => i.id);
			if (this.items.some((i) => i.status === "downloading")) {
				this.sessionAuthVerified = true;
			}
		}
		for (const prompt of pendingConflicts) {
			this.enqueueConflict(prompt);
		}
		this.syncSummary();
		void this.persist();
		if (this.activeCount > 0) {
			this.pumpQueue();
		}
	}

	destroy(): void {
		this.clearAllRetryTimers();
		this.unlistenEvents?.();
		this.unlistenEvents = null;
		this.unlistenConflicts?.();
		this.unlistenConflicts = null;
		this.accessDeniedPrompt = null;
		this.pendingStartTargetIds = null;
	}

	private tickCountdowns(): void {
		const now = Date.now();
		for (const [itemId, entry] of this.countdowns) {
			const item = this.items.find((i) => i.id === itemId);
			if (!item || (item.status !== "downloading" && item.status !== "queued")) {
				this.countdowns.delete(itemId);
				continue;
			}
			const secs = Math.max(0, Math.ceil((entry.endsAt - now) / 1000));
			const nextDetail = entry.format(secs);
			if (item.detail !== nextDetail) {
				item.detail = nextDetail;
			}
			if (secs <= 0) {
				this.countdowns.delete(itemId);
			}
		}
		if (this.countdowns.size === 0) {
			this.stopCountdownInterval();
		}
	}

	private stopCountdownInterval(): void {
		if (this.countdownInterval !== null) {
			clearInterval(this.countdownInterval);
			this.countdownInterval = null;
		}
	}

	private setCountdown(id: number, remainingSecs: number, format: (secs: number) => string): void {
		this.countdowns.set(id, { endsAt: Date.now() + Math.max(0, remainingSecs) * 1000, format });
		if (this.countdownInterval !== null) return;
		this.countdownInterval = setInterval(() => this.tickCountdowns(), 250);
	}

	private clearCountdown(id: number): void {
		this.countdowns.delete(id);
		if (this.countdowns.size === 0) {
			this.stopCountdownInterval();
		}
	}

	private clearAllCountdowns(): void {
		this.countdowns.clear();
		this.stopCountdownInterval();
	}

	private clearRetryTimer(id: number): void {
		this.clearCountdown(id);
		const timer = this.retryTimers.get(id);
		if (timer !== undefined) {
			clearTimeout(timer);
			this.retryTimers.delete(id);
			this.retryCount = this.retryTimers.size;
		}
	}

	private clearAllRetryTimers(): void {
		this.clearAllCountdowns();
		for (const timer of this.retryTimers.values()) {
			clearTimeout(timer);
		}
		this.retryTimers.clear();
		this.retryCount = 0;
	}

	private enqueueConflict(prompt: FileConflictPrompt): void {
		const idx = this.conflictQueue.findIndex((p) => p.taskId === prompt.taskId);
		if (idx === -1) {
			this.conflictQueue = [...this.conflictQueue, prompt];
		} else {
			this.conflictQueue = [
				...this.conflictQueue.slice(0, idx),
				prompt,
				...this.conflictQueue.slice(idx + 1),
			];
		}
	}

	private dismissConflict(taskId: number): void {
		this.conflictQueue = this.conflictQueue.filter((p) => p.taskId !== taskId);
	}

	async answerConflict(decision: FileConflictDecision, rememberChoice = false): Promise<void> {
		const current = this.activeConflict;
		if (!current) return;
		await resolveFileConflict(current.taskId, decision);
		this.dismissConflict(current.taskId);

		if (rememberChoice && (decision.action === "overwrite" || decision.action === "increment")) {
			const conflictMode = decision.action === "overwrite" ? "overwrite" : "rename";
			if (this.settingsState.current.conflictMode !== conflictMode) {
				await this.settingsState.save({
					...this.settingsState.current,
					conflictMode,
				});
			}
			const remaining = [...this.conflictQueue];
			this.conflictQueue = [];
			await Promise.all(
				remaining.map((p) => resolveFileConflict(p.taskId, { action: decision.action })),
			);
		}
	}

	private dismissAccessDenied(taskId: number): void {
		if (!this.accessDeniedPrompt) return;
		const next = this.accessDeniedPrompt.filter((p) => p.taskId !== taskId);
		this.accessDeniedPrompt = next.length > 0 ? next : null;
	}

	dismissAccessDeniedPrompt(): void {
		this.accessDeniedPrompt = null;
		this.pendingStartTargetIds = null;
	}

	async answerAccessDenied(choice: AccessDeniedChoice, rememberChoice = false): Promise<void> {
		const targetIds = this.pendingStartTargetIds;
		this.pendingStartTargetIds = null;
		this.accessDeniedPrompt = null;
		if (rememberChoice && this.settingsState.current.accessDeniedMode !== choice) {
			await this.settingsState.save({
				...this.settingsState.current,
				accessDeniedMode: choice,
			});
		}
		if (targetIds !== null) {
			this.executeStartItems(targetIds, choice === "retry");
			return;
		}
		await this.executeStartQueue(choice === "retry");
	}

	private resetItemToIdle(item: VideoItem): void {
		this.clearRetryTimer(item.id);
		this.pendingAction.delete(item.id);
		this.dismissAccessDenied(item.id);
		item.status = "idle";
		item.progress = 0;
		item.error = "";
		item.warning = "";
		item.detail = "";
		item.retries = 0;
		item.accessDenied = false;
		item.skipOnStartAll = false;
	}

	clearKnownAccessDenied(): number {
		const clearedIds: number[] = [];
		const urlsToClear = new Set(this.knownAccessDenied.keys());
		for (const item of this.items) {
			if (
				item.status !== "extracting" &&
				item.status !== "downloading" &&
				item.status !== "queued" &&
				(item.accessDenied ||
					urlsToClear.has(item.url) ||
					(item.status === "failed" && isAccessDeniedError(item.error)))
			) {
				this.resetItemToIdle(item);
				clearedIds.push(item.id);
			}
		}
		const clearedCount = Math.max(this.knownAccessDenied.size, clearedIds.length);
		this.knownAccessDenied.clear();
		this.accessDeniedPrompt = null;
		this.pendingStartTargetIds = null;
		if (clearedIds.length > 0) {
			void clearRuntimeTasks(clearedIds).catch(() => {});
		}
		void this.persist();
		return clearedCount;
	}

	setSkipOnStartAll(id: number, skip: boolean): void {
		const item = this.items.find((i) => i.id === id);
		if (!item || item.status !== "failed") return;
		if (item.accessDenied && !skip) {
			this.knownAccessDenied.delete(item.url);
			this.resetItemToIdle(item);
			void clearRuntimeTasks([id]).catch(() => {});
			void this.persist();
			return;
		}
		item.skipOnStartAll = skip;
		this.dismissAccessDenied(id);
		void this.persist();
	}

	private syncSummary(): void {
		let queued = 0;
		let completed = 0;
		let failed = 0;
		const includeAccessDenied = this.settingsState.current.accessDeniedMode !== "skip";
		let startable = 0;
		for (const item of this.items) {
			if (item.status === "queued") {
				queued += 1;
			} else if (item.status === "completed") {
				completed += 1;
			} else if (item.status === "failed") {
				failed += 1;
			}
			if (this.isItemEligibleForStartAll(item, includeAccessDenied)) {
				startable += 1;
			}
		}
		void syncQueueSummary(queued, completed, failed, startable).catch(() => {});
		this.syncWindowProgress();
	}

	private syncWindowProgress(): void {
		if (typeof document !== "undefined") {
			document.title = this.hasGlobalProgress ? `${this.overallProgress}% · Spout` : "Spout";
		}
		if (!this.hasGlobalProgress) {
			void setWindowProgress(null);
		} else if (this.downloadingCount === 0 && this.batchCompletedCount === 0) {
			void setWindowProgress(0, true);
		} else {
			void setWindowProgress(this.overallProgress);
		}
	}

	private enqueueBatch(ids: number[]): void {
		if (ids.length === 0) return;
		if (!this.hasGlobalProgress) {
			this.batchIds = [...new Set(ids)];
			return;
		}
		const merged = new Set(this.batchIds);
		for (const id of ids) merged.add(id);
		this.batchIds = [...merged];
	}

	private finalizeBatchIfIdle(): void {
		if (this.activeCount === 0 && !this.hasRunnableWork()) {
			this.scheduledQueue = [];
			this.batchIds = [];
			this.syncWindowProgress();
		}
	}

	private hasRunnableWork(): boolean {
		return this.retryTimers.size > 0 || this.items.some((i) => i.status === "queued");
	}

	private resetForQueue(item: VideoItem): void {
		this.knownAccessDenied.delete(item.url);
		this.resetItemToIdle(item);
		item.status = "queued";
		item.outputPath = "";
	}

	private pushScheduled(ids: number[], prioritize = false): void {
		const idSet = new Set(ids);
		const without = this.scheduledQueue.filter((id) => !idSet.has(id));
		this.scheduledQueue = prioritize ? [...ids, ...without] : [...without, ...ids];
	}

	private makeItem(
		url: string,
		customTitle = "",
		id?: number,
		outputFormat?: OutputFormat,
	): VideoItem {
		const itemId = id ?? this.nextId++;
		return {
			id: itemId,
			url,
			title: "",
			customTitle: customTitle.trim(),
			...(outputFormat ? { outputFormat } : {}),
			status: "idle",
			progress: 0,
			detail: "",
			outputPath: "",
			error: "",
			warning: "",
			retries: 0,
		};
	}

	private persist(): Promise<void> {
		this.syncSummary();
		const snapshot: PersistedQueueEntry[] = this.items.map((i) => ({
			id: i.id,
			url: i.url,
			status: i.status,
			progress: i.progress,
			...(i.title ? { title: i.title } : {}),
			...(i.customTitle ? { customTitle: i.customTitle } : {}),
			...(i.outputFormat ? { outputFormat: i.outputFormat } : {}),
			...(i.detail ? { detail: i.detail } : {}),
			...(i.outputPath ? { outputPath: i.outputPath } : {}),
			...(i.error ? { error: i.error } : {}),
			...(i.warning ? { warning: i.warning } : {}),
			...(i.accessDenied ? { accessDenied: true } : {}),
			...(i.skipOnStartAll ? { skipOnStartAll: true } : {}),
		}));
		const accessDeniedUrls = Array.from(this.knownAccessDenied.values());
		this.persistChain = this.persistChain
			.then(() => saveQueueState({ items: snapshot, accessDeniedUrls }))
			.catch(() => {});
		return this.persistChain;
	}

	addInput(rawText: string): AddInputResult {
		const parsed = parseQueueInput(rawText);
		if (parsed.parseError) {
			return {
				added: 0,
				duplicates: 0,
				accessDenied: 0,
				invalid: [],
				parseError: parsed.parseError,
			};
		}

		const existing = new SvelteSet(
			this.items.filter((i) => i.status !== "completed").map((i) => i.url),
		);
		let added = 0;
		let duplicates = 0;
		let accessDenied = 0;
		const newlyAdded: VideoItem[] = [];

		for (const entry of parsed.entries) {
			if (existing.has(entry.url)) {
				duplicates += 1;
				continue;
			}
			existing.add(entry.url);
			const newItem = this.makeItem(
				entry.url,
				entry.customTitle ?? "",
				undefined,
				entry.outputFormat,
			);
			const knownDenied = this.knownAccessDenied.get(entry.url);
			if (knownDenied) {
				newItem.status = "failed";
				newItem.error = knownDenied.error;
				newItem.accessDenied = true;
				newItem.skipOnStartAll = true;
				accessDenied += 1;
			}
			newlyAdded.push(newItem);
			added += 1;
		}

		if (newlyAdded.length > 0) {
			this.items = [...this.items, ...newlyAdded];
			void this.persist();
		}

		return {
			added,
			duplicates,
			accessDenied,
			invalid: parsed.invalid,
			parseError: null,
		};
	}

	private applyFormatChange(item: VideoItem, nextRawFormat: OutputFormat | undefined): void {
		const defaultFmt = this.settingsState.current.outputFormat;
		const prevEffective =
			item.outputFormat ?? splitTitleAndFormat(item.outputPath).format ?? defaultFmt;
		const nextEffective = nextRawFormat ?? defaultFmt;
		item.outputFormat = nextRawFormat;

		if (prevEffective !== nextEffective && (item.status === "completed" || item.progress > 0)) {
			item.status = "idle";
			item.progress = 0;
			item.detail = "";
			item.error = "";
			item.warning = "";
			item.outputPath = "";
			item.retries = 0;
			void clearRuntimeTasks([item.id]).catch(() => {});
		}
	}

	setCustomTitle(id: number, nextTitle: string): void {
		const item = this.items.find((i) => i.id === id);
		if (!item || item.status === "extracting" || item.status === "downloading") return;
		const parsed = splitTitleAndFormat(nextTitle);
		item.customTitle = parsed.stem;
		if (parsed.format && !isDocumentItem(item) && !isDocumentFormat(parsed.format)) {
			this.applyFormatChange(item, parsed.format);
		}
		void this.persist();
	}

	setOutputFormat(id: number, format: OutputFormat | undefined): void {
		const item = this.items.find((i) => i.id === id);
		if (!item || item.status === "extracting" || item.status === "downloading") return;
		if (isDocumentItem(item)) return;
		if (isDocumentFormat(format)) return;
		this.applyFormatChange(item, format);
		void this.persist();
	}

	removeItem(id: number): void {
		const target = this.items.find((i) => i.id === id);
		if (!target || target.status === "extracting" || target.status === "downloading") return;
		this.clearRetryTimer(id);
		this.pendingAction.delete(id);
		this.dismissAccessDenied(id);
		this.dismissConflict(id);
		this.scheduledQueue = this.scheduledQueue.filter((sid) => sid !== id);
		this.items = this.items.filter((i) => i.id !== id);
		this.batchIds = this.batchIds.filter((bid) => bid !== id);
		void clearRuntimeTasks([id]).catch(() => {});
		void this.persist();
	}

	removeItems(ids: number[]): void {
		const idSet = new SvelteSet(ids);
		const removableIds = this.items
			.filter((i) => idSet.has(i.id) && i.status !== "extracting" && i.status !== "downloading")
			.map((i) => i.id);
		for (const id of removableIds) {
			this.clearRetryTimer(id);
			this.pendingAction.delete(id);
			this.dismissAccessDenied(id);
			this.dismissConflict(id);
		}
		this.scheduledQueue = this.scheduledQueue.filter((sid) => !idSet.has(sid));
		this.items = this.items.filter(
			(i) => !idSet.has(i.id) || i.status === "extracting" || i.status === "downloading",
		);
		this.batchIds = this.batchIds.filter((bid) => !idSet.has(bid));
		void clearRuntimeTasks(removableIds).catch(() => {});
		void this.persist();
	}

	clearCompleted(): void {
		const completedIds = this.items.filter((i) => i.status === "completed").map((i) => i.id);
		const completedSet = new Set(completedIds);
		this.items = this.items.filter((i) => i.status !== "completed");
		this.batchIds = this.batchIds.filter((bid) => !completedSet.has(bid));
		void clearRuntimeTasks(completedIds).catch(() => {});
		void this.persist();
	}

	resetAuthVerified(): void {
		this.sessionAuthVerified = false;
	}

	resetAll(): void {
		this.sessionAuthVerified = false;
		this.paused = false;
		this.clearAllRetryTimers();
		this.clearAllCountdowns();
		this.pendingAction.clear();
		this.scheduledQueue = [];
		this.batchIds = [];
		this.conflictQueue = [];
		this.accessDeniedPrompt = null;
		this.pendingStartTargetIds = null;
		this.knownAccessDenied.clear();
		this.items = [];
		this.nextId = 1;
		this.syncSummary();
		this.syncWindowProgress();
	}

	private hasRequiredDependencies(targetItems?: VideoItem[]): boolean {
		const browserOnly =
			targetItems !== undefined &&
			targetItems.length > 0 &&
			targetItems.every((i) => isDocumentItem(i) || isTranscriptItem(i));
		if (browserOnly) {
			if (!this.settingsState.deps.browserOk) {
				toast.error("Chromium is missing. Check Settings.");
				return false;
			}
			return true;
		}
		const downloader = this.settingsState.current.downloader;
		const missing = getMissingRequiredTools(downloader, this.settingsState.deps);
		if (missing.length > 0) {
			toast.error(`Missing ${formatMissingTools(missing, downloader)}. Check Settings.`);
			return false;
		}
		return true;
	}

	startItem(id: number): void {
		const item = this.items.find((i) => i.id === id);
		if (
			!item ||
			item.status === "extracting" ||
			item.status === "downloading" ||
			item.status === "queued"
		) {
			return;
		}
		if (!this.hasRequiredDependencies([item])) return;

		this.paused = false;
		this.resetForQueue(item);
		this.pushScheduled([id], true);
		this.enqueueBatch([id]);
		this.syncSummary();
		this.pumpQueue();
	}

	retryItem(id: number): void {
		this.startItem(id);
	}

	private isItemEligibleForStartAll(item: VideoItem, includeAccessDenied: boolean): boolean {
		if (item.status === "idle" || item.status === "stopped") return true;
		if (item.status !== "failed") return false;
		if (!item.skipOnStartAll) return true;
		return item.accessDenied ? includeAccessDenied : false;
	}

	private async executeStartQueue(includeAccessDenied: boolean): Promise<void> {
		const pendingRun = this.items.filter(
			(i) =>
				this.isItemEligibleForStartAll(i, includeAccessDenied) ||
				i.status === "queued" ||
				i.status === "extracting" ||
				i.status === "downloading",
		);
		if (pendingRun.length === 0) return;
		if (!this.hasRequiredDependencies(pendingRun)) return;

		const newlyQueuedIds: number[] = [];
		const runIds: number[] = [];
		for (const item of this.items) {
			if (this.isItemEligibleForStartAll(item, includeAccessDenied)) {
				this.resetForQueue(item);
				newlyQueuedIds.push(item.id);
				runIds.push(item.id);
			} else if (
				item.status === "queued" ||
				item.status === "extracting" ||
				item.status === "downloading"
			) {
				runIds.push(item.id);
			}
		}
		this.paused = false;
		this.pushScheduled(newlyQueuedIds, false);
		this.enqueueBatch(runIds);
		this.syncSummary();
		this.pumpQueue();
	}

	async startQueue(): Promise<void> {
		const denied = this.accessDeniedItems.filter((i) => i.skipOnStartAll);
		const mode = this.settingsState.current.accessDeniedMode ?? "ask";

		if (denied.length > 0 && mode === "ask") {
			this.pendingStartTargetIds = null;
			this.accessDeniedPrompt = denied.map((i) => ({
				taskId: i.id,
				title: i.customTitle || i.title || i.url,
				url: i.url,
				error: i.error,
			}));
			return;
		}

		await this.executeStartQueue(mode === "retry");
	}

	private executeStartItems(ids: number[], includeAccessDenied: boolean): void {
		const idSet = new Set(ids);
		const candidates = this.items.filter(
			(i) =>
				idSet.has(i.id) &&
				i.status !== "extracting" &&
				i.status !== "downloading" &&
				i.status !== "queued",
		);
		if (candidates.length === 0) return;

		const nonCompleted = candidates.filter((i) => i.status !== "completed");
		const baseTargets = nonCompleted.length > 0 ? nonCompleted : candidates;
		const targets =
			baseTargets.length > 1 && !includeAccessDenied
				? baseTargets.filter((i) => !(i.status === "failed" && i.accessDenied && i.skipOnStartAll))
				: baseTargets;
		if (targets.length === 0 || !this.hasRequiredDependencies(targets)) return;

		const runIds: number[] = [];
		for (const item of targets) {
			this.resetForQueue(item);
			runIds.push(item.id);
		}

		this.paused = false;
		this.pushScheduled(runIds, false);
		this.enqueueBatch(runIds);
		this.syncSummary();
		this.pumpQueue();
	}

	startItems(ids: number[]): void {
		if (ids.length === 0) return;
		const idSet = new Set(ids);
		const candidates = this.items.filter(
			(i) =>
				idSet.has(i.id) &&
				i.status !== "extracting" &&
				i.status !== "downloading" &&
				i.status !== "queued",
		);
		if (candidates.length === 0) return;

		const nonCompleted = candidates.filter((i) => i.status !== "completed");
		const targets = nonCompleted.length > 0 ? nonCompleted : candidates;
		if (targets.length > 1) {
			const denied = targets.filter(
				(i) => i.status === "failed" && Boolean(i.accessDenied) && Boolean(i.skipOnStartAll),
			);
			const mode = this.settingsState.current.accessDeniedMode ?? "ask";
			if (denied.length > 0 && mode === "ask") {
				this.pendingStartTargetIds = targets.map((t) => t.id);
				this.accessDeniedPrompt = denied.map((i) => ({
					taskId: i.id,
					title: i.customTitle || i.title || i.url,
					url: i.url,
					error: i.error,
				}));
				return;
			}
			this.executeStartItems(
				targets.map((t) => t.id),
				mode === "retry",
			);
			return;
		}

		this.executeStartItems(
			targets.map((t) => t.id),
			true,
		);
	}

	private dequeueNextRunnable(): VideoItem | undefined {
		const deferred: number[] = [];
		let picked: VideoItem | undefined;
		const remaining = [...this.scheduledQueue];
		while (remaining.length > 0) {
			const nextId = remaining.shift();
			if (nextId === undefined) break;
			if (this.retryTimers.has(nextId)) {
				deferred.push(nextId);
				continue;
			}
			const found = this.items.find((i) => i.id === nextId && i.status === "queued");
			if (found) {
				picked = found;
				break;
			}
		}
		this.scheduledQueue = [...deferred, ...remaining];
		if (picked) return picked;
		return this.items.find((i) => i.status === "queued" && !this.retryTimers.has(i.id));
	}

	private formatBatchCompleteSummary(completed: VideoItem[], failedCount = 0): string {
		return formatBatchCompleteSummary(
			completed,
			this.settingsState.current.outputFormat,
			this.settingsState.resolvedOutputDir(),
			failedCount,
		);
	}

	private pumpQueue(): void {
		if (this.paused) return;
		const configured = Math.max(1, Math.min(3, this.settingsState.current.concurrency));
		// Gate concurrency to 1 until the first item verifies sign-in so we never open multiple login tabs.
		const maxConcurrent = this.sessionAuthVerified ? configured : 1;
		while (this.activeCount < maxConcurrent) {
			const next = this.dequeueNextRunnable();
			if (!next) break;
			if (!this.batchIds.includes(next.id)) {
				this.batchIds = [...this.batchIds, next.id];
			}
			void this.runSingleItem(next);
		}

		if (this.activeCount === 0 && !this.hasRunnableWork() && this.pausedCount === 0) {
			const batchCompleted = this.batchItems.filter((i) => i.status === "completed");
			const batchFailed = this.batchItems.filter((i) => i.status === "failed");
			this.scheduledQueue = [];
			this.batchIds = [];
			void this.persist();
			if (this.settingsState.current.notifyOnComplete && batchCompleted.length > 0) {
				void notifyOs(
					"Spout Queue Complete",
					this.formatBatchCompleteSummary(batchCompleted, batchFailed.length),
				);
			}
		}
	}

	private async runSingleItem(item: VideoItem): Promise<void> {
		item.status = "extracting";
		item.progress = 0;
		item.error = "";
		item.warning = "";
		item.detail = "Starting Chromium";
		void this.persist();

		const snapshotSettings = { ...this.settingsState.current };
		const gen = this.runGeneration;

		try {
			await startVideoDownload(
				item.id,
				item.url,
				item.customTitle || null,
				item.outputFormat ?? null,
				snapshotSettings,
			);
			if (gen !== this.runGeneration) {
				void cancelDownload(item.id).catch(() => {});
			}
		} catch (err) {
			if (item.status === "extracting" || item.status === "downloading") {
				this.handleFailure(item, String(err));
			}
		}
	}

	private handleStartedEvent(item: VideoItem, outputPath: string): void {
		this.clearCountdown(item.id);
		this.knownAccessDenied.delete(item.url);
		item.accessDenied = false;
		item.skipOnStartAll = false;
		item.warning = "";
		item.status = "downloading";
		item.outputPath = outputPath;
		this.syncDocumentFormat(item, outputPath);
		this.syncWindowProgress();
		void this.persist();
		if (!this.sessionAuthVerified) {
			this.sessionAuthVerified = true;
			this.pumpQueue();
		}
	}

	private handleProgressEvent(item: VideoItem, percent: number, detail: string): void {
		item.status = "downloading";
		item.progress = percent;
		const parsedCountdown = parseRetryCountdown(detail);
		if (parsedCountdown) {
			item.detail = parsedCountdown.format(parsedCountdown.remainingSecs);
			this.setCountdown(item.id, parsedCountdown.remainingSecs, parsedCountdown.format);
		} else {
			this.clearCountdown(item.id);
			item.detail = detail;
		}
		this.syncWindowProgress();
	}

	private handleCompletedEvent(item: VideoItem, outputPath: string): void {
		this.clearCountdown(item.id);
		const action = this.pendingAction.get(item.id);
		this.pendingAction.delete(item.id);
		this.dismissConflict(item.id);
		if (action === "restart") {
			this.requeueForRestart(item);
			return;
		}
		this.knownAccessDenied.delete(item.url);
		item.accessDenied = false;
		item.skipOnStartAll = false;
		item.status = "completed";
		item.progress = 100;
		item.detail = "";
		item.outputPath = outputPath;
		this.syncDocumentFormat(item, outputPath);
		void this.persist();
		this.sessionAuthVerified = true;
		this.pumpQueue();
		this.finalizeBatchIfIdle();
	}

	private handleWarningEvent(item: VideoItem, warning: string): void {
		const next = warning.trim();
		if (!next) return;
		if (!item.warning) {
			item.warning = next;
		} else if (!item.warning.includes(next)) {
			item.warning = `${item.warning}; ${next}`;
		}
		const label = item.customTitle || item.title || "Download";
		toast.warning(`${label}: ${next}`);
		void this.persist();
	}

	private syncDocumentFormat(item: VideoItem, pathOrTitle: string): void {
		const parsed = splitTitleAndFormat(pathOrTitle);
		if (isDocumentFormat(parsed.format)) {
			item.outputFormat = parsed.format;
		}
	}

	private handleEventById(ev: DownloadEvent): void {
		const item = this.items.find((i) => i.id === ev.data.id);
		if (!item) return;
		if (isStoppedOrIdle(item) && STALE_WHILE_STOPPED_EVENTS.has(ev.event)) return;

		switch (ev.event) {
			case "extracting":
				item.status = "extracting";
				item.detail = ev.data.detail;
				this.syncWindowProgress();
				break;
			case "metadata":
				item.title = ev.data.title;
				this.syncDocumentFormat(item, ev.data.title);
				void this.persist();
				break;
			case "started":
				this.handleStartedEvent(item, ev.data.outputPath);
				break;
			case "progress":
				this.handleProgressEvent(item, ev.data.percent, ev.data.detail);
				break;
			case "completed":
				this.handleCompletedEvent(item, ev.data.outputPath);
				break;
			case "warning":
				this.handleWarningEvent(item, ev.data.warning);
				break;
			case "stopped":
				this.handleStoppedEvent(item);
				break;
			case "authClosed":
				this.handleAuthClosed(item, ev.data.error);
				break;
			case "accessDenied":
				this.handleAccessDenied(item, ev.data.error);
				break;
			case "failed":
				this.handleFailure(item, ev.data.error);
				break;
		}
	}

	private requeueForRestart(item: VideoItem): void {
		this.clearRetryTimer(item.id);
		this.resetForQueue(item);
		item.detail = "Restarting with updated settings";
		this.pushScheduled([item.id], true);
		this.enqueueBatch([item.id]);
		void this.persist();
		this.pumpQueue();
	}

	private handleStoppedEvent(item: VideoItem): void {
		this.clearCountdown(item.id);
		const action = this.pendingAction.get(item.id);
		this.pendingAction.delete(item.id);
		this.dismissConflict(item.id);

		if (action === "restart") {
			this.requeueForRestart(item);
			return;
		}
		if (action === "pause") {
			item.status = "paused";
			item.detail = "Paused";
			void this.persist();
			this.syncWindowProgress();
			if (!this.paused) {
				this.pumpQueue();
			}
			return;
		}

		if (isStoppedOrIdle(item)) {
			this.finalizeBatchIfIdle();
			return;
		}
		item.status = "stopped";
		item.progress = 0;
		item.detail = "";
		void this.persist();
		this.pumpQueue();
		this.finalizeBatchIfIdle();
	}

	private pauseRunState(excludeId?: number): void {
		this.runGeneration += 1;
		this.paused = false;
		this.clearAllRetryTimers();
		this.pendingAction.clear();
		this.conflictQueue = [];
		this.scheduledQueue = [];
		this.batchIds = [];
		for (const item of this.items) {
			if (item.id === excludeId) continue;
			if (item.status === "extracting" || item.status === "downloading") {
				item.status = "stopped";
				item.progress = 0;
				item.detail = "";
			} else if (item.status === "queued" || item.status === "paused") {
				item.status = "idle";
				item.progress = 0;
				item.detail = "";
			}
		}
	}

	private handleAuthClosed(item: VideoItem, _error: string): void {
		if (this.pendingAction.has(item.id)) {
			this.handleStoppedEvent(item);
			return;
		}

		// Closing the sign-in window is an explicit user pause: cancel remaining run instead of popping Chromium back up.
		this.sessionAuthVerified = false;
		const hadActiveRun = this.queuedCount > 0 || this.activeCount > 1;
		this.pauseRunState(item.id);
		void stopAllDownloads().catch(() => {});

		item.progress = 0;
		item.detail = "";
		item.status = "stopped";
		item.error = "";
		if (hadActiveRun) {
			toast.info("Sign-in window closed — downloads paused");
		}

		this.syncWindowProgress();
		void this.persist();
	}

	private scheduleRetry(item: VideoItem, maxRetries: number, error = ""): void {
		this.clearRetryTimer(item.id);
		item.retries += 1;
		const delayMs = retryBackoffMs(item.retries, error);
		const delaySecs = Math.max(1, Math.ceil(delayMs / 1000));
		const throttleReason = throttleReasonLabel(error);
		const prefix = throttleReason
			? `${throttleReason} — retry ${item.retries}/${maxRetries}`
			: `Retry ${item.retries}/${maxRetries}`;
		const format = (secs: number) =>
			secs <= 0 ? `${prefix} now…` : `${prefix} in ${formatCountdownSeconds(secs)}`;
		item.status = "queued";
		item.progress = 0;
		item.detail = format(delaySecs);
		this.setCountdown(item.id, delaySecs, format);
		void this.persist();
		const timer = setTimeout(() => {
			this.clearCountdown(item.id);
			this.retryTimers.delete(item.id);
			this.retryCount = this.retryTimers.size;
			const current = this.items.find((i) => i.id === item.id);
			if (current && current.status === "queued") {
				current.detail = throttleReason
					? `${throttleReason} — queued to retry ${current.retries}/${maxRetries}`
					: `Waiting to retry ${current.retries}/${maxRetries}`;
				this.pushScheduled([item.id], true);
				this.pumpQueue();
			} else {
				this.finalizeBatchIfIdle();
			}
		}, delayMs);
		this.retryTimers.set(item.id, timer);
		this.retryCount = this.retryTimers.size;
	}

	private handleAccessDenied(item: VideoItem, error: string): void {
		// Always skip over access-denied items during an active run and remember the denied URL across passes.
		item.accessDenied = true;
		item.skipOnStartAll = true;
		this.knownAccessDenied.set(item.url, {
			url: item.url,
			error,
			deniedAt: Date.now(),
		});
		this.handleFailure(item, error, false);
	}

	private handleFailure(item: VideoItem, error: string, allowRetry = true): void {
		this.clearCountdown(item.id);
		const action = this.pendingAction.get(item.id);
		this.pendingAction.delete(item.id);
		if (allowRetry && action === "restart") {
			this.requeueForRestart(item);
			return;
		}
		if (action !== "restart" && isStoppedOrIdle(item)) {
			return;
		}
		if (allowRetry && isAccessDeniedError(error)) {
			this.handleAccessDenied(item, error);
			return;
		}
		if (!isAccessDeniedError(error)) {
			item.accessDenied = false;
			item.skipOnStartAll = false;
			this.knownAccessDenied.delete(item.url);
		}
		const maxRetries = Math.min(4, Math.max(1, this.settingsState.current.retryCount || 3));
		if (
			allowRetry &&
			this.settingsState.current.retryOnFail &&
			isRetriableFailure(error) &&
			item.retries < maxRetries
		) {
			this.scheduleRetry(item, maxRetries, error);
			return;
		}

		item.status = "failed";
		item.progress = 0;
		item.error = error;
		item.detail = "";
		const label = item.customTitle || item.title || "Download";
		toast.error(`${label} failed: ${error}`);
		if (this.settingsState.current.notifyOnComplete) {
			void notifyOs("Spout Download Failed", `${label}: ${error}`);
		}
		void this.persist();
		this.pumpQueue();
		this.finalizeBatchIfIdle();
	}

	async pauseItem(id: number): Promise<void> {
		this.clearRetryTimer(id);
		this.scheduledQueue = this.scheduledQueue.filter((sid) => sid !== id);
		const item = this.items.find((i) => i.id === id);
		if (!item) return;

		if (item.status === "queued") {
			item.status = "paused";
			item.detail = "Paused";
			void this.persist();
			this.syncWindowProgress();
			return;
		}

		if (item.status === "extracting" || item.status === "downloading") {
			this.pendingAction.set(id, "pause");
			item.detail = "Pausing…";
			try {
				await cancelDownload(id);
			} catch (err) {
				this.pendingAction.delete(id);
				toast.error(`Pause failed: ${formatError(err)}`);
			}
		}
	}

	resumeItem(id: number): void {
		const item = this.items.find((i) => i.id === id);
		if (!item || item.status !== "paused") return;
		if (!this.hasRequiredDependencies([item])) return;

		this.paused = false;
		item.status = "queued";
		item.detail = "Resuming…";
		this.pushScheduled([id], true);
		this.enqueueBatch([id]);
		this.syncSummary();
		void this.persist();
		this.pumpQueue();
	}

	async pauseAll(): Promise<void> {
		this.paused = true;
		this.runGeneration += 1;
		this.clearAllRetryTimers();

		const active = [...this.activeItems];
		for (const item of active) {
			this.pendingAction.set(item.id, "pause");
			item.detail = "Pausing…";
		}
		if (active.length > 0) {
			try {
				await Promise.all(active.map((item) => cancelDownload(item.id)));
			} catch (err) {
				for (const item of active) {
					if (this.pendingAction.get(item.id) === "pause") {
						this.pendingAction.delete(item.id);
					}
				}
				toast.error(`Pause failed: ${formatError(err)}`);
			}
		}
		this.syncWindowProgress();
		await this.persist();
	}

	resumeQueue(): void {
		const paused = this.pausedItems;
		const targets = [...paused, ...this.queuedItems];
		if (targets.length === 0) {
			this.paused = false;
			this.syncWindowProgress();
			return;
		}
		if (!this.hasRequiredDependencies(targets)) return;

		this.paused = false;
		if (paused.length > 0) {
			const pausedIds = paused.map((i) => i.id);
			for (const item of paused) {
				item.status = "queued";
				item.detail = "Resuming…";
			}
			this.pushScheduled(pausedIds, true);
			this.enqueueBatch(pausedIds);
		}
		this.syncSummary();
		void this.persist();
		this.pumpQueue();
	}

	async stopItem(id: number): Promise<void> {
		this.clearRetryTimer(id);
		this.scheduledQueue = this.scheduledQueue.filter((sid) => sid !== id);
		const item = this.items.find((i) => i.id === id);
		if (!item) return;

		if (item.status === "queued" || item.status === "paused") {
			this.batchIds = this.batchIds.filter((bid) => bid !== id);
			item.status = "idle";
			item.progress = 0;
			item.detail = "";
			void this.persist();
			this.finalizeBatchIfIdle();
			return;
		}

		if (item.status === "extracting" || item.status === "downloading") {
			this.pendingAction.set(id, "stop");
			item.detail = "Stopping…";
			try {
				await cancelDownload(id);
			} catch (err) {
				this.pendingAction.delete(id);
				toast.error(`Stop failed: ${formatError(err)}`);
			}
		}
	}

	private promoteNextIdleAfter(afterIds: number[], limit: number): VideoItem[] {
		const activeSet = new Set(afterIds);
		const maxIdx = Math.max(-1, ...afterIds.map((id) => this.items.findIndex((i) => i.id === id)));
		const ordered =
			maxIdx >= 0 ? [...this.items.slice(maxIdx + 1), ...this.items.slice(0, maxIdx)] : this.items;
		const picked: VideoItem[] = [];
		for (const candidate of ordered) {
			if (picked.length >= limit) break;
			if (!activeSet.has(candidate.id) && candidate.status === "idle") {
				picked.push(candidate);
			}
		}
		return picked;
	}

	async skipItem(id: number): Promise<void> {
		const item = this.items.find((i) => i.id === id);
		if (!item) return;
		this.clearRetryTimer(id);

		if (item.status !== "extracting" && item.status !== "downloading") {
			this.startItem(id);
			return;
		}

		if (this.queuedCount === 0) {
			const nextItems = this.promoteNextIdleAfter([id], 1);
			if (nextItems.length > 0) {
				for (const nextItem of nextItems) {
					this.resetForQueue(nextItem);
				}
				const nextIds = nextItems.map((i) => i.id);
				this.pushScheduled(nextIds, false);
				this.enqueueBatch(nextIds);
			}
		}

		this.pendingAction.set(id, "skip");
		try {
			await cancelDownload(id);
		} catch (err) {
			this.pendingAction.delete(id);
			toast.error(`Skip failed: ${formatError(err)}`);
		}
	}

	async applySettingsUpdate(
		prev: AppSettings,
		next: AppSettings,
		mode: ActiveDownloadApplyMode = "continue",
	): Promise<void> {
		const active = [...this.activeItems];
		if (active.length === 0) {
			if (this.queuedCount > 0) {
				this.pumpQueue();
			}
			return;
		}

		if (mode === "continue") {
			if (next.concurrency > prev.concurrency && this.queuedCount > 0) {
				this.pumpQueue();
			}
			return;
		}

		if (mode === "restart") {
			for (const item of active) {
				this.clearRetryTimer(item.id);
				this.pendingAction.set(item.id, "restart");
				item.detail = "Restarting with updated settings";
			}
			try {
				await Promise.all(active.map((item) => cancelDownload(item.id)));
				toast.info("Restarting active downloads with new settings");
			} catch (err) {
				for (const item of active) {
					if (this.pendingAction.get(item.id) === "restart") {
						this.pendingAction.delete(item.id);
					}
				}
				toast.error(`Restart failed: ${formatError(err)}`);
			}
			return;
		}

		const slots = Math.max(1, Math.min(3, next.concurrency));
		const activeIds = active.map((i) => i.id);
		const needed = Math.max(0, slots - this.queuedCount);
		if (needed > 0) {
			const nextItems = this.promoteNextIdleAfter(activeIds, needed);
			if (nextItems.length > 0) {
				for (const nextItem of nextItems) {
					this.resetForQueue(nextItem);
				}
				const nextIds = nextItems.map((i) => i.id);
				this.pushScheduled(nextIds, false);
				this.enqueueBatch(nextIds);
			}
		}
		for (const item of active) {
			this.clearRetryTimer(item.id);
			this.pendingAction.set(item.id, "skip");
		}
		try {
			await Promise.all(active.map((item) => cancelDownload(item.id)));
			toast.info("Skipped current downloads — starting next with new settings");
		} catch (err) {
			for (const item of active) {
				if (this.pendingAction.get(item.id) === "skip") {
					this.pendingAction.delete(item.id);
				}
			}
			toast.error(`Skip failed: ${formatError(err)}`);
		}
	}

	clearQueued(): void {
		this.clearAllRetryTimers();
		const queuedIds = new Set(this.queuedItems.map((i) => i.id));
		if (queuedIds.size === 0) return;
		this.scheduledQueue = this.scheduledQueue.filter((id) => !queuedIds.has(id));
		this.batchIds = this.batchIds.filter((id) => !queuedIds.has(id));
		for (const item of this.items) {
			if (item.status === "queued") {
				item.status = "idle";
				item.detail = "";
			}
		}
		void this.persist();
		this.finalizeBatchIfIdle();
	}

	async stopAll(): Promise<void> {
		this.pauseRunState();
		try {
			await stopAllDownloads();
		} catch (err) {
			toast.error(`Stop failed: ${formatError(err)}`);
		}
		this.syncWindowProgress();
		await this.persist();
	}
}
