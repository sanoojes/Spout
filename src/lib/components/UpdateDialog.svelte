<script lang="ts">
	import DownloadIcon from "@lucide/svelte/icons/download";
	import { Button } from "$lib/components/ui/button";
	import * as Dialog from "$lib/components/ui/dialog";
	import { Progress } from "$lib/components/ui/progress";
	import { Spinner } from "$lib/components/ui/spinner";
	import type { UpdaterState } from "$lib/state/updater.svelte";

	interface Props {
		open: boolean;
		updater: UpdaterState;
		hasActiveDownloads: boolean;
		onInstall: () => Promise<void>;
	}

	let { open = $bindable(), updater, hasActiveDownloads, onInstall }: Props = $props();

	let update = $derived(updater.available);
	let formattedDate = $derived.by(() => {
		if (!update?.date) return "";
		const parsed = new Date(update.date);
		return Number.isNaN(parsed.getTime()) ? update.date : parsed.toLocaleDateString();
	});

	function handleOpenChange(next: boolean) {
		if (!next && updater.installing) return;
		open = next;
	}
</script>

<Dialog.Root bind:open onOpenChange={handleOpenChange}>
	<Dialog.Content
		showCloseButton={!updater.installing}
		onEscapeKeydown={(e) => {
			if (updater.installing) e.preventDefault();
		}}
		onInteractOutside={(e) => {
			if (updater.installing) e.preventDefault();
		}}
		class="sm:max-w-md"
	>
		<Dialog.Header>
			<Dialog.Title>Update available</Dialog.Title>
			<Dialog.Description>
				{#if update}
					Spout v{update.version} is ready to install{formattedDate ? ` (${formattedDate})` : ""}.
					Current version: v{update.currentVersion}.
				{/if}
			</Dialog.Description>
		</Dialog.Header>

		{#if update?.body}
			<div
				class="bg-muted/40 text-muted-foreground max-h-48 overflow-y-auto rounded-md border px-3 py-2.5 text-xs whitespace-pre-wrap"
			>
				{update.body}
			</div>
		{/if}

		{#if updater.installing}
			<div class="flex flex-col gap-1.5">
				<div class="flex items-center justify-between text-xs">
					<span class="text-muted-foreground">Downloading update…</span>
					<span class="font-medium tabular-nums">{updater.progress}%</span>
				</div>
				<Progress value={updater.progress} max={100} class="h-1.5" />
			</div>
		{:else if hasActiveDownloads}
			<p class="text-warning text-xs">
				Active downloads will be stopped before installing and restarting.
			</p>
		{/if}

		<Dialog.Footer class="flex-row justify-end gap-2">
			<Button variant="ghost" disabled={updater.installing} onclick={() => (open = false)}>
				Later
			</Button>
			<Button disabled={!update || updater.installing} onclick={() => void onInstall()}>
				{#if updater.installing}
					<Spinner data-icon="inline-start" />
					Installing
				{:else}
					<DownloadIcon data-icon="inline-start" />
					Install &amp; restart
				{/if}
			</Button>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
