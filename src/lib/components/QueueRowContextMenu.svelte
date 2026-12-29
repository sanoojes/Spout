<script lang="ts">
	import CopyIcon from "@lucide/svelte/icons/copy";
	import ExternalLinkIcon from "@lucide/svelte/icons/external-link";
	import FileVideoIcon from "@lucide/svelte/icons/file-video";
	import ListXIcon from "@lucide/svelte/icons/list-x";
	import PauseIcon from "@lucide/svelte/icons/pause";
	import PencilIcon from "@lucide/svelte/icons/pencil";
	import PlayIcon from "@lucide/svelte/icons/play";
	import RotateCcwIcon from "@lucide/svelte/icons/rotate-ccw";
	import RotateCwIcon from "@lucide/svelte/icons/rotate-cw";
	import SkipForwardIcon from "@lucide/svelte/icons/skip-forward";
	import SquareIcon from "@lucide/svelte/icons/square";
	import Trash2Icon from "@lucide/svelte/icons/trash-2";
	import type { Snippet } from "svelte";
	import {
		copyErrorMessage,
		copyVideoLink,
		openVideoFile,
	} from "$lib/components/queue-row-actions";
	import * as ContextMenu from "$lib/components/ui/context-menu";
	import {
		AUDIO_FORMAT_OPTIONS,
		TRANSCRIPT_FORMAT_OPTIONS,
		VIDEO_FORMAT_OPTIONS,
		formatLabel,
		isDocumentItem,
	} from "$lib/formats";
	import { cn } from "$lib/utils";
	import type { OutputFormat, VideoItem } from "$lib/types";

	interface Props {
		item: VideoItem;
		defaultFormat: OutputFormat;
		isActive: boolean;
		rowProps: {
			index: number;
			selected: boolean;
			highlighted?: boolean;
			transformY: number;
			isLast: boolean;
		};
		onStart: () => void;
		onPause: () => void;
		onResume: () => void;
		onStartEdit: () => void;
		onSetFormat: (format: OutputFormat | undefined) => void;
		onRetry: () => void;
		onToggleSkipOnStartAll: (skip: boolean) => void;
		onStop: () => void;
		onSkip: () => void;
		onRemove: () => void;
		children: Snippet;
	}

	let {
		item,
		defaultFormat,
		isActive,
		rowProps,
		onStart,
		onPause,
		onResume,
		onStartEdit,
		onSetFormat,
		onRetry,
		onToggleSkipOnStartAll,
		onStop,
		onSkip,
		onRemove,
		children,
	}: Props = $props();

	let formatSelection = $derived(item.outputFormat ?? "default");
	let isDocument = $derived(isDocumentItem(item));
</script>

<ContextMenu.Root>
	<ContextMenu.Trigger>
		{#snippet child({ props })}
			<tr
				{...props}
				data-slot="table-row"
				data-index={rowProps.index}
				data-state={rowProps.selected ? "selected" : undefined}
				class={cn(
					"group/row hover:bg-muted/40 data-[state=selected]:bg-muted/70 border-b transition-colors",
					"absolute top-0 left-0 flex h-16 w-full items-center",
					rowProps.highlighted && "bg-accent/60",
					rowProps.isLast && "border-b-0",
				)}
				style="transform: translateY({rowProps.transformY}px);"
			>
				{@render children()}
			</tr>
		{/snippet}
	</ContextMenu.Trigger>
	<ContextMenu.Content class="w-44">
		<ContextMenu.Group>
			{#if isActive}
				<ContextMenu.Item onclick={onPause}>
					<PauseIcon />
					Pause
				</ContextMenu.Item>
				<ContextMenu.Item onclick={onSkip}>
					<SkipForwardIcon />
					Skip to next
				</ContextMenu.Item>
				<ContextMenu.Item onclick={onStop}>
					<SquareIcon />
					Stop
				</ContextMenu.Item>
			{:else if item.status === "paused"}
				<ContextMenu.Item onclick={onResume}>
					<PlayIcon />
					Resume
				</ContextMenu.Item>
				<ContextMenu.Item onclick={onStop}>
					<SquareIcon />
					Stop
				</ContextMenu.Item>
			{:else if item.status === "queued"}
				<ContextMenu.Item onclick={onPause}>
					<PauseIcon />
					Pause
				</ContextMenu.Item>
				<ContextMenu.Item onclick={onStop}>
					<ListXIcon />
					Unqueue
				</ContextMenu.Item>
			{:else if item.status === "idle"}
				<ContextMenu.Item onclick={onStart}>
					<PlayIcon />
					Start
				</ContextMenu.Item>
			{:else if item.status === "failed" || item.status === "stopped"}
				<ContextMenu.Item onclick={onRetry}>
					<RotateCwIcon />
					Retry
				</ContextMenu.Item>
				{#if item.status === "failed"}
					{#if item.accessDenied}
						<ContextMenu.Item onclick={() => onToggleSkipOnStartAll(false)}>
							<RotateCcwIcon />
							Reset to pending
						</ContextMenu.Item>
					{:else}
						<ContextMenu.Item onclick={() => onToggleSkipOnStartAll(!item.skipOnStartAll)}>
							<SkipForwardIcon />
							{item.skipOnStartAll ? "Include in Start All" : "Skip on Start All"}
						</ContextMenu.Item>
					{/if}
				{/if}
			{/if}

			{#if item.status === "completed"}
				{#if item.outputPath}
					<ContextMenu.Item onclick={() => openVideoFile(item.outputPath)}>
						<ExternalLinkIcon />
						Open file
					</ContextMenu.Item>
				{/if}
				<ContextMenu.Item onclick={onStart}>
					<RotateCwIcon />
					Redownload
				</ContextMenu.Item>
			{/if}

			<ContextMenu.Item onclick={() => copyVideoLink(item.url)}>
				<CopyIcon />
				Copy link
			</ContextMenu.Item>
			{#if item.error}
				<ContextMenu.Item onclick={() => copyErrorMessage(item.error)}>
					<CopyIcon />
					Copy error
				</ContextMenu.Item>
			{:else if item.warning}
				<ContextMenu.Item onclick={() => copyErrorMessage(item.warning ?? "", "Warning")}>
					<CopyIcon />
					Copy warning
				</ContextMenu.Item>
			{/if}

			{#if !isActive}
				<ContextMenu.Item onclick={onStartEdit}>
					<PencilIcon />
					Rename
				</ContextMenu.Item>
				{#if !isDocument}
					<ContextMenu.Sub>
						<ContextMenu.SubTrigger>
							<FileVideoIcon />
							Format
						</ContextMenu.SubTrigger>
						<ContextMenu.SubContent class="w-40">
							<ContextMenu.RadioGroup
								value={formatSelection}
								onValueChange={(v) =>
									onSetFormat(v === "default" ? undefined : (v as OutputFormat))}
							>
								<ContextMenu.RadioItem value="default">
									Default ({formatLabel(defaultFormat)})
								</ContextMenu.RadioItem>
								<ContextMenu.Separator />
								{#each VIDEO_FORMAT_OPTIONS as opt (opt.value)}
									<ContextMenu.RadioItem value={opt.value}>
										{opt.label}
									</ContextMenu.RadioItem>
								{/each}
								<ContextMenu.Separator />
								{#each AUDIO_FORMAT_OPTIONS as opt (opt.value)}
									<ContextMenu.RadioItem value={opt.value}>
										{opt.label}
									</ContextMenu.RadioItem>
								{/each}
								<ContextMenu.Separator />
								<ContextMenu.Label class="text-muted-foreground px-2 py-1 text-xs">
									Transcript only
								</ContextMenu.Label>
								{#each TRANSCRIPT_FORMAT_OPTIONS as opt (opt.value)}
									<ContextMenu.RadioItem value={opt.value}>
										{opt.label}
									</ContextMenu.RadioItem>
								{/each}
							</ContextMenu.RadioGroup>
						</ContextMenu.SubContent>
					</ContextMenu.Sub>
				{/if}
			{/if}
		</ContextMenu.Group>

		{#if !isActive}
			<ContextMenu.Separator />
			<ContextMenu.Group>
				<ContextMenu.Item variant="destructive" onclick={onRemove}>
					<Trash2Icon />
					Remove
				</ContextMenu.Item>
			</ContextMenu.Group>
		{/if}
	</ContextMenu.Content>
</ContextMenu.Root>
