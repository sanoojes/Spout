<script lang="ts">
	import CheckIcon from "@lucide/svelte/icons/check";
	import ExternalLinkIcon from "@lucide/svelte/icons/external-link";
	import TriangleAlertIcon from "@lucide/svelte/icons/triangle-alert";
	import { Button } from "$lib/components/ui/button";
	import { Progress } from "$lib/components/ui/progress";
	import { isRateLimitedDetail } from "$lib/state/queue-helpers";
	import type { VideoItem } from "$lib/types";

	interface Props {
		item: VideoItem;
		queuePosition?: number;
		onFocusBrowser: () => void;
	}

	let { item, queuePosition, onFocusBrowser }: Props = $props();

	let isSignIn = $derived(
		item.status === "extracting" && item.detail.toLowerCase().includes("sign-in"),
	);
	let isRateLimited = $derived(
		(item.status === "downloading" || item.status === "queued") && isRateLimitedDetail(item.detail),
	);
</script>

{#if item.status === "downloading"}
	<div class="flex w-full min-w-0 flex-col gap-1">
		<div class="flex w-full items-center gap-2">
			<Progress value={item.progress} max={100} class="h-1.5 flex-1" />
			<span class="text-foreground w-9 shrink-0 text-right text-xs font-medium tabular-nums">
				{item.progress}%
			</span>
		</div>
		{#if item.detail}
			<span
				class={[
					"truncate text-xs tabular-nums",
					isRateLimited ? "text-warning" : "text-muted-foreground",
				]}
			>
				{item.detail}
			</span>
		{/if}
	</div>
{:else if item.status === "completed"}
	<div class="text-muted-foreground flex items-center gap-1.5 text-xs">
		{#if item.warning}
			<TriangleAlertIcon class="text-warning size-3.5 shrink-0" />
			<span class="text-warning tabular-nums">100%</span>
		{:else}
			<CheckIcon class="text-positive size-3.5 shrink-0" />
			<span class="tabular-nums">100%</span>
		{/if}
	</div>
{:else if item.status === "extracting"}
	{#if isSignIn}
		<Button size="xs" variant="outline" class="text-warning" onclick={onFocusBrowser}>
			<ExternalLinkIcon data-icon="inline-start" />
			Open browser
		</Button>
	{:else}
		<span class="text-muted-foreground truncate text-xs">
			{item.detail || "Preparing stream"}
		</span>
	{/if}
{:else if item.progress > 0}
	<div class="flex w-full items-center gap-2">
		<Progress value={item.progress} max={100} class="h-1.5 flex-1 opacity-50" />
		<span class="text-muted-foreground w-9 shrink-0 text-right text-xs tabular-nums">
			{item.progress}%
		</span>
	</div>
{:else if item.status === "queued"}
	<span
		class={[
			"truncate text-xs tabular-nums",
			isRateLimited ? "text-warning" : "text-muted-foreground",
		]}
	>
		{item.detail || (queuePosition ? `Up next (#${queuePosition})` : "Waiting for slot")}
	</span>
{:else}
	<span class="text-muted-foreground text-xs">—</span>
{/if}
