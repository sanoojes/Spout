<script lang="ts">
	import ExternalLinkIcon from "@lucide/svelte/icons/external-link";
	import FolderOpenIcon from "@lucide/svelte/icons/folder-open";
	import InfoIcon from "@lucide/svelte/icons/info";
	import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
	import TriangleAlertIcon from "@lucide/svelte/icons/triangle-alert";
	import XIcon from "@lucide/svelte/icons/x";
	import { toast } from "svelte-sonner";
	import { openToolDownloadUrl, pickDirectory, pickExecutable } from "$lib/api/tauri";
	import SettingsDropdown, {
		type DropdownOption,
	} from "$lib/components/settings/SettingsDropdown.svelte";
	import * as Alert from "$lib/components/ui/alert";
	import { Badge } from "$lib/components/ui/badge";
	import { Button } from "$lib/components/ui/button";
	import * as Field from "$lib/components/ui/field";
	import * as InputGroup from "$lib/components/ui/input-group";
	import { Switch } from "$lib/components/ui/switch";
	import {
		formatMissingTools,
		getMissingRequiredTools,
		getToolRequirement,
		type ToolKey,
	} from "$lib/state/settings.svelte";
	import type { AppSettings, DependencyStatus, DownloaderKind } from "$lib/types";

	interface Props {
		draft: AppSettings;
		deps: DependencyStatus;
		onRefreshDeps?: (paths: {
			ffmpegPath: string;
			ytdlpPath: string;
			browserPath: string;
		}) => Promise<DependencyStatus>;
	}

	let { draft = $bindable(), deps, onRefreshDeps }: Props = $props();

	const DOWNLOADER_OPTIONS: readonly DropdownOption[] = [
		{ value: "auto", label: "Auto" },
		{ value: "dash-mpd", label: "Native" },
		{ value: "yt-dlp", label: "yt-dlp" },
		{ value: "ffmpeg", label: "FFmpeg" },
		{ value: "direct", label: "Direct" },
	];

	const DOWNLOADER_DESCRIPTION: Record<DownloaderKind, string> = {
		auto: "Tries Native first, then yt-dlp, FFmpeg, and direct download. Works with FFmpeg alone.",
		"dash-mpd": "Fast built-in DASH downloader. Requires FFmpeg for muxing; yt-dlp is not needed.",
		"yt-dlp": "Uses yt-dlp for all video and audio downloads.",
		ffmpeg: "Uses FFmpeg directly for DASH streams. yt-dlp is not needed.",
		direct: "Direct HTTP download via yt-dlp.",
	};

	const CONNECTION_OPTIONS: readonly DropdownOption[] = [
		{ value: "0", label: "Auto" },
		{ value: "1", label: "1" },
		{ value: "2", label: "2" },
		{ value: "4", label: "4" },
		{ value: "8", label: "8" },
		{ value: "16", label: "16" },
	];

	const HTTP_CHUNK_OPTIONS: readonly DropdownOption[] = [
		{ value: "0", label: "Off" },
		{ value: "5", label: "5M" },
		{ value: "10", label: "10M" },
		{ value: "20", label: "20M" },
	];

	const TOOL_LINK_LABEL: Record<ToolKey, string> = {
		ffmpeg: "Install FFmpeg",
		ytdlp: "Install yt-dlp",
		browser: "Download Chromium",
	};

	let previewDeps = $state<DependencyStatus | null>(null);
	let checkingDeps = $state(false);
	let effectiveDeps = $derived(previewDeps ?? deps);

	let usesDirect = $derived(draft.downloader === "auto" || draft.downloader === "direct");
	let usesFragments = $derived(
		draft.downloader === "auto" || draft.downloader === "dash-mpd" || draft.downloader === "yt-dlp",
	);
	let usesDash = $derived(draft.downloader !== "direct");
	let missingRequired = $derived(getMissingRequiredTools(draft.downloader, effectiveDeps));
	let canSwitchToNative = $derived(
		(draft.downloader === "yt-dlp" || draft.downloader === "direct") &&
			!effectiveDeps.ytdlpOk &&
			effectiveDeps.ffmpegOk &&
			effectiveDeps.browserOk,
	);

	function toolHint(kind: ToolKey): string {
		const req = getToolRequirement(draft.downloader, kind);
		if (kind === "browser") {
			return "Required for SharePoint sign-in and link extraction. Chrome, Chromium, Edge, or Brave.";
		}
		if (kind === "ffmpeg") {
			if (req === "required") {
				return "Required for the selected downloader to mux streams and embed subtitles.";
			}
			if (req === "fallback") {
				return "Recommended for Auto mode (Native + FFmpeg) and subtitle embedding.";
			}
			return "Optional for this downloader. Needed only for subtitle embedding.";
		}
		if (req === "required") {
			return "Required for the selected downloader. Switch to Native to download without yt-dlp.";
		}
		if (req === "fallback") {
			return "Optional in Auto mode. Native and FFmpeg work without yt-dlp.";
		}
		return "Optional for this downloader.";
	}

	async function openDownloadPage(kind: ToolKey) {
		try {
			await openToolDownloadUrl(kind);
		} catch (err) {
			toast.error(`Cannot open download page: ${String(err)}`);
		}
	}

	async function recheckDependencies() {
		if (!onRefreshDeps || checkingDeps) return;
		checkingDeps = true;
		try {
			previewDeps = await onRefreshDeps({
				ffmpegPath: draft.ffmpegPath,
				ytdlpPath: draft.ytdlpPath,
				browserPath: draft.browserPath,
			});
		} catch (err) {
			toast.error(`Check failed: ${String(err)}`);
		} finally {
			checkingDeps = false;
		}
	}

	async function browseTempDir() {
		const path = await pickDirectory("Select temp folder");
		if (path) draft.ytdlpTmpOut = path;
	}

	async function browseBinary(kind: ToolKey) {
		const titles: Record<ToolKey, string> = {
			ffmpeg: "Select FFmpeg binary",
			ytdlp: "Select yt-dlp binary",
			browser: "Select Chromium or Chrome binary",
		};
		const path = await pickExecutable(titles[kind]);
		if (!path) return;
		if (kind === "ffmpeg") draft.ffmpegPath = path;
		else if (kind === "ytdlp") draft.ytdlpPath = path;
		else draft.browserPath = path;
		if (onRefreshDeps) {
			void recheckDependencies();
		}
	}
</script>

{#snippet toolField(
	id: string,
	label: string,
	placeholder: string,
	ok: boolean,
	okText: string,
	value: string,
	onChange: (v: string) => void,
	kind: ToolKey,
)}
	{@const req = getToolRequirement(draft.downloader, kind)}
	{@const isBlocking = !ok && req === "required"}
	<Field.Field>
		<div class="flex min-w-0 items-center justify-between gap-3">
			<Field.FieldLabel for={id} class="shrink-0">{label}</Field.FieldLabel>
			<Badge
				variant={ok ? "secondary" : isBlocking ? "destructive" : "outline"}
				class="max-w-3/5 min-w-0 truncate tabular-nums"
			>
				{ok ? okText : isBlocking ? "Missing" : "Optional"}
			</Badge>
		</div>
		<InputGroup.Root>
			<InputGroup.Input
				{id}
				{placeholder}
				{value}
				oninput={(e) => {
					previewDeps = null;
					onChange(e.currentTarget.value);
				}}
			/>
			<InputGroup.Addon align="inline-end">
				{#if value.trim()}
					<InputGroup.Button
						size="icon-xs"
						onclick={() => {
							previewDeps = null;
							onChange("");
							if (onRefreshDeps) void recheckDependencies();
						}}
						aria-label="Reset {label} path"
					>
						<XIcon />
					</InputGroup.Button>
				{/if}
				<InputGroup.Button
					size="icon-xs"
					onclick={() => browseBinary(kind)}
					aria-label="Browse {label}"
				>
					<FolderOpenIcon />
				</InputGroup.Button>
			</InputGroup.Addon>
		</InputGroup.Root>
		{#if !ok}
			<div class="flex flex-wrap items-center justify-between gap-2 pt-0.5">
				<Field.FieldDescription class="min-w-0 flex-1">{toolHint(kind)}</Field.FieldDescription>
				<Button
					size="xs"
					variant="outline"
					class="shrink-0"
					onclick={() => void openDownloadPage(kind)}
				>
					<ExternalLinkIcon data-icon="inline-start" />
					{TOOL_LINK_LABEL[kind]}
				</Button>
			</div>
		{/if}
	</Field.Field>
{/snippet}

{#snippet connectionField(
	labelId: string,
	label: string,
	description: string,
	value: number,
	onChange: (n: number) => void,
)}
	<Field.Field orientation="horizontal">
		<Field.FieldContent>
			<Field.FieldLabel id={labelId}>{label}</Field.FieldLabel>
			<Field.FieldDescription>{description}</Field.FieldDescription>
		</Field.FieldContent>
		<SettingsDropdown
			ariaLabelledby={labelId}
			value={String(value)}
			options={CONNECTION_OPTIONS}
			tabular
			onChange={(v) => onChange(Number(v))}
		/>
	</Field.Field>
{/snippet}

<div class="flex flex-col gap-6">
	{#if missingRequired.length > 0}
		<Alert.Root variant="destructive">
			<TriangleAlertIcon />
			<Alert.Title>Missing {formatMissingTools(missingRequired, draft.downloader)}</Alert.Title>
			<Alert.Description>
				{#if canSwitchToNative}
					Switch to Native to download using FFmpeg without installing yt-dlp.
				{:else}
					Install on PATH or select the executable path under Binaries below.
				{/if}
			</Alert.Description>
			{#if canSwitchToNative}
				<Alert.Action>
					<Button size="xs" variant="outline" onclick={() => (draft.downloader = "dash-mpd")}>
						Use Native
					</Button>
				</Alert.Action>
			{:else if missingRequired.length === 1}
				{@const onlyTool = missingRequired[0]}
				<Alert.Action>
					<Button size="xs" variant="outline" onclick={() => void openDownloadPage(onlyTool)}>
						<ExternalLinkIcon data-icon="inline-start" />
						Install
					</Button>
				</Alert.Action>
			{/if}
		</Alert.Root>
	{/if}

	<Field.FieldGroup class="gap-4">
		<h4 class="text-muted-foreground text-xs font-medium">Downloader & transport</h4>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="dl-label">Downloader</Field.FieldLabel>
				<Field.FieldDescription>{DOWNLOADER_DESCRIPTION[draft.downloader]}</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="dl-label"
				value={draft.downloader}
				options={DOWNLOADER_OPTIONS}
				onChange={(v) => (draft.downloader = v as DownloaderKind)}
			/>
		</Field.Field>

		<Field.Field>
			<Field.FieldLabel for="ytdlp-tmp">Temp folder</Field.FieldLabel>
			<InputGroup.Root>
				<InputGroup.Input
					id="ytdlp-tmp"
					bind:value={draft.ytdlpTmpOut}
					placeholder="spoutTmp inside output folder"
				/>
				<InputGroup.Addon align="inline-end">
					{#if draft.ytdlpTmpOut.trim()}
						<InputGroup.Button
							size="icon-xs"
							onclick={() => (draft.ytdlpTmpOut = "")}
							aria-label="Reset temp folder"
						>
							<XIcon />
						</InputGroup.Button>
					{/if}
					<InputGroup.Button size="icon-xs" onclick={browseTempDir} aria-label="Browse temp folder">
						<FolderOpenIcon />
					</InputGroup.Button>
				</InputGroup.Addon>
			</InputGroup.Root>
			<Field.FieldDescription>
				Single folder for active downloads; leave blank for spoutTmp inside output folder
			</Field.FieldDescription>
		</Field.Field>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel for="keep-tmp">Keep temp on error</Field.FieldLabel>
				<Field.FieldDescription>
					Preserve partial files inside the temp folder when a download fails
				</Field.FieldDescription>
			</Field.FieldContent>
			<Switch id="keep-tmp" bind:checked={draft.keepYtdlpTmpOnFail} />
		</Field.Field>

		{#if usesDash}
			<Field.Field orientation="horizontal">
				<Field.FieldContent>
					<Field.FieldLabel for="clean-manifest">Clean DASH manifest URL</Field.FieldLabel>
					<Field.FieldDescription>
						Strip SharePoint player flags; leave off for faster cached segments
					</Field.FieldDescription>
				</Field.FieldContent>
				<Switch id="clean-manifest" bind:checked={draft.cleanManifest} />
			</Field.Field>
		{/if}

		{#if usesFragments}
			{@render connectionField(
				"ytdlp-n-label",
				"Fragment connections",
				"Auto starts at 16 and adjusts on server throttles",
				draft.ytdlpN,
				(n) => (draft.ytdlpN = n),
			)}

			<Field.Field orientation="horizontal">
				<Field.FieldContent>
					<Field.FieldLabel for="force-ipv4">Force IPv4</Field.FieldLabel>
					<Field.FieldDescription>
						Prefer IPv4 for Native and yt-dlp to prevent IPv6 socket stalls
					</Field.FieldDescription>
				</Field.FieldContent>
				<Switch id="force-ipv4" bind:checked={draft.forceIpv4} />
			</Field.Field>
		{/if}

		{#if usesDirect}
			<Field.Field orientation="horizontal">
				<Field.FieldContent>
					<Field.FieldLabel id="chunk-size-label">HTTP chunk size</Field.FieldLabel>
					<Field.FieldDescription>
						Range request size for direct HTTP downloads
					</Field.FieldDescription>
				</Field.FieldContent>
				<SettingsDropdown
					ariaLabelledby="chunk-size-label"
					value={String(draft.httpChunkSizeMb)}
					options={HTTP_CHUNK_OPTIONS}
					tabular
					onChange={(v) => (draft.httpChunkSizeMb = Number(v))}
				/>
			</Field.Field>
		{/if}

		{#if draft.downloader === "ffmpeg"}
			<Alert.Root>
				<InfoIcon />
				<Alert.Description>
					FFmpeg downloads DASH streams directly without fragment or IPv4 options
				</Alert.Description>
			</Alert.Root>
		{/if}
	</Field.FieldGroup>

	<Field.FieldSeparator />

	<Field.FieldGroup class="gap-4">
		<div class="flex items-center justify-between gap-2">
			<h4 class="text-muted-foreground text-xs font-medium">Binaries</h4>
			{#if onRefreshDeps}
				<Button
					size="xs"
					variant="ghost"
					disabled={checkingDeps}
					onclick={() => void recheckDependencies()}
				>
					<RefreshCwIcon data-icon="inline-start" class={checkingDeps ? "animate-spin" : ""} />
					{checkingDeps ? "Checking..." : "Re-check"}
				</Button>
			{/if}
		</div>

		{@render toolField(
			"ffmpeg-bin",
			"FFmpeg",
			effectiveDeps.ffmpegPath || "System PATH",
			effectiveDeps.ffmpegOk,
			effectiveDeps.ffmpegVersion || "Ready",
			draft.ffmpegPath,
			(v) => (draft.ffmpegPath = v),
			"ffmpeg",
		)}

		{@render toolField(
			"ytdlp-bin",
			"yt-dlp",
			effectiveDeps.ytdlpPath || "System PATH",
			effectiveDeps.ytdlpOk,
			effectiveDeps.ytdlpVersion || "Ready",
			draft.ytdlpPath,
			(v) => (draft.ytdlpPath = v),
			"ytdlp",
		)}

		{@render toolField(
			"browser-bin",
			"Browser",
			effectiveDeps.browserPath || "Auto-detect Chrome, Chromium, or Edge",
			effectiveDeps.browserOk,
			effectiveDeps.browserVersion || "Ready",
			draft.browserPath,
			(v) => (draft.browserPath = v),
			"browser",
		)}
	</Field.FieldGroup>
</div>
