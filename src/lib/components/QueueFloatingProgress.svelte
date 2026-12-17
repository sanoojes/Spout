<script lang="ts">
	import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
	import ChevronUpIcon from "@lucide/svelte/icons/chevron-up";
	import SquareIcon from "@lucide/svelte/icons/square";
	import { Badge } from "$lib/components/ui/badge";
	import { Button } from "$lib/components/ui/button";
	import { Progress } from "$lib/components/ui/progress";
	import { Separator } from "$lib/components/ui/separator";
	import { Spinner } from "$lib/components/ui/spinner";
	import * as Tooltip from "$lib/components/ui/tooltip";
	import type { VideoItem } from "$lib/types";

	interface Props {
		visible: boolean;
		activeItems: VideoItem[];
		queuedItems: VideoItem[];
		completedCount: number;
		totalCount: number;
		overallProgress: number;
		onStop: () => void;
		onSelectItem: (id: number) => void;
	}

	let {
		visible,
		activeItems,
		queuedItems,
		completedCount,
		totalCount,
		overallProgress,
		onStop,
		onSelectItem,
	}: Props = $props();

	let expanded = $state(false);

	$effect(() => {
		if (!visible && expanded) {
			expanded = false;
		}
	});

	let activeCount = $derived(activeItems.length);
	let runningCount = $derived(activeItems.length + queuedItems.length);
	let stopTooltip = $derived(runningCount > 1 ? `Stop all (${runningCount})` : "Stop");
	let downloadingCount = $derived(activeItems.filter((i) => i.status === "downloading").length);
	let hasAttention = $derived(activeItems.some(needsAttention));

	let label = $derived.by(() => {
		if (downloadingCount > 0) {
			return downloadingCount === 1
				? "Downloading 1 file"
				: `Downloading ${downloadingCount} files`;
		}
		if (activeCount > 0) {
			return activeCount === 1 ? "Preparing 1 file" : `Preparing ${activeCount} files`;
		}
		return queuedItems.length > 0 ? `${queuedItems.length} queued` : "Finishing batch";
	});

	function itemTitle(item: VideoItem): string {
		return item.customTitle || item.title || "Preparing stream";
	}

	function needsAttention(item: VideoItem): boolean {
		if (item.status !== "extracting") return false;
		const d = item.detail.toLowerCase();
		return d.includes("sign-in") || d.includes("verification") || d.includes("attention needed");
	}
</script>

{#if visible}
	{#if !expanded}
		<div class="pointer-events-auto fixed right-4 bottom-4 z-30 sm:right-6 sm:bottom-6">
			<Tooltip.Root>
				<Tooltip.Trigger>
					{#snippet child({ props })}
						<Button
							{...props}
							size="sm"
							variant="outline"
							class="bg-card/95 shadow-lg backdrop-blur-sm"
							onclick={() => (expanded = true)}
							aria-label="Expand queue progress"
						>
							{#if hasAttention}
								<span class="bg-warning size-2 shrink-0 rounded-full"></span>
							{:else}
								<Spinner data-icon="inline-start" class="text-signal" />
							{/if}
							<span class="tabular-nums">{completedCount}/{totalCount}</span>
							<span class="text-muted-foreground tabular-nums">{overallProgress}%</span>
							<ChevronUpIcon data-icon="inline-end" />
						</Button>
					{/snippet}
				</Tooltip.Trigger>
				<Tooltip.Content>Show queue progress</Tooltip.Content>
			</Tooltip.Root>
		</div>
	{:else}
		<aside
			aria-label="Queue progress"
			class="bg-card/95 text-card-foreground pointer-events-auto fixed inset-x-4 bottom-4 z-30 ml-auto flex max-w-sm flex-col gap-2.5 rounded-lg border p-3.5 shadow-lg backdrop-blur-sm sm:inset-x-auto sm:right-6 sm:bottom-6 sm:w-96"
		>
			<div class="flex items-center justify-between gap-2">
				<button
					type="button"
					class="focus-visible:ring-ring/50 flex min-w-0 flex-1 items-center gap-2 rounded-sm text-left outline-none focus-visible:ring-3"
					onclick={() => (expanded = false)}
					aria-expanded="true"
				>
					<Spinner class="text-signal size-3.5 shrink-0" />
					<span class="text-foreground truncate text-xs font-medium">{label}</span>
					<Badge variant="secondary" class="shrink-0 tabular-nums">
						{completedCount}/{totalCount}
					</Badge>
				</button>

				<div class="flex shrink-0 items-center gap-1">
					<span class="text-foreground w-9 text-right text-xs font-medium tabular-nums">
						{overallProgress}%
					</span>

					<Tooltip.Root>
						<Tooltip.Trigger>
							{#snippet child({ props })}
								<Button
									{...props}
									size="icon-xs"
									variant="ghost"
									onclick={onStop}
									aria-label={stopTooltip}
								>
									<SquareIcon />
								</Button>
							{/snippet}
						</Tooltip.Trigger>
						<Tooltip.Content>{stopTooltip}</Tooltip.Content>
					</Tooltip.Root>

					<Tooltip.Root>
						<Tooltip.Trigger>
							{#snippet child({ props })}
								<Button
									{...props}
									size="icon-xs"
									variant="ghost"
									onclick={() => (expanded = false)}
									aria-label="Collapse queue progress"
								>
									<ChevronDownIcon />
								</Button>
							{/snippet}
						</Tooltip.Trigger>
						<Tooltip.Content>Collapse</Tooltip.Content>
					</Tooltip.Root>
				</div>
			</div>

			<Progress value={overallProgress} max={100} class="h-1.5" />

			{#if activeItems.length > 0 || queuedItems.length > 0}
				<Separator />

				<div class="flex max-h-56 flex-col gap-1 overflow-y-auto">
					{#each activeItems as item (item.id)}
						{@const attention = needsAttention(item)}
						<button
							type="button"
							onclick={() => onSelectItem(item.id)}
							class="hover:bg-accent/60 focus-visible:ring-ring/50 flex w-full flex-col gap-1 rounded-md px-2 py-1.5 text-left transition-colors outline-none focus-visible:ring-3"
						>
							<div class="flex items-center justify-between gap-2">
								<div class="flex min-w-0 items-center gap-1.5">
									{#if attention}
										<span class="bg-warning size-1.5 shrink-0 rounded-full"></span>
									{:else if item.status === "extracting"}
										<Spinner class="text-signal size-3 shrink-0" />
									{:else}
										<span class="bg-signal size-1.5 shrink-0 rounded-full"></span>
									{/if}
									<span class="text-foreground truncate text-xs font-medium">
										{itemTitle(item)}
									</span>
								</div>

								{#if item.status === "downloading"}
									<span class="text-foreground shrink-0 text-xs font-medium tabular-nums">
										{item.progress}%
									</span>
								{:else}
									<Badge variant="outline" class="shrink-0">
										{attention ? "Attention" : "Extracting"}
									</Badge>
								{/if}
							</div>

							{#if item.status === "downloading"}
								<Progress value={item.progress} max={100} class="h-1" />
							{/if}

							{#if item.detail}
								<span class="text-muted-foreground truncate text-xs tabular-nums">
									{item.detail}
								</span>
							{/if}
						</button>
					{/each}

					{#if queuedItems.length > 0}
						{#if activeItems.length > 0}
							<Separator class="my-1" />
						{/if}
						<div class="text-muted-foreground px-2 py-0.5 text-[11px] font-medium">
							Up next ({queuedItems.length})
						</div>
						{#each queuedItems.slice(0, 5) as item, index (item.id)}
							<button
								type="button"
								onclick={() => onSelectItem(item.id)}
								class="hover:bg-accent/60 focus-visible:ring-ring/50 flex w-full items-center justify-between gap-2 rounded-md px-2 py-1 text-left transition-colors outline-none focus-visible:ring-3"
							>
								<div class="flex min-w-0 items-center gap-1.5">
									<span class="bg-signal/55 size-1.5 shrink-0 rounded-full"></span>
									<span class="text-muted-foreground truncate text-xs">
										{itemTitle(item)}
									</span>
								</div>
								<span class="text-muted-foreground shrink-0 text-xs tabular-nums">
									#{index + 1}
								</span>
							</button>
						{/each}
						{#if queuedItems.length > 5}
							<p class="text-muted-foreground px-2 text-xs tabular-nums">
								+{queuedItems.length - 5} more queued
							</p>
						{/if}
					{/if}
				</div>
			{/if}
		</aside>
	{/if}
{/if}
