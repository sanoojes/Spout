import {
	columnFilteringFeature,
	constructFilterFn,
	createColumnHelper,
	createFilteredRowModel,
	filterFn_includesString,
	globalFilteringFeature,
	renderSnippet,
	rowSelectionFeature,
	rowSortingFeature,
	tableFeatures,
	type HeaderContext,
	type Row,
	type SortingState,
	type Table,
} from "@tanstack/svelte-table";
import type { Snippet } from "svelte";
import type { VideoItem } from "$lib/types";

export type StatusFilterKey = "active" | "queued" | "pending" | "done" | "failed";

export interface StatusCounts {
	all: number;
	active: number;
	queued: number;
	pending: number;
	done: number;
	failed: number;
}

const statusGroupFilterFn = constructFilterFn({
	filter: (rowValue, filterValue) => {
		const selected = Array.isArray(filterValue) ? (filterValue as StatusFilterKey[]) : [];
		if (selected.length === 0) return true;
		const status = String(rowValue ?? "");
		return selected.some((key) => {
			switch (key) {
				case "active":
					return status === "downloading" || status === "extracting";
				case "queued":
					return status === "queued" || status === "paused";
				case "pending":
					return status === "idle" || status === "stopped";
				case "done":
					return status === "completed";
				case "failed":
					return status === "failed";
			}
		});
	},
});

export const queueFeatures = tableFeatures({
	columnFilteringFeature,
	globalFilteringFeature,
	rowSelectionFeature,
	rowSortingFeature,
	filteredRowModel: createFilteredRowModel(),
	filterFns: {
		includesString: filterFn_includesString,
		statusGroup: statusGroupFilterFn,
	},
});

const nameCollator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

const STATUS_RANK: Record<VideoItem["status"], number> = {
	downloading: 0,
	extracting: 1,
	paused: 2,
	queued: 3,
	idle: 4,
	stopped: 5,
	completed: 6,
	failed: 7,
};

function compareByColumn(a: VideoItem, b: VideoItem, colId: string): number {
	switch (colId) {
		case "name": {
			const aName = `${a.customTitle || a.title || ""}\n${a.url}`;
			const bName = `${b.customTitle || b.title || ""}\n${b.url}`;
			return nameCollator.compare(aName, bName);
		}
		case "status":
			return STATUS_RANK[a.status] - STATUS_RANK[b.status];
		case "progress":
			return a.progress - b.progress;
		default:
			return 0;
	}
}

export function sortQueueItemIds(items: readonly VideoItem[], sorting: SortingState): number[] {
	if (sorting.length === 0) return [];
	const indexed = items.map((item, index) => ({ item, index }));
	indexed.sort((a, b) => {
		for (const sort of sorting) {
			const cmp = compareByColumn(a.item, b.item, sort.id);
			if (cmp !== 0) return sort.desc ? -cmp : cmp;
		}
		return a.index - b.index;
	});
	return indexed.map((entry) => entry.item.id);
}

export type QueueTableInstance = Table<typeof queueFeatures, VideoItem>;
export type QueueRowModel = Row<typeof queueFeatures, VideoItem>;
// Use `any` for TValue because shared sortable header accepts string, enum, and number columns.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type QueueHeaderContext = HeaderContext<typeof queueFeatures, VideoItem, any>;

const columnHelper = createColumnHelper<typeof queueFeatures, VideoItem>();

interface QueueColumnSnippets {
	selectAllHeader: Snippet<[QueueTableInstance]>;
	selectCell: Snippet<[QueueRowModel]>;
	sortableHeader: Snippet<[{ label: string; header: QueueHeaderContext }]>;
	nameCell: Snippet<[VideoItem]>;
	statusCell: Snippet<[VideoItem]>;
	progressCell: Snippet<[VideoItem]>;
	actionsCell: Snippet<[VideoItem]>;
}

export function createQueueColumns(snippets: QueueColumnSnippets) {
	return columnHelper.columns([
		columnHelper.display({
			id: "select",
			header: ({ table }) => renderSnippet(snippets.selectAllHeader, table),
			cell: ({ row }) => renderSnippet(snippets.selectCell, row),
		}),
		columnHelper.accessor((row) => `${row.customTitle || row.title || ""}\n${row.url}`, {
			id: "name",
			header: (ctx) => renderSnippet(snippets.sortableHeader, { label: "File", header: ctx }),
			cell: ({ row }) => renderSnippet(snippets.nameCell, row.original),
		}),
		columnHelper.accessor("status", {
			id: "status",
			filterFn: "statusGroup",
			header: (ctx) => renderSnippet(snippets.sortableHeader, { label: "Status", header: ctx }),
			cell: ({ row }) => renderSnippet(snippets.statusCell, row.original),
		}),
		columnHelper.accessor("progress", {
			id: "progress",
			header: (ctx) => renderSnippet(snippets.sortableHeader, { label: "Progress", header: ctx }),
			cell: ({ row }) => renderSnippet(snippets.progressCell, row.original),
		}),
		columnHelper.display({
			id: "actions",
			header: "",
			cell: ({ row }) => renderSnippet(snippets.actionsCell, row.original),
		}),
	]);
}
