<script lang="ts">
	import CheckIcon from "@lucide/svelte/icons/check";
	import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
	import CopyIcon from "@lucide/svelte/icons/copy";
	import EraserIcon from "@lucide/svelte/icons/eraser";
	import ListFilterIcon from "@lucide/svelte/icons/list-filter";
	import SaveIcon from "@lucide/svelte/icons/save";
	import ScrollTextIcon from "@lucide/svelte/icons/scroll-text";
	import SearchIcon from "@lucide/svelte/icons/search";
	import XIcon from "@lucide/svelte/icons/x";
	import type { Component } from "svelte";
	import { toast } from "svelte-sonner";
	import { copyToClipboard } from "$lib/api/tauri";
	import LogRow from "$lib/components/LogRow.svelte";
	import { Badge } from "$lib/components/ui/badge";
	import { Button } from "$lib/components/ui/button";
	import * as DropdownMenu from "$lib/components/ui/dropdown-menu";
	import * as Empty from "$lib/components/ui/empty";
	import * as InputGroup from "$lib/components/ui/input-group";
	import { ScrollArea } from "$lib/components/ui/scroll-area";
	import * as Sheet from "$lib/components/ui/sheet";
	import * as Tooltip from "$lib/components/ui/tooltip";
	import type { LogLevelKey, LogsState } from "$lib/state/logs.svelte";
	import { cn, formatError } from "$lib/utils";

	interface Props {
		open: boolean;
		logsState: LogsState;
	}

	const LEVEL_META: {
		key: LogLevelKey;
		label: string;
		dotClass: string;
		count: (counts: LogsState["counts"]) => number;
	}[] = [
		{ key: "INFO", label: "Info", dotClass: "bg-signal", count: (c) => c.info },
		{ key: "WARN", label: "Warn", dotClass: "bg-warning", count: (c) => c.warn },
		{ key: "ERROR", label: "Error", dotClass: "bg-destructive", count: (c) => c.error },
	];

	let { open = $bindable(), logsState }: Props = $props();
	let copiedAll = $state(false);
	let saving = $state(false);
	let clearing = $state(false);
	let searchOpen = $state(false);

	const hasActiveFilters = $derived(
		logsState.filter.trim().length > 0 || logsState.levelFilters.length > 0,
	);
	const showSearchInput = $derived(searchOpen || logsState.filter.length > 0);

	function focusSearchInput(node: HTMLInputElement) {
		queueMicrotask(() => node.focus());
	}

	function toggleLevel(key: LogLevelKey, checked: boolean) {
		if (checked) {
			if (!logsState.levelFilters.includes(key)) {
				logsState.levelFilters = [...logsState.levelFilters, key];
			}
		} else {
			logsState.levelFilters = logsState.levelFilters.filter((k) => k !== key);
		}
	}

	function resetFilters() {
		logsState.filter = "";
		logsState.levelFilters = [];
		searchOpen = false;
	}

	async function copyAllLogs() {
		const text = logsState.formatFiltered();
		if (!text) return;
		try {
			await copyToClipboard(text);
			copiedAll = true;
			toast.success(
				`Copied ${logsState.filtered.length} log line${logsState.filtered.length === 1 ? "" : "s"}`,
			);
			setTimeout(() => {
				copiedAll = false;
			}, 1200);
		} catch (err) {
			toast.error(`Copy failed: ${formatError(err)}`);
		}
	}

	async function saveAllLogs() {
		if (logsState.filtered.length === 0 || saving) return;
		saving = true;
		try {
			const savedPath = await logsState.saveFiltered();
			if (savedPath) {
				toast.success("Logs saved");
			}
		} catch (err) {
			toast.error(`Save failed: ${formatError(err)}`);
		} finally {
			saving = false;
		}
	}

	async function clearAllLogs() {
		if (logsState.entries.length === 0 || clearing) return;
		clearing = true;
		try {
			await logsState.clearAll();
			toast.success("Logs cleared");
		} catch (err) {
			toast.error(`Clear failed: ${formatError(err)}`);
		} finally {
			clearing = false;
		}
	}
</script>

{#snippet actionButton(
	Icon: Component,
	label: string,
	onclick: () => void,
	disabled: boolean,
	destructive = false,
)}
	<Tooltip.Root>
		<Tooltip.Trigger>
			{#snippet child({ props })}
				<Button
					{...props}
					variant="outline"
					size="icon-sm"
					class={destructive ? "text-destructive hover:text-destructive sm:hidden" : "sm:hidden"}
					{disabled}
					{onclick}
					aria-label={label}
				>
					<Icon />
				</Button>
			{/snippet}
		</Tooltip.Trigger>
		<Tooltip.Content>{label}</Tooltip.Content>
	</Tooltip.Root>
	<Button
		size="sm"
		variant="outline"
		class={destructive
			? "text-destructive hover:text-destructive hidden sm:inline-flex"
			: "hidden sm:inline-flex"}
		{disabled}
		{onclick}
	>
		<Icon data-icon="inline-start" />
		{label}
	</Button>
{/snippet}

<Sheet.Root bind:open>
	<Sheet.Content
		side="right"
		class="flex w-full flex-col gap-4 data-[side=right]:w-full data-[side=right]:sm:max-w-2xl"
	>
		<Sheet.Header class="pb-0 sm:px-6 sm:pt-6">
			<div class="flex items-center gap-2 pr-10">
				<Sheet.Title>Logs</Sheet.Title>
				<Badge variant="secondary" class="tabular-nums">
					{logsState.filtered.length}
				</Badge>
				{#if logsState.counts.error > 0}
					<Badge variant="destructive" class="tabular-nums">
						{logsState.counts.error} error{logsState.counts.error === 1 ? "" : "s"}
					</Badge>
				{/if}
			</div>
			<Sheet.Description>Recent extraction and download activity</Sheet.Description>
		</Sheet.Header>

		<div class="flex min-h-0 flex-1 flex-col gap-4 px-4 pb-4 sm:px-6 sm:pb-6">
			<div class="flex flex-wrap items-center gap-2">
				{#if showSearchInput}
					<InputGroup.Root class="h-8 w-44 sm:w-56">
						<InputGroup.Addon>
							<SearchIcon />
						</InputGroup.Addon>
						<InputGroup.Input
							bind:value={logsState.filter}
							placeholder="Filter logs"
							aria-label="Filter logs"
							{@attach focusSearchInput}
							onblur={() => {
								if (!logsState.filter) searchOpen = false;
							}}
							onkeydown={(e) => {
								if (e.key === "Escape") {
									logsState.filter = "";
									searchOpen = false;
								}
							}}
						/>
						{#if logsState.filter}
							<InputGroup.Addon align="inline-end">
								<InputGroup.Button
									size="icon-xs"
									onclick={() => {
										logsState.filter = "";
										searchOpen = false;
									}}
									aria-label="Clear search"
								>
									<XIcon />
								</InputGroup.Button>
							</InputGroup.Addon>
						{/if}
					</InputGroup.Root>
				{:else}
					<Tooltip.Root>
						<Tooltip.Trigger>
							{#snippet child({ props })}
								<Button
									{...props}
									variant="outline"
									size="icon-sm"
									onclick={() => {
										searchOpen = true;
									}}
									aria-label="Search logs"
								>
									<SearchIcon />
								</Button>
							{/snippet}
						</Tooltip.Trigger>
						<Tooltip.Content>Search logs</Tooltip.Content>
					</Tooltip.Root>
				{/if}

				<DropdownMenu.Root>
					<DropdownMenu.Trigger>
						{#snippet child({ props })}
							<Button {...props} variant="outline" size="sm" class="gap-1.5">
								<ListFilterIcon data-icon="inline-start" />
								Level
								{#if logsState.levelFilters.length > 0}
									<Badge variant="secondary" class="px-1.5 tabular-nums">
										{logsState.levelFilters.length}
									</Badge>
								{/if}
								<ChevronDownIcon data-icon="inline-end" class="opacity-60" />
							</Button>
						{/snippet}
					</DropdownMenu.Trigger>
					<DropdownMenu.Content align="start" class="w-48">
						<DropdownMenu.Group>
							{#each LEVEL_META as meta (meta.key)}
								<DropdownMenu.CheckboxItem
									checked={logsState.levelFilters.includes(meta.key)}
									onCheckedChange={(checked) => toggleLevel(meta.key, Boolean(checked))}
								>
									<span class="flex flex-1 items-center justify-between gap-2">
										<span class="flex items-center gap-2">
											<span class={cn("size-2 rounded-full", meta.dotClass)}></span>
											<span>{meta.label}</span>
										</span>
										<span class="text-muted-foreground text-xs tabular-nums">
											{meta.count(logsState.counts)}
										</span>
									</span>
								</DropdownMenu.CheckboxItem>
							{/each}
						</DropdownMenu.Group>
						{#if logsState.levelFilters.length > 0}
							<DropdownMenu.Separator />
							<DropdownMenu.Group>
								<DropdownMenu.Item onclick={() => (logsState.levelFilters = [])}>
									Clear filters
								</DropdownMenu.Item>
							</DropdownMenu.Group>
						{/if}
					</DropdownMenu.Content>
				</DropdownMenu.Root>

				<div class="ml-auto flex items-center gap-1.5">
					{@render actionButton(
						copiedAll ? CheckIcon : CopyIcon,
						copiedAll ? "Copied" : "Copy",
						copyAllLogs,
						logsState.filtered.length === 0,
					)}
					{@render actionButton(
						SaveIcon,
						"Save",
						saveAllLogs,
						logsState.filtered.length === 0 || saving,
					)}
					{@render actionButton(
						EraserIcon,
						"Clear",
						clearAllLogs,
						logsState.entries.length === 0 || clearing,
						true,
					)}
				</div>
			</div>

			<ScrollArea class="bg-muted/30 min-h-0 flex-1 rounded-md border p-2">
				{#if logsState.filtered.length === 0}
					<Empty.Root>
						<Empty.Header>
							<Empty.Media variant="icon">
								<ScrollTextIcon />
							</Empty.Media>
							<Empty.Title>{hasActiveFilters ? "No matching logs" : "No logs"}</Empty.Title>
							<Empty.Description>
								{hasActiveFilters
									? "Adjust the search or level filter to view entries"
									: "Activity appears here during downloads"}
							</Empty.Description>
						</Empty.Header>
						{#if hasActiveFilters}
							<Empty.Content>
								<Button variant="outline" size="sm" onclick={resetFilters}>Reset filters</Button>
							</Empty.Content>
						{/if}
					</Empty.Root>
				{:else}
					<div class="flex flex-col gap-1 text-xs select-text">
						{#each logsState.filtered as entry, idx (`${idx}-${entry.timestamp}`)}
							<LogRow {entry} />
						{/each}
					</div>
				{/if}
			</ScrollArea>
		</div>
	</Sheet.Content>
</Sheet.Root>
