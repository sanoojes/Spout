<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import { toast } from 'svelte-sonner';
	import { copyToClipboard } from '$lib/api/tauri';
	import { Button } from '$lib/components/ui/button';
	import { formatLogLine } from '$lib/state/logs.svelte';
	import { cn, formatError } from '$lib/utils';
	import type { LogEntry } from '$lib/types';

	interface Props {
		entry: LogEntry;
	}

	let { entry }: Props = $props();
	let copied = $state(false);

	let levelClass = $derived(
		entry.level === 'ERROR'
			? 'text-destructive'
			: entry.level === 'WARN'
				? 'text-warning'
				: 'text-muted-foreground',
	);

	async function handleCopy() {
		try {
			await copyToClipboard(formatLogLine(entry));
			copied = true;
			toast.success('Log line copied');
			setTimeout(() => {
				copied = false;
			}, 1000);
		} catch (err) {
			toast.error(`Copy failed: ${formatError(err)}`);
		}
	}
</script>

<div
	class="group hover:bg-muted/60 flex items-start gap-3 rounded px-2 py-1 leading-relaxed transition-colors duration-150 ease-out"
>
	<span class="text-muted-foreground w-16 shrink-0 tabular-nums">
		{entry.timestamp}
	</span>
	<span class={cn('w-12 shrink-0 font-medium', levelClass)}>
		{entry.level}
	</span>
	<span class="min-w-0 flex-1 break-words whitespace-pre-wrap">
		{entry.message}
	</span>
	<Button
		size="icon-xs"
		variant="ghost"
		class="shrink-0 opacity-0 transition-opacity duration-150 ease-out group-hover:opacity-100 focus-visible:opacity-100"
		onclick={handleCopy}
		aria-label="Copy log line"
	>
		{#if copied}
			<CheckIcon />
		{:else}
			<CopyIcon />
		{/if}
	</Button>
</div>
