<script lang="ts">
	import type { Component } from "svelte";
	import ChevronDownIcon from "@lucide/svelte/icons/chevron-down";
	import ListXIcon from "@lucide/svelte/icons/list-x";
	import PauseIcon from "@lucide/svelte/icons/pause";
	import PlayIcon from "@lucide/svelte/icons/play";
	import PlusIcon from "@lucide/svelte/icons/plus";
	import ScrollTextIcon from "@lucide/svelte/icons/scroll-text";
	import SettingsIcon from "@lucide/svelte/icons/settings";
	import SquareIcon from "@lucide/svelte/icons/square";
	import { Button, type ButtonVariant } from "$lib/components/ui/button";
	import * as DropdownMenu from "$lib/components/ui/dropdown-menu";
	import { Separator } from "$lib/components/ui/separator";
	import * as Tooltip from "$lib/components/ui/tooltip";

	interface Props {
		canStart: boolean;
		canPause: boolean;
		canResume: boolean;
		canStop: boolean;
		activeCount: number;
		queuedCount: number;
		pausedCount: number;
		onOpenAddUrls: () => void;
		onOpenSettings: () => void;
		onOpenLogs: () => void;
		onStart: () => void;
		onPauseAll: () => void;
		onResume: () => void;
		onStopAll: () => void;
		onClearQueued: () => void;
	}

	let {
		canStart,
		canPause,
		canResume,
		canStop,
		activeCount,
		queuedCount,
		pausedCount,
		onOpenAddUrls,
		onOpenSettings,
		onOpenLogs,
		onStart,
		onPauseAll,
		onResume,
		onStopAll,
		onClearQueued,
	}: Props = $props();

	let runningCount = $derived(activeCount + queuedCount + pausedCount);
	let resumeCount = $derived(pausedCount + queuedCount);
	let hasSplitStop = $derived((activeCount > 0 || pausedCount > 0) && queuedCount > 0);
	let onlyQueued = $derived(activeCount === 0 && pausedCount === 0 && queuedCount > 0);
	let resumeLabel = $derived(resumeCount > 1 ? `Resume (${resumeCount})` : "Resume");
	let stopIcon = $derived(onlyQueued ? ListXIcon : SquareIcon);
	let stopLabel = $derived.by(() => {
		if (onlyQueued) {
			return queuedCount > 1 ? `Unqueue (${queuedCount})` : "Unqueue";
		}
		return runningCount > 1 ? `Stop all (${runningCount})` : "Stop";
	});
	let stopAriaLabel = $derived.by(() => {
		if (hasSplitStop) {
			return `Stop all (${activeCount} active, ${queuedCount} queued)`;
		}
		if (onlyQueued) {
			return queuedCount > 1
				? `Unqueue ${queuedCount} waiting downloads`
				: "Unqueue waiting download";
		}
		if (activeCount > 1) {
			return `Stop all ${activeCount} active downloads`;
		}
		return activeCount === 1 ? "Stop current download" : "Stop downloads";
	});
</script>

{#snippet responsiveAction(
	label: string,
	Icon: Component,
	variant: ButtonVariant,
	onclick: () => void,
	ariaLabel = label,
	extraClass = "",
)}
	<Tooltip.Root>
		<Tooltip.Trigger>
			{#snippet child({ props })}
				<Button
					{...props}
					class={["sm:hidden", extraClass]}
					size="icon-sm"
					{variant}
					{onclick}
					aria-label={ariaLabel}
				>
					<Icon />
				</Button>
			{/snippet}
		</Tooltip.Trigger>
		<Tooltip.Content>{label}</Tooltip.Content>
	</Tooltip.Root>

	<Button class={["hidden tabular-nums sm:inline-flex", extraClass]} size="sm" {variant} {onclick}>
		<Icon data-icon="inline-start" />
		{label}
	</Button>
{/snippet}

{#snippet iconAction(label: string, Icon: Component, onclick: () => void)}
	<Tooltip.Root>
		<Tooltip.Trigger>
			{#snippet child({ props })}
				<Button {...props} size="icon-sm" variant="ghost" {onclick} aria-label={label}>
					<Icon />
				</Button>
			{/snippet}
		</Tooltip.Trigger>
		<Tooltip.Content>{label}</Tooltip.Content>
	</Tooltip.Root>
{/snippet}

<header class="bg-card flex h-14 shrink-0 items-center justify-between gap-3 border-b px-4 sm:px-6">
	<div class="flex min-w-0 items-center gap-2">
		<svg class="size-5 shrink-0" viewBox="0 0 32 32" aria-hidden="true">
			<g transform="translate(-1.769 -.4364)scale(.444226)">
				<circle cx="48" cy="24" r="20" fill="#036c70" />
				<circle cx="56" cy="52" r="18" fill="#1a9ba1" />
				<rect width="44" height="44" x="6" y="22" fill="#038387" rx="10" />
				<path
					fill="none"
					stroke="#fff"
					stroke-linecap="round"
					stroke-linejoin="round"
					stroke-width="4.5"
					d="M28 32v18m-9-9 9 9 9-9"
				/>
				<path fill="none" stroke="#fff" stroke-linecap="round" stroke-width="4.5" d="M18 57h20" />
			</g>
		</svg>
		<h1 class="text-foreground truncate text-base font-semibold tracking-tight">Spout</h1>
	</div>

	<div class="flex shrink-0 items-center gap-2">
		<div class="flex items-center gap-1.5 sm:gap-2">
			{@render responsiveAction(
				"Add URLs",
				PlusIcon,
				canStart || canStop ? "outline" : "default",
				onOpenAddUrls,
			)}
			{#if canResume}
				{@render responsiveAction(
					resumeLabel,
					PlayIcon,
					"default",
					onResume,
					resumeCount > 1 ? `Resume ${resumeCount} downloads` : "Resume downloads",
				)}
			{:else if canPause}
				{@render responsiveAction("Pause", PauseIcon, "secondary", onPauseAll, "Pause queue")}
			{:else if canStart}
				{@render responsiveAction("Start queue", PlayIcon, "default", onStart, "Start queue")}
			{/if}
			{#if canStart && !canResume && canPause}
				{@render responsiveAction(
					"Queue remaining",
					PlayIcon,
					"outline",
					onStart,
					"Add remaining items to queue",
				)}
			{/if}
			{#if canStop}
				{#if hasSplitStop}
					<div class="inline-flex items-center">
						{@render responsiveAction(
							stopLabel,
							stopIcon,
							"destructive",
							onStopAll,
							stopAriaLabel,
							"rounded-r-none",
						)}
						<DropdownMenu.Root>
							<DropdownMenu.Trigger>
								{#snippet child({ props })}
									<Button
										{...props}
										class="border-destructive/20 w-7 rounded-l-none border-l px-0"
										size="icon-sm"
										variant="destructive"
										aria-label="More stop options"
									>
										<ChevronDownIcon />
									</Button>
								{/snippet}
							</DropdownMenu.Trigger>
							<DropdownMenu.Content align="end" class="w-56">
								<DropdownMenu.Group>
									<DropdownMenu.Item variant="destructive" onclick={onStopAll}>
										<SquareIcon />
										Stop all ({runningCount})
									</DropdownMenu.Item>
									<DropdownMenu.Item onclick={onClearQueued}>
										<ListXIcon />
										Unqueue waiting ({queuedCount})
									</DropdownMenu.Item>
								</DropdownMenu.Group>
							</DropdownMenu.Content>
						</DropdownMenu.Root>
					</div>
				{:else}
					{@render responsiveAction(stopLabel, stopIcon, "destructive", onStopAll, stopAriaLabel)}
				{/if}
			{/if}
		</div>

		<div class="flex h-5 items-center">
			<Separator orientation="vertical" />
		</div>

		<div class="flex items-center gap-1">
			{@render iconAction("Logs", ScrollTextIcon, onOpenLogs)}
			{@render iconAction("Settings", SettingsIcon, onOpenSettings)}
		</div>
	</div>
</header>
