import { clearLogs, saveLogsToFile, subscribeLogs } from '$lib/api/tauri';
import type { LogEntry } from '$lib/types';

const MAX_UI_LOGS = 1000;

export type LogLevelKey = 'INFO' | 'WARN' | 'ERROR';

export function formatLogLine(entry: LogEntry): string {
	return `[${entry.timestamp}] [${entry.level}] ${entry.message}`;
}

export class LogsState {
	entries = $state.raw<LogEntry[]>([]);
	filter = $state('');
	levelFilters = $state<LogLevelKey[]>([]);
	private subscribed = false;
	private channelUnsubscribe: (() => void) | null = null;

	counts = $derived.by(() => {
		let info = 0;
		let warn = 0;
		let error = 0;
		for (const e of this.entries) {
			if (e.level === 'ERROR') error += 1;
			else if (e.level === 'WARN') warn += 1;
			else info += 1;
		}
		return { all: this.entries.length, info, warn, error };
	});

	filtered = $derived.by(() => {
		const q = this.filter.trim().toLowerCase();
		const levels = this.levelFilters;
		return this.entries.filter((e) => {
			if (levels.length > 0 && !levels.includes(e.level as LogLevelKey)) return false;
			if (q && !e.message.toLowerCase().includes(q)) return false;
			return true;
		});
	});

	formatFiltered(): string {
		return this.filtered.map(formatLogLine).join('\n');
	}

	async init(): Promise<void> {
		if (this.subscribed) return;
		this.subscribed = true;
		let active = true;
		this.channelUnsubscribe = () => {
			active = false;
		};
		const snapshot = await subscribeLogs((entry) => {
			if (!active) return;
			const next = [...this.entries, entry];
			this.entries = next.length > MAX_UI_LOGS ? next.slice(next.length - MAX_UI_LOGS) : next;
		});
		if (active) {
			this.entries = snapshot;
		}
	}

	destroy(): void {
		this.channelUnsubscribe?.();
		this.channelUnsubscribe = null;
		this.subscribed = false;
	}

	async saveFiltered(): Promise<string | null> {
		const text = this.formatFiltered();
		if (!text) return null;
		return saveLogsToFile(text);
	}

	async clearAll(): Promise<void> {
		await clearLogs();
		this.clear();
	}

	clear(): void {
		this.entries = [];
		this.filter = '';
		this.levelFilters = [];
	}
}
