<script lang="ts">
	import { Spinner } from "$lib/components/ui/spinner";
	import { isRateLimitedDetail } from "$lib/state/queue-helpers";
	import { cn } from "$lib/utils";
	import type { VideoItem } from "$lib/types";

	interface Props {
		item: VideoItem;
	}

	let { item }: Props = $props();

	let attentionKind = $derived.by(() => {
		if (item.status !== "extracting") return null;
		const lower = item.detail.toLowerCase();
		if (lower.includes("sign-in")) return "signin" as const;
		if (lower.includes("verification") || lower.includes("attention needed")) {
			return "verify" as const;
		}
		return null;
	});

	let isRateLimited = $derived(
		(item.status === "downloading" || item.status === "queued") && isRateLimitedDetail(item.detail),
	);

	let isRetrying = $derived(
		item.status === "queued" && item.detail.toLowerCase().includes("retry"),
	);

	let label = $derived.by(() => {
		switch (item.status) {
			case "idle":
				return "Pending";
			case "queued":
				if (isRateLimited) return "Rate-limited";
				return isRetrying ? "Retrying" : "Queued";
			case "paused":
				return "Paused";
			case "extracting":
				if (attentionKind === "signin") return "Sign in";
				if (attentionKind === "verify") return "Verify";
				return "Extracting";
			case "downloading":
				return isRateLimited ? "Rate-limited" : "Downloading";
			case "completed":
				return "Done";
			case "failed":
				return item.accessDenied ? "No access" : "Failed";
			case "stopped":
				return "Stopped";
		}
	});

	let dotClass = $derived.by(() => {
		switch (item.status) {
			case "completed":
				return item.warning ? "bg-warning" : "bg-positive";
			case "failed":
				return item.accessDenied ? "bg-warning" : "bg-destructive";
			case "downloading":
				return isRateLimited ? "bg-warning" : "bg-signal";
			case "extracting":
				return attentionKind ? "bg-warning" : "bg-signal";
			case "queued":
				return isRetrying || isRateLimited ? "bg-warning" : "bg-signal/55";
			case "paused":
				return "bg-warning/80";
			default:
				return "bg-muted-foreground/50";
		}
	});
</script>

<span class="text-foreground inline-flex min-w-0 items-center gap-1.5 text-xs font-medium">
	{#if item.status === "extracting"}
		<Spinner class="text-signal size-3 shrink-0" />
	{:else}
		<span class={cn("size-1.5 shrink-0 rounded-full", dotClass)}></span>
	{/if}
	<span class="truncate">
		{#if item.status === "downloading"}
			<span class="tabular-nums sm:hidden">{item.progress}%</span>
			<span class="hidden sm:inline">{label}</span>
		{:else}
			{label}
		{/if}
	</span>
</span>
