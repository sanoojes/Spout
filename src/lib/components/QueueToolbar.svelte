<script lang="ts">
	import type { Component } from "svelte";
	import EraserIcon from "@lucide/svelte/icons/eraser";
	import ExternalLinkIcon from "@lucide/svelte/icons/external-link";
	import EyeClosedIcon from "@lucide/svelte/icons/eye-closed";
	import EyeIcon from "@lucide/svelte/icons/eye";
	import EyeOffIcon from "@lucide/svelte/icons/eye-off";
	import FolderOpenIcon from "@lucide/svelte/icons/folder-open";
	import ListFilterIcon from "@lucide/svelte/icons/list-filter";
	import PlayIcon from "@lucide/svelte/icons/play";
	import SearchIcon from "@lucide/svelte/icons/search";
	import Trash2Icon from "@lucide/svelte/icons/trash-2";
	import XIcon from "@lucide/svelte/icons/x";
	import type { StatusCounts, StatusFilterKey } from "$lib/components/queue-table";
	import { Badge } from "$lib/components/ui/badge";
	import { Button, type ButtonVariant } from "$lib/components/ui/button";
	import * as DropdownMenu from "$lib/components/ui/dropdown-menu";
	import * as InputGroup from "$lib/components/ui/input-group";
	import * as Tooltip from "$lib/components/ui/tooltip";
	import { cn } from "$lib/utils";
	import type { QueueLinkDisplay } from "$lib/types";

	interface Props {
		hasItems: boolean;
		completedCount: number;
		selectedCount: number;
		signInPending: boolean;
		counts: StatusCounts;
		globalFilter: string;
		statusFilters: StatusFilterKey[];
		linkDisplay: QueueLinkDisplay;
		onGlobalFilterChange: (value: string) => void;
		onStatusFiltersChange: (value: StatusFilterKey[]) => void;
		onCycleLinkDisplay: () => void;
		onFocusBrowser: () => void;
		onStartSelected: () => void;
		onRemoveSelected: () => void;
		onClearCompleted: () => void;
		onOpenFolder: () => void;
	}

	let {
		hasItems,
		completedCount,
		selectedCount,
		signInPending,
		counts,
		globalFilter,
		statusFilters,
		linkDisplay,
		onGlobalFilterChange,
		onStatusFiltersChange,
		onCycleLinkDisplay,
		onFocusBrowser,
		onStartSelected,
		onRemoveSelected,
		onClearCompleted,
		onOpenFolder,
	}: Props = $props();

	let linkToggleLabel = $derived(
		linkDisplay === "show"
			? "Links: Shown (click to redact)"
			: linkDisplay === "redact"
				? "Links: Redacted (click to hide)"
				: "Links: Hidden (click to show)",
	);

	const STATUS_OPTIONS: { value: StatusFilterKey; label: string; dotClass: string }[] = [
		{ value: "active", label: "Active", dotClass: "bg-signal" },
		{ value: "queued", label: "Queued", dotClass: "bg-signal/55" },
		{ value: "pending", label: "Pending", dotClass: "bg-muted-foreground/60" },
		{ value: "done", label: "Done", dotClass: "bg-positive" },
		{ value: "failed", label: "Failed", dotClass: "bg-destructive" },
	];

	let searchOpen = $state(false);
	let showSearchInput = $derived(searchOpen || globalFilter.length > 0);
	let selectedOptions = $derived(STATUS_OPTIONS.filter((opt) => statusFilters.includes(opt.value)));

	function focusSearchInput(node: HTMLElement) {
		if (node instanceof HTMLInputElement) {
			node.focus();
		}
	}

	function closeSearch() {
		if (globalFilter) onGlobalFilterChange("");
		searchOpen = false;
	}

	function toggleStatus(key: StatusFilterKey, checked: boolean) {
		if (checked) {
			if (!statusFilters.includes(key)) {
				onStatusFiltersChange([...statusFilters, key]);
			}
		} else {
			onStatusFiltersChange(statusFilters.filter((k) => k !== key));
		}
	}
</script>

{#snippet toolbarAction(
	label: string,
	Icon: Component,
	variant: ButtonVariant,
	disabled: boolean,
	onclick: () => void,
	ariaLabel = label,
	badgeCount?: number,
)}
	<div class="sm:hidden">
		<Tooltip.Root>
			<Tooltip.Trigger>
				{#snippet child({ props })}
					{#if disabled}
						<span {...props} class="inline-flex w-fit">
							<Button size="icon-sm" {variant} disabled aria-label={ariaLabel}>
								<Icon />
							</Button>
						</span>
					{:else}
						<Button {...props} size="icon-sm" {variant} {onclick} aria-label={ariaLabel}>
							<Icon />
						</Button>
					{/if}
				{/snippet}
			</Tooltip.Trigger>
			<Tooltip.Content>{label}</Tooltip.Content>
		</Tooltip.Root>
	</div>

	<Button class="hidden sm:inline-flex" size="sm" {variant} {disabled} {onclick}>
		<Icon data-icon="inline-start" />
		{label}
		{#if badgeCount !== undefined}
			<span class="tabular-nums">({badgeCount})</span>
		{/if}
	</Button>
{/snippet}

<div
	class="bg-background relative flex items-center justify-between gap-3 border-b px-4 py-3 sm:px-6"
>
	<div class="flex min-w-0 flex-1 items-center gap-2">
		{#if hasItems}
			<DropdownMenu.Root>
				<DropdownMenu.Trigger>
					{#snippet child({ props })}
						<Button
							{...props}
							size="sm"
							variant={selectedOptions.length > 0 ? "secondary" : "outline"}
						>
							<ListFilterIcon data-icon="inline-start" />
							{#if selectedOptions.length === 1}
								<span class="inline-flex items-center gap-2 pl-0.5">
									<span class={cn("size-2 shrink-0 rounded-full", selectedOptions[0].dotClass)}
									></span>
									<span>{selectedOptions[0].label}</span>
								</span>
							{:else}
								<span>Status</span>
								{#if selectedOptions.length > 1}
									<span
										class="inline-flex items-center gap-1 pl-0.5"
										aria-label={`${selectedOptions.length} statuses active`}
									>
										{#each selectedOptions as opt (opt.value)}
											<span class={cn("size-2 shrink-0 rounded-full", opt.dotClass)}></span>
										{/each}
									</span>
								{/if}
							{/if}
						</Button>
					{/snippet}
				</DropdownMenu.Trigger>
				<DropdownMenu.Content align="start" class="w-52">
					<DropdownMenu.Group>
						<DropdownMenu.Label class="px-2 py-2">Status</DropdownMenu.Label>
					</DropdownMenu.Group>
					<DropdownMenu.Separator />
					<DropdownMenu.Group>
						{#each STATUS_OPTIONS as opt (opt.value)}
							{@const count = counts[opt.value]}
							<DropdownMenu.CheckboxItem
								class="py-2"
								checked={statusFilters.includes(opt.value)}
								onCheckedChange={(v) => toggleStatus(opt.value, Boolean(v))}
							>
								<span class="flex flex-1 items-center justify-between gap-4 pr-1">
									<span class="inline-flex items-center gap-2">
										<span class={cn("size-2 shrink-0 rounded-full", opt.dotClass)}></span>
										<span>{opt.label}</span>
									</span>
									<span class="text-muted-foreground text-xs tabular-nums">{count}</span>
								</span>
							</DropdownMenu.CheckboxItem>
						{/each}
					</DropdownMenu.Group>
					{#if statusFilters.length > 0}
						<DropdownMenu.Separator />
						<DropdownMenu.Group>
							<DropdownMenu.Item class="py-2" onclick={() => onStatusFiltersChange([])}>
								Clear filters
							</DropdownMenu.Item>
						</DropdownMenu.Group>
					{/if}
				</DropdownMenu.Content>
			</DropdownMenu.Root>

			{#if showSearchInput}
				<div
					class="max-sm:bg-background max-sm:absolute max-sm:inset-x-4 max-sm:z-20 sm:w-56 md:w-64"
				>
					<InputGroup.Root class="h-8">
						<InputGroup.Addon>
							<SearchIcon />
						</InputGroup.Addon>
						<InputGroup.Input
							class="h-full"
							placeholder="Search"
							aria-label="Filter queue"
							value={globalFilter}
							oninput={(e) => onGlobalFilterChange(e.currentTarget.value)}
							onblur={() => {
								if (!globalFilter.trim()) searchOpen = false;
							}}
							onkeydown={(e) => {
								if (e.key === "Escape") {
									e.preventDefault();
									closeSearch();
								}
							}}
							{@attach focusSearchInput}
						/>
						<InputGroup.Addon align="inline-end">
							<InputGroup.Button size="icon-xs" onclick={closeSearch} aria-label="Close search">
								<XIcon />
							</InputGroup.Button>
						</InputGroup.Addon>
					</InputGroup.Root>
				</div>
			{:else}
				<Tooltip.Root>
					<Tooltip.Trigger>
						{#snippet child({ props })}
							<Button
								{...props}
								size="icon-sm"
								variant="outline"
								onclick={() => (searchOpen = true)}
								aria-label="Search queue"
							>
								<SearchIcon />
							</Button>
						{/snippet}
					</Tooltip.Trigger>
					<Tooltip.Content>Search</Tooltip.Content>
				</Tooltip.Root>
			{/if}

			<Tooltip.Root>
				<Tooltip.Trigger>
					{#snippet child({ props })}
						<Button
							{...props}
							size="icon-sm"
							variant={linkDisplay === "show" ? "outline" : "secondary"}
							onclick={onCycleLinkDisplay}
							aria-label={linkToggleLabel}
						>
							{#if linkDisplay === "show"}
								<EyeIcon />
							{:else if linkDisplay === "redact"}
								<EyeClosedIcon />
							{:else}
								<EyeOffIcon />
							{/if}
						</Button>
					{/snippet}
				</Tooltip.Trigger>
				<Tooltip.Content>{linkToggleLabel}</Tooltip.Content>
			</Tooltip.Root>
		{:else}
			<div class="text-muted-foreground flex items-center gap-2 text-xs">
				<span>Queue</span>
				<Badge variant="secondary" class="tabular-nums">0</Badge>
			</div>
		{/if}
	</div>

	<div class="flex shrink-0 items-center gap-2">
		{#if signInPending}
			{@render toolbarAction(
				"Open browser",
				ExternalLinkIcon,
				"outline",
				false,
				onFocusBrowser,
				"Open Chromium window for sign-in",
			)}
		{/if}
		{#if selectedCount > 0}
			{@render toolbarAction(
				"Start",
				PlayIcon,
				"secondary",
				false,
				onStartSelected,
				`Start ${selectedCount} selected`,
				selectedCount,
			)}
			{@render toolbarAction(
				"Remove",
				Trash2Icon,
				"destructive",
				false,
				onRemoveSelected,
				`Remove ${selectedCount} selected`,
				selectedCount,
			)}
		{/if}

		{@render toolbarAction(
			"Clear done",
			EraserIcon,
			"ghost",
			completedCount === 0,
			onClearCompleted,
		)}

		{@render toolbarAction(
			"Folder",
			FolderOpenIcon,
			"outline",
			false,
			onOpenFolder,
			"Open downloads folder",
		)}
	</div>
</div>
