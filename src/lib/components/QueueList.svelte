<script lang="ts">
	import ArrowDownIcon from "@lucide/svelte/icons/arrow-down";
	import ArrowUpIcon from "@lucide/svelte/icons/arrow-up";
	import FolderSearchIcon from "@lucide/svelte/icons/folder-search";
	import ListVideoIcon from "@lucide/svelte/icons/list-video";
	import PlusIcon from "@lucide/svelte/icons/plus";
	import {
		createTable,
		FlexRender,
		type RowSelectionState,
		type SortingState,
	} from "@tanstack/svelte-table";
	import { createVirtualizer } from "@tanstack/svelte-virtual";
	import { tick } from "svelte";
	import { get } from "svelte/store";
	import { toast } from "svelte-sonner";
	import { ensureOutputDir, openSystemPath } from "$lib/api/tauri";
	import QueueActionsCell from "$lib/components/QueueActionsCell.svelte";
	import QueueNameCell from "$lib/components/QueueNameCell.svelte";
	import QueueProgressCell from "$lib/components/QueueProgressCell.svelte";
	import QueueRowContextMenu from "$lib/components/QueueRowContextMenu.svelte";
	import QueueStatusCell from "$lib/components/QueueStatusCell.svelte";
	import QueueToolbar from "$lib/components/QueueToolbar.svelte";
	import {
		createQueueColumns,
		queueFeatures,
		type QueueHeaderContext,
		type QueueRowModel,
		type QueueTableInstance,
		sortQueueItemIds,
		type StatusCounts,
		type StatusFilterKey,
	} from "$lib/components/queue-table";
	import { Button } from "$lib/components/ui/button";
	import { Checkbox } from "$lib/components/ui/checkbox";
	import * as Empty from "$lib/components/ui/empty";
	import * as Table from "$lib/components/ui/table";
	import { splitTitleAndFormat } from "$lib/formats";
	import { cn, formatError } from "$lib/utils";
	import type { OutputFormat, QueueLinkDisplay, VideoItem, VideoStatus } from "$lib/types";

	interface Props {
		items: VideoItem[];
		queuePositions: Map<number, number>;
		completedCount: number;
		signInPending: boolean;
		outputDir: string;
		defaultFormat: OutputFormat;
		linkDisplay: QueueLinkDisplay;
		onCycleLinkDisplay: () => void;
		onFocusBrowser: () => void;
		onOpenAddUrls: () => void;
		onOpenFolderImport: () => void;
		onClearCompleted: () => void;
		onRemove: (id: number) => void;
		onRemoveMany: (ids: number[]) => void;
		onStart: (id: number) => void;
		onStartMany: (ids: number[]) => void;
		onPause: (id: number) => void;
		onResume: (id: number) => void;
		onStop: (id: number) => void;
		onSkip: (id: number) => void;
		onRetry: (id: number) => void;
		onToggleSkipOnStartAll: (id: number, skip: boolean) => void;
		onRename: (id: number, customTitle: string) => void;
		onSetFormat: (id: number, format: OutputFormat | undefined) => void;
	}

	let {
		items,
		queuePositions,
		completedCount,
		signInPending,
		outputDir,
		defaultFormat,
		linkDisplay,
		onCycleLinkDisplay,
		onFocusBrowser,
		onOpenAddUrls,
		onOpenFolderImport,
		onClearCompleted,
		onRemove,
		onRemoveMany,
		onStart,
		onStartMany,
		onPause,
		onResume,
		onStop,
		onSkip,
		onRetry,
		onToggleSkipOnStartAll,
		onRename,
		onSetFormat,
	}: Props = $props();

	let editingId = $state<number | null>(null);
	let editingValue = $state("");
	let highlightedId = $state<number | null>(null);
	let highlightTimer: ReturnType<typeof setTimeout> | null = null;
	let shiftPressed = false;
	let tableContainerRef = $state<HTMLDivElement | undefined>(undefined);

	const columns = createQueueColumns({
		selectAllHeader,
		selectCell,
		sortableHeader,
		nameCell,
		statusCell,
		progressCell,
		actionsCell,
	});

	let sorting = $state<SortingState>([]);
	let pinnedOrderIds = $state<number[]>([]);

	// Lock sorted positions until the user explicitly changes sort order so progress/completion ticks stay put.
	const orderedItems = $derived.by(() => {
		if (pinnedOrderIds.length === 0) return items;
		const byId = new Map(items.map((item) => [item.id, item]));
		const ordered: VideoItem[] = [];
		for (const id of pinnedOrderIds) {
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

	const tableData = $derived(
		orderedItems.map((item) => {
			void item.id;
			void item.status;
			void item.progress;
			void item.detail;
			void item.title;
			void item.customTitle;
			void item.outputFormat;
			void item.error;
			void item.warning;
			void item.accessDenied;
			void item.skipOnStartAll;
			return item;
		}),
	);

	const table = createTable({
		features: queueFeatures,
		columns,
		getRowId: (row) => String(row.id),
		get data() {
			return tableData;
		},
		manualSorting: true,
		state: {
			get sorting() {
				return sorting;
			},
		},
		onSortingChange: (updater) => {
			const next = typeof updater === "function" ? updater(sorting) : updater;
			sorting = next;
			pinnedOrderIds = sortQueueItemIds(items, next);
		},
		enableRowSelection: (row) => !isRowActive(row.original.status),
		globalFilterFn: "includesString",
		getColumnCanGlobalFilter: (column) => column.id === "name" || column.id === "status",
	});

	const rows = $derived(table.getRowModel().rows);

	const ROW_HEIGHT = 64;

	const rowVirtualizer = createVirtualizer<HTMLDivElement, HTMLTableRowElement>({
		count: 0,
		getScrollElement: () => tableContainerRef ?? null,
		estimateSize: () => ROW_HEIGHT,
		overscan: 8,
		getItemKey: (index) => index,
	});

	// The store adapter does not track getter options; push reactive inputs cleanly without clearing cached state.
	$effect(() => {
		const currentRows = rows;
		const container = tableContainerRef ?? null;
		get(rowVirtualizer).setOptions({
			count: currentRows.length,
			getScrollElement: () => container,
			getItemKey: (index) => currentRows[index]?.id ?? index,
		});
	});
	const globalFilter = $derived(String(table.atoms.globalFilter.get() ?? ""));
	const columnFilters = $derived(table.atoms.columnFilters.get() ?? []);
	const rowSelection = $derived(table.atoms.rowSelection.get() ?? {});

	const statusFilters = $derived.by((): StatusFilterKey[] => {
		const found = columnFilters.find((f) => f.id === "status");
		return Array.isArray(found?.value) ? (found.value as StatusFilterKey[]) : [];
	});

	const statusCounts = $derived.by((): StatusCounts => {
		let active = 0;
		let queued = 0;
		let pending = 0;
		let done = 0;
		let failed = 0;
		for (const item of items) {
			if (item.status === "downloading" || item.status === "extracting") active += 1;
			else if (item.status === "queued" || item.status === "paused") queued += 1;
			else if (item.status === "idle" || item.status === "stopped") pending += 1;
			else if (item.status === "completed") done += 1;
			else if (item.status === "failed") failed += 1;
		}
		return {
			all: items.length,
			active,
			queued,
			pending,
			done,
			failed,
		};
	});

	const selectedIds = $derived(
		Object.entries(rowSelection)
			.filter(([, selected]) => selected)
			.map(([id]) => Number(id))
			.filter((id) => items.some((i) => i.id === id && !isRowActive(i.status))),
	);

	function isRowActive(status: VideoStatus): boolean {
		return status === "extracting" || status === "downloading";
	}

	function startEdit(item: VideoItem) {
		if (isRowActive(item.status)) return;
		editingId = item.id;
		editingValue = splitTitleAndFormat(item.customTitle || item.title).stem;
	}

	function commitEdit(item: VideoItem) {
		if (editingId !== item.id) return;
		const parsed = splitTitleAndFormat(editingValue.trim());
		if (parsed.format) {
			onSetFormat(item.id, parsed.format);
		}
		const baseStem = splitTitleAndFormat(item.title).stem;
		if (parsed.stem && parsed.stem !== baseStem) {
			onRename(item.id, parsed.stem);
		} else if (item.customTitle) {
			onRename(item.id, "");
		}
		editingId = null;
	}

	function setStatusFilters(next: StatusFilterKey[]) {
		table.getColumn("status")?.setFilterValue(next.length === 0 ? undefined : next);
	}

	function resetFilters() {
		table.setGlobalFilter("");
		table.getColumn("status")?.setFilterValue(undefined);
	}

	function highlightRow(id: number) {
		if (highlightTimer) clearTimeout(highlightTimer);
		highlightedId = id;
		highlightTimer = setTimeout(() => {
			if (highlightedId === id) {
				highlightedId = null;
			}
			highlightTimer = null;
		}, 1800);
	}

	export async function scrollToItem(id: number): Promise<void> {
		if (!items.some((i) => i.id === id)) return;
		let idx = rows.findIndex((r) => r.original.id === id);
		if (idx === -1) {
			resetFilters();
			await tick();
			idx = rows.findIndex((r) => r.original.id === id);
		}
		if (idx === -1) return;
		get(rowVirtualizer).scrollToIndex(idx, { align: "center", behavior: "smooth" });
		highlightRow(id);
	}

	function removeRowAndPrune(id: number) {
		onRemove(id);
		table.setRowSelection((old) => {
			const next = { ...old };
			delete next[String(id)];
			return next;
		});
	}

	function removeSelected() {
		if (selectedIds.length === 0) return;
		const removeSet = new Set(selectedIds);
		onRemoveMany(selectedIds);
		table.setRowSelection((old) => {
			const next: RowSelectionState = {};
			for (const [k, v] of Object.entries(old)) {
				if (v && !removeSet.has(Number(k))) next[k] = true;
			}
			return next;
		});
	}

	function startSelected() {
		if (selectedIds.length === 0) return;
		onStartMany(selectedIds);
		table.resetRowSelection();
	}

	function handleClearCompleted() {
		onClearCompleted();
		table.resetRowSelection();
	}

	async function openOutput() {
		if (!outputDir) return;
		try {
			const resolved = await ensureOutputDir(outputDir);
			await openSystemPath(resolved);
		} catch (err) {
			toast.error(`Cannot open folder: ${formatError(err)}`);
		}
	}

	const columnClasses: Record<string, string> = {
		select: "w-9 sm:w-10 shrink-0 justify-center",
		name: "min-w-0 flex-1",
		status: "w-20 sm:w-28 md:w-32 shrink-0",
		progress: "hidden sm:flex sm:w-44 md:w-56 lg:w-64 shrink-0",
		actions: "w-20 sm:w-24 shrink-0 justify-end text-right",
	};
</script>

{#snippet selectAllHeader(tbl: QueueTableInstance)}
	<Checkbox
		checked={tbl.getIsAllRowsSelected()}
		indeterminate={!tbl.getIsAllRowsSelected() && tbl.getIsSomeRowsSelected()}
		onCheckedChange={(v) => tbl.toggleAllRowsSelected(Boolean(v))}
		aria-label="Select all"
	/>
{/snippet}

{#snippet selectCell(row: QueueRowModel)}
	<Checkbox
		checked={row.getIsSelected()}
		disabled={!row.getCanSelect()}
		onpointerdown={(e) => {
			shiftPressed = e.shiftKey;
		}}
		onCheckedChange={(v) => {
			row.getToggleSelectedHandler()({
				shiftKey: shiftPressed,
				target: { checked: Boolean(v) },
			});
			shiftPressed = false;
		}}
		aria-label="Select row"
	/>
{/snippet}

{#snippet sortableHeader({ label, header }: { label: string; header: QueueHeaderContext })}
	{@const sorted = header.column.getIsSorted()}
	<Button
		variant="ghost"
		size="sm"
		class={cn("-ml-2 px-2", sorted ? "text-foreground" : "text-muted-foreground")}
		data-sorted={sorted}
		onclick={header.column.getToggleSortingHandler()}
	>
		{label}
		{#if sorted === "asc"}
			<ArrowUpIcon data-icon="inline-end" />
		{:else if sorted === "desc"}
			<ArrowDownIcon data-icon="inline-end" />
		{/if}
	</Button>
{/snippet}

{#snippet nameCell(item: VideoItem)}
	<QueueNameCell
		{item}
		{defaultFormat}
		{linkDisplay}
		isActive={isRowActive(item.status)}
		isEditing={editingId === item.id}
		bind:editingValue
		onStartEdit={() => startEdit(item)}
		onCommitEdit={() => commitEdit(item)}
		onCancelEdit={() => (editingId = null)}
		onSetFormat={(fmt) => onSetFormat(item.id, fmt)}
	/>
{/snippet}

{#snippet statusCell(item: VideoItem)}
	<QueueStatusCell {item} />
{/snippet}

{#snippet progressCell(item: VideoItem)}
	<QueueProgressCell {item} queuePosition={queuePositions.get(item.id)} {onFocusBrowser} />
{/snippet}

{#snippet actionsCell(item: VideoItem)}
	<QueueActionsCell
		{item}
		{defaultFormat}
		isActive={isRowActive(item.status)}
		onStart={() => onStart(item.id)}
		onPause={() => onPause(item.id)}
		onResume={() => onResume(item.id)}
		onStartEdit={() => startEdit(item)}
		onSetFormat={(fmt) => onSetFormat(item.id, fmt)}
		onRetry={() => onRetry(item.id)}
		onToggleSkipOnStartAll={(skip) => onToggleSkipOnStartAll(item.id, skip)}
		onStop={() => onStop(item.id)}
		onSkip={() => onSkip(item.id)}
		onRemove={() => removeRowAndPrune(item.id)}
	/>
{/snippet}

<div class="flex min-h-0 flex-1 flex-col">
	<QueueToolbar
		hasItems={items.length > 0}
		{completedCount}
		selectedCount={selectedIds.length}
		{signInPending}
		counts={statusCounts}
		{globalFilter}
		{statusFilters}
		{linkDisplay}
		onGlobalFilterChange={(v) => table.setGlobalFilter(v)}
		onStatusFiltersChange={setStatusFilters}
		{onCycleLinkDisplay}
		{onFocusBrowser}
		onStartSelected={startSelected}
		onRemoveSelected={removeSelected}
		onClearCompleted={handleClearCompleted}
		onOpenFolder={openOutput}
	/>

	<div class="flex min-h-0 flex-1 flex-col p-4 sm:px-6 sm:py-4">
		{#if items.length === 0}
			<Empty.Root class="border border-dashed">
				<Empty.Header>
					<Empty.Media variant="icon">
						<ListVideoIcon />
					</Empty.Media>
					<Empty.Title>No downloads queued</Empty.Title>
					<Empty.Description>
						Add SharePoint links, JSON entries, or import a folder
					</Empty.Description>
				</Empty.Header>
				<Empty.Content>
					<div class="flex flex-wrap items-center justify-center gap-2">
						<Button size="sm" onclick={onOpenAddUrls}>
							<PlusIcon data-icon="inline-start" />
							Add URLs
						</Button>
						<Button size="sm" variant="outline" onclick={onOpenFolderImport}>
							<FolderSearchIcon data-icon="inline-start" />
							Import folder
						</Button>
					</div>
				</Empty.Content>
			</Empty.Root>
		{:else}
			<div
				bind:this={tableContainerRef}
				class="bg-card relative max-h-full overflow-x-hidden overflow-y-auto rounded-lg border"
			>
				<table class="grid w-full caption-bottom text-sm">
					<Table.Header class={cn("bg-card sticky top-0 z-10 grid border-b select-none")}>
						{#each table.getHeaderGroups() as headerGroup (headerGroup.id)}
							<Table.Row class={cn("flex w-full items-center border-b-0 hover:bg-transparent")}>
								{#each headerGroup.headers as header (header.id)}
									<Table.Head class={cn("flex items-center", columnClasses[header.column.id])}>
										{#if !header.isPlaceholder}
											<FlexRender {header} />
										{/if}
									</Table.Head>
								{/each}
							</Table.Row>
						{/each}
					</Table.Header>

					{#if rows.length === 0}
						<Table.Body class={cn("grid")}>
							<Table.Row
								class={cn("flex w-full items-center justify-center border-0 hover:bg-transparent")}
							>
								<Table.Cell colspan={columns.length} class={cn("w-full p-0")}>
									<Empty.Root class="border-0 py-10">
										<Empty.Header>
											<Empty.Title class="text-sm">No matching items</Empty.Title>
											<Empty.Description>Adjust your search or status filter</Empty.Description>
										</Empty.Header>
										<Empty.Content>
											<Button size="sm" variant="outline" onclick={resetFilters}>
												Reset filters
											</Button>
										</Empty.Content>
									</Empty.Root>
								</Table.Cell>
							</Table.Row>
						</Table.Body>
					{:else}
						<Table.Body
							class={cn("relative grid")}
							style="height: {$rowVirtualizer.getTotalSize()}px;"
						>
							{#each $rowVirtualizer.getVirtualItems() as virtualRow (virtualRow.key)}
								{@const row = rows[virtualRow.index]}
								{#if row}
									{@const item = row.original}
									<QueueRowContextMenu
										{item}
										{defaultFormat}
										isActive={isRowActive(item.status)}
										rowProps={{
											index: virtualRow.index,
											selected: row.getIsSelected(),
											highlighted: highlightedId === item.id,
											transformY: virtualRow.start,
											isLast: virtualRow.index === rows.length - 1,
										}}
										onStart={() => onStart(item.id)}
										onPause={() => onPause(item.id)}
										onResume={() => onResume(item.id)}
										onStartEdit={() => startEdit(item)}
										onSetFormat={(fmt) => onSetFormat(item.id, fmt)}
										onRetry={() => onRetry(item.id)}
										onToggleSkipOnStartAll={(skip) => onToggleSkipOnStartAll(item.id, skip)}
										onStop={() => onStop(item.id)}
										onSkip={() => onSkip(item.id)}
										onRemove={() => removeRowAndPrune(item.id)}
									>
										{#each row.getAllCells() as cell (cell.id)}
											<Table.Cell class={cn("flex items-center", columnClasses[cell.column.id])}>
												<FlexRender {cell} />
											</Table.Cell>
										{/each}
									</QueueRowContextMenu>
								{/if}
							{/each}
						</Table.Body>
					{/if}
				</table>
			</div>
		{/if}
	</div>
</div>
