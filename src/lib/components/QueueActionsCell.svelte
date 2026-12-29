<script lang="ts">
	import CopyIcon from "@lucide/svelte/icons/copy";
	import EllipsisVerticalIcon from "@lucide/svelte/icons/ellipsis-vertical";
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
	import {
		copyErrorMessage,
		copyVideoLink,
		openVideoFile,
	} from "$lib/components/queue-row-actions";
	import { Button } from "$lib/components/ui/button";
	import * as DropdownMenu from "$lib/components/ui/dropdown-menu";
	import * as Tooltip from "$lib/components/ui/tooltip";
	import {
		AUDIO_FORMAT_OPTIONS,
		TRANSCRIPT_FORMAT_OPTIONS,
		VIDEO_FORMAT_OPTIONS,
		formatLabel,
		isDocumentItem,
	} from "$lib/formats";
	import type { OutputFormat, VideoItem } from "$lib/types";

	interface Props {
		item: VideoItem;
		defaultFormat: OutputFormat;
		isActive: boolean;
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
	}

	let {
		item,
		defaultFormat,
		isActive,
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
	}: Props = $props();

	let formatSelection = $derived(item.outputFormat ?? "default");
	let isDocument = $derived(isDocumentItem(item));
</script>

<div class="flex items-center justify-end gap-1">
	{#if isActive}
		<Tooltip.Root>
			<Tooltip.Trigger>
				{#snippet child({ props })}
					<Button {...props} size="icon-sm" variant="ghost" onclick={onPause} aria-label="Pause">
						<PauseIcon />
					</Button>
				{/snippet}
			</Tooltip.Trigger>
			<Tooltip.Content>Pause</Tooltip.Content>
		</Tooltip.Root>
	{:else if item.status === "paused"}
		<Tooltip.Root>
			<Tooltip.Trigger>
				{#snippet child({ props })}
					<Button {...props} size="icon-sm" variant="ghost" onclick={onResume} aria-label="Resume">
						<PlayIcon />
					</Button>
				{/snippet}
			</Tooltip.Trigger>
			<Tooltip.Content>Resume</Tooltip.Content>
		</Tooltip.Root>
	{:else if item.status === "completed" && item.outputPath}
		<Tooltip.Root>
			<Tooltip.Trigger>
				{#snippet child({ props })}
					<Button
						{...props}
						size="icon-sm"
						variant="ghost"
						onclick={() => openVideoFile(item.outputPath)}
						aria-label="Open file"
					>
						<ExternalLinkIcon />
					</Button>
				{/snippet}
			</Tooltip.Trigger>
			<Tooltip.Content>Open file</Tooltip.Content>
		</Tooltip.Root>
	{:else if item.status === "queued"}
		<Tooltip.Root>
			<Tooltip.Trigger>
				{#snippet child({ props })}
					<Button {...props} size="icon-sm" variant="ghost" onclick={onStop} aria-label="Unqueue">
						<ListXIcon />
					</Button>
				{/snippet}
			</Tooltip.Trigger>
			<Tooltip.Content>Unqueue</Tooltip.Content>
		</Tooltip.Root>
	{:else if item.status === "idle"}
		<Tooltip.Root>
			<Tooltip.Trigger>
				{#snippet child({ props })}
					<Button {...props} size="icon-sm" variant="ghost" onclick={onStart} aria-label="Start">
						<PlayIcon />
					</Button>
				{/snippet}
			</Tooltip.Trigger>
			<Tooltip.Content>Start</Tooltip.Content>
		</Tooltip.Root>
	{:else if item.status === "failed" || item.status === "stopped"}
		<Tooltip.Root>
			<Tooltip.Trigger>
				{#snippet child({ props })}
					<Button {...props} size="icon-sm" variant="ghost" onclick={onRetry} aria-label="Retry">
						<RotateCwIcon />
					</Button>
				{/snippet}
			</Tooltip.Trigger>
			<Tooltip.Content>Retry</Tooltip.Content>
		</Tooltip.Root>
	{/if}

	<DropdownMenu.Root>
		<DropdownMenu.Trigger>
			{#snippet child({ props })}
				<Button {...props} size="icon-sm" variant="ghost" aria-label="More actions">
					<EllipsisVerticalIcon />
				</Button>
			{/snippet}
		</DropdownMenu.Trigger>
		<DropdownMenu.Content align="end" class="w-40">
			<DropdownMenu.Group>
				{#if isActive}
					<DropdownMenu.Item onclick={onPause}>
						<PauseIcon />
						Pause
					</DropdownMenu.Item>
					<DropdownMenu.Item onclick={onSkip}>
						<SkipForwardIcon />
						Skip to next
					</DropdownMenu.Item>
					<DropdownMenu.Item onclick={onStop}>
						<SquareIcon />
						Stop
					</DropdownMenu.Item>
				{:else if item.status === "paused"}
					<DropdownMenu.Item onclick={onResume}>
						<PlayIcon />
						Resume
					</DropdownMenu.Item>
					<DropdownMenu.Item onclick={onStop}>
						<SquareIcon />
						Stop
					</DropdownMenu.Item>
				{:else if item.status === "queued"}
					<DropdownMenu.Item onclick={onPause}>
						<PauseIcon />
						Pause
					</DropdownMenu.Item>
					<DropdownMenu.Item onclick={onStop}>
						<ListXIcon />
						Unqueue
					</DropdownMenu.Item>
				{:else if item.status === "idle"}
					<DropdownMenu.Item onclick={onStart}>
						<PlayIcon />
						Start
					</DropdownMenu.Item>
				{:else if item.status === "failed" || item.status === "stopped"}
					<DropdownMenu.Item onclick={onRetry}>
						<RotateCwIcon />
						Retry
					</DropdownMenu.Item>
					{#if item.status === "failed"}
						{#if item.accessDenied}
							<DropdownMenu.Item onclick={() => onToggleSkipOnStartAll(false)}>
								<RotateCcwIcon />
								Reset to pending
							</DropdownMenu.Item>
						{:else}
							<DropdownMenu.Item onclick={() => onToggleSkipOnStartAll(!item.skipOnStartAll)}>
								<SkipForwardIcon />
								{item.skipOnStartAll ? "Include in Start All" : "Skip on Start All"}
							</DropdownMenu.Item>
						{/if}
					{/if}
				{/if}

				{#if item.status === "completed"}
					{#if item.outputPath}
						<DropdownMenu.Item onclick={() => openVideoFile(item.outputPath)}>
							<ExternalLinkIcon />
							Open file
						</DropdownMenu.Item>
					{/if}
					<DropdownMenu.Item onclick={onStart}>
						<RotateCwIcon />
						Redownload
					</DropdownMenu.Item>
				{/if}

				<DropdownMenu.Item onclick={() => copyVideoLink(item.url)}>
					<CopyIcon />
					Copy link
				</DropdownMenu.Item>
				{#if item.error}
					<DropdownMenu.Item onclick={() => copyErrorMessage(item.error)}>
						<CopyIcon />
						Copy error
					</DropdownMenu.Item>
				{:else if item.warning}
					<DropdownMenu.Item onclick={() => copyErrorMessage(item.warning ?? "", "Warning")}>
						<CopyIcon />
						Copy warning
					</DropdownMenu.Item>
				{/if}

				{#if !isActive}
					<DropdownMenu.Item onclick={onStartEdit}>
						<PencilIcon />
						Rename
					</DropdownMenu.Item>
					{#if !isDocument}
						<DropdownMenu.Sub>
							<DropdownMenu.SubTrigger>
								<FileVideoIcon />
								Format
							</DropdownMenu.SubTrigger>
							<DropdownMenu.SubContent class="w-40">
								<DropdownMenu.RadioGroup
									value={formatSelection}
									onValueChange={(v) =>
										onSetFormat(v === "default" ? undefined : (v as OutputFormat))}
								>
									<DropdownMenu.RadioItem value="default">
										Default ({formatLabel(defaultFormat)})
									</DropdownMenu.RadioItem>
									<DropdownMenu.Separator />
									{#each VIDEO_FORMAT_OPTIONS as opt (opt.value)}
										<DropdownMenu.RadioItem value={opt.value}>
											{opt.label}
										</DropdownMenu.RadioItem>
									{/each}
									<DropdownMenu.Separator />
									<DropdownMenu.Group>
										<DropdownMenu.Label class="text-muted-foreground px-2 py-1 text-xs">
											Audio only
										</DropdownMenu.Label>
										{#each AUDIO_FORMAT_OPTIONS as opt (opt.value)}
											<DropdownMenu.RadioItem value={opt.value}>
												{opt.label}
											</DropdownMenu.RadioItem>
										{/each}
									</DropdownMenu.Group>
									<DropdownMenu.Separator />
									<DropdownMenu.Group>
										<DropdownMenu.Label class="text-muted-foreground px-2 py-1 text-xs">
											Transcript only
										</DropdownMenu.Label>
										{#each TRANSCRIPT_FORMAT_OPTIONS as opt (opt.value)}
											<DropdownMenu.RadioItem value={opt.value}>
												{opt.label}
											</DropdownMenu.RadioItem>
										{/each}
									</DropdownMenu.Group>
								</DropdownMenu.RadioGroup>
							</DropdownMenu.SubContent>
						</DropdownMenu.Sub>
					{/if}
				{/if}
			</DropdownMenu.Group>

			{#if !isActive}
				<DropdownMenu.Separator />
				<DropdownMenu.Group>
					<DropdownMenu.Item variant="destructive" onclick={onRemove}>
						<Trash2Icon />
						Remove
					</DropdownMenu.Item>
				</DropdownMenu.Group>
			{/if}
		</DropdownMenu.Content>
	</DropdownMenu.Root>
</div>
