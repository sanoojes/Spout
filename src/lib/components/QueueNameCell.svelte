<script lang="ts">
	import PencilIcon from "@lucide/svelte/icons/pencil";
	import FormatMenuAddon from "$lib/components/FormatMenuAddon.svelte";
	import { Badge } from "$lib/components/ui/badge";
	import * as InputGroup from "$lib/components/ui/input-group";
	import { Progress } from "$lib/components/ui/progress";
	import * as Tooltip from "$lib/components/ui/tooltip";
	import { formatExtension, formatLabel, isDocumentItem, splitTitleAndFormat } from "$lib/formats";
	import { isRateLimitedDetail } from "$lib/state/queue-helpers";
	import { redactSharePointUrl } from "$lib/state/queue-input";
	import type { OutputFormat, QueueLinkDisplay, VideoItem } from "$lib/types";

	interface Props {
		item: VideoItem;
		defaultFormat: OutputFormat;
		linkDisplay?: QueueLinkDisplay;
		isActive: boolean;
		isEditing: boolean;
		editingValue: string;
		onStartEdit: () => void;
		onCommitEdit: () => void;
		onCancelEdit: () => void;
		onSetFormat: (format: OutputFormat | undefined) => void;
	}

	let {
		item,
		defaultFormat,
		linkDisplay = "show",
		isActive,
		isEditing,
		editingValue = $bindable(),
		onStartEdit,
		onCommitEdit,
		onCancelEdit,
		onSetFormat,
	}: Props = $props();

	let displayName = $derived(item.customTitle || item.title || "Auto from SharePoint");
	let visibleLink = $derived(
		linkDisplay === "hide"
			? ""
			: linkDisplay === "redact"
				? redactSharePointUrl(item.url)
				: item.url,
	);
	let isDocument = $derived(isDocumentItem(item));
	let activeFormat = $derived(
		isDocument ? "pdf" : formatExtension(item.outputFormat, defaultFormat),
	);
	let fullFilename = $derived.by(() => {
		const raw = item.customTitle || item.title;
		if (!raw) return "Auto from SharePoint";
		return `${splitTitleAndFormat(raw).stem}.${activeFormat}`;
	});

	let formatMenuOpen = $state(false);
	let wasMenuOpen = false;
	let pickedFormat = false;
	let inputEl = $state<HTMLInputElement | null>(null);
	let rootEl = $state<HTMLDivElement | null>(null);

	function focusOnMount(node: HTMLElement) {
		if (node instanceof HTMLInputElement) {
			inputEl = node;
			node.focus();
			node.select();
		}
		return () => {
			if (inputEl === node) inputEl = null;
		};
	}

	$effect(() => {
		if (!isEditing) {
			wasMenuOpen = false;
			pickedFormat = false;
			formatMenuOpen = false;
			return;
		}
		if (wasMenuOpen && !formatMenuOpen) {
			if (pickedFormat) {
				pickedFormat = false;
				requestAnimationFrame(() => inputEl?.focus());
			} else {
				requestAnimationFrame(() => {
					if (!formatMenuOpen && !rootEl?.contains(document.activeElement)) {
						onCommitEdit();
					}
				});
			}
		}
		wasMenuOpen = formatMenuOpen;
	});

	function handleInputBlur() {
		requestAnimationFrame(() => {
			if (formatMenuOpen || rootEl?.contains(document.activeElement)) return;
			onCommitEdit();
		});
	}

	function handleKeydown(e: KeyboardEvent) {
		if (e.key === "Enter") {
			e.preventDefault();
			onCommitEdit();
		} else if (e.key === "Escape") {
			e.preventDefault();
			onCancelEdit();
		}
	}
</script>

<div bind:this={rootEl} class="flex w-full min-w-0 flex-col gap-1 py-1">
	{#if isEditing}
		<InputGroup.Root class="h-8">
			<InputGroup.Input
				bind:value={editingValue}
				placeholder={item.title || "Auto from SharePoint"}
				onblur={handleInputBlur}
				onkeydown={handleKeydown}
				{@attach focusOnMount}
			/>
			<FormatMenuAddon
				format={activeFormat}
				selected={item.outputFormat}
				{defaultFormat}
				allowDefault={!isDocument}
				locked={isDocument}
				bind:menuOpen={formatMenuOpen}
				onSelect={onSetFormat}
				onPicked={() => {
					pickedFormat = true;
				}}
			/>
		</InputGroup.Root>
	{:else}
		<div class="flex min-w-0 items-center gap-2">
			<Tooltip.Root>
				<Tooltip.Trigger>
					{#snippet child({ props })}
						{#if isActive}
							<span {...props} class="text-foreground min-w-0 truncate font-medium">
								{displayName}
							</span>
						{:else}
							<button
								{...props}
								type="button"
								class="group/title text-foreground inline-flex max-w-full min-w-0 items-center gap-1.5 text-left font-medium outline-none hover:underline focus-visible:underline"
								onclick={onStartEdit}
								aria-label={`Rename ${displayName}`}
							>
								<span class="min-w-0 truncate">{displayName}</span>
								<PencilIcon
									class="text-muted-foreground size-3 shrink-0 opacity-0 transition-opacity group-hover/title:opacity-75 group-focus-visible/title:opacity-75"
								/>
							</button>
						{/if}
					{/snippet}
				</Tooltip.Trigger>
				<Tooltip.Content class="max-w-sm break-words">{fullFilename}</Tooltip.Content>
			</Tooltip.Root>

			{#if isDocument || (item.outputFormat && item.outputFormat !== defaultFormat)}
				<Badge variant="secondary">
					{formatLabel(isDocument ? activeFormat : item.outputFormat!)}
				</Badge>
			{/if}

			{#if item.customTitle}
				<Badge variant="outline">Custom</Badge>
			{/if}

			{#if item.skipOnStartAll && !item.accessDenied}
				<Badge variant="outline">Skipped</Badge>
			{/if}
		</div>

		{#if item.error}
			<Tooltip.Root>
				<Tooltip.Trigger>
					{#snippet child({ props })}
						<p
							{...props}
							class={item.accessDenied
								? "text-muted-foreground truncate text-xs"
								: "text-destructive truncate text-xs"}
						>
							{item.error}
						</p>
					{/snippet}
				</Tooltip.Trigger>
				<Tooltip.Content class="max-w-md break-words whitespace-pre-wrap">
					{item.error}
				</Tooltip.Content>
			</Tooltip.Root>
		{:else if item.warning}
			<Tooltip.Root>
				<Tooltip.Trigger>
					{#snippet child({ props })}
						<p {...props} class="text-warning truncate text-xs">
							{item.warning}
						</p>
					{/snippet}
				</Tooltip.Trigger>
				<Tooltip.Content class="max-w-md break-words whitespace-pre-wrap">
					{item.warning}
				</Tooltip.Content>
			</Tooltip.Root>
		{:else if item.status === "downloading"}
			<Progress value={item.progress} max={100} class="h-1 sm:hidden" />
			<p
				class={[
					"truncate text-xs tabular-nums sm:hidden",
					isRateLimitedDetail(item.detail) ? "text-warning" : "text-muted-foreground",
				]}
			>
				{item.progress}%{item.detail ? ` · ${item.detail}` : ""}
			</p>
			{#if visibleLink}
				<p class="text-muted-foreground hidden truncate text-xs sm:block">
					{visibleLink}
				</p>
			{/if}
		{:else if item.status === "extracting"}
			{#if item.detail || visibleLink}
				<p class="text-muted-foreground truncate text-xs">
					{item.detail || visibleLink}
				</p>
			{/if}
		{:else if visibleLink}
			<p class="text-muted-foreground truncate text-xs">
				{visibleLink}
			</p>
		{/if}
	{/if}
</div>
