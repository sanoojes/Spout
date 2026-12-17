<script lang="ts">
	import ExternalLinkIcon from "@lucide/svelte/icons/external-link";
	import FolderOpenIcon from "@lucide/svelte/icons/folder-open";
	import InfoIcon from "@lucide/svelte/icons/info";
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
	import type { AppSettings, DependencyStatus, DownloaderKind } from "$lib/types";

	interface Props {
		draft: AppSettings;
		deps: DependencyStatus;
	}

	let { draft = $bindable(), deps }: Props = $props();

	const DOWNLOADER_OPTIONS: readonly DropdownOption[] = [
		{ value: "auto", label: "Auto" },
		{ value: "dash-mpd", label: "Native" },
		{ value: "yt-dlp", label: "yt-dlp" },
		{ value: "ffmpeg", label: "FFmpeg" },
		{ value: "direct", label: "Direct" },
	];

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

	let usesDirect = $derived(draft.downloader === "auto" || draft.downloader === "direct");
	let usesFragments = $derived(
		draft.downloader === "auto" || draft.downloader === "dash-mpd" || draft.downloader === "yt-dlp",
	);
	let usesDash = $derived(draft.downloader !== "direct");
	let missingEngineTool = $derived.by(
		(): {
			kind: "ffmpeg" | "ytdlp";
			message: string;
		} | null => {
			if (
				(draft.downloader === "auto" ||
					draft.downloader === "dash-mpd" ||
					draft.downloader === "ffmpeg") &&
				!deps.ffmpegOk
			) {
				return {
					kind: "ffmpeg",
					message: "FFmpeg is required for this downloader; install on PATH or set a path below.",
				};
			}
			if ((draft.downloader === "yt-dlp" || draft.downloader === "direct") && !deps.ytdlpOk) {
				return {
					kind: "ytdlp",
					message: "yt-dlp is required for this downloader; install on PATH or set a path below.",
				};
			}
			return null;
		},
	);

	const TOOL_HELP: Record<
		"ffmpeg" | "ytdlp" | "browser",
		{ missingHint: string; linkLabel: string }
	> = {
		ffmpeg: {
			missingHint:
				"Required for Native muxing, FFmpeg mode, and subtitle embedding. Install via your package manager or official builds and add to PATH, or browse to the executable.",
			linkLabel: "Download FFmpeg",
		},
		ytdlp: {
			missingHint:
				"Optional for Auto mode; required for yt-dlp and Direct modes. Install via your package manager or official release, or browse to the executable.",
			linkLabel: "Install yt-dlp",
		},
		browser: {
			missingHint:
				"Required for SharePoint sign-in and link extraction. Install Chromium, Chrome, Edge, or Brave, or browse to the executable.",
			linkLabel: "Download Chromium",
		},
	};

	async function openDownloadPage(kind: "ffmpeg" | "ytdlp" | "browser") {
		try {
			await openToolDownloadUrl(kind);
		} catch (err) {
			toast.error(`Cannot open download page: ${String(err)}`);
		}
	}

	async function browseTempDir() {
		const path = await pickDirectory("Select temp folder");
		if (path) draft.ytdlpTmpOut = path;
	}

	async function browseBinary(kind: "ffmpeg" | "ytdlp" | "browser") {
		const titles = {
			ffmpeg: "Select FFmpeg binary",
			ytdlp: "Select yt-dlp binary",
			browser: "Select Chromium or Chrome binary",
		};
		const path = await pickExecutable(titles[kind]);
		if (!path) return;
		if (kind === "ffmpeg") draft.ffmpegPath = path;
		else if (kind === "ytdlp") draft.ytdlpPath = path;
		else draft.browserPath = path;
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
	kind: "ffmpeg" | "ytdlp" | "browser",
)}
	<Field.Field>
		<div class="flex items-center justify-between gap-3">
			<Field.FieldLabel for={id} class="shrink-0">{label}</Field.FieldLabel>
			<Badge variant={ok ? "secondary" : "destructive"} class="max-w-3/5 truncate tabular-nums">
				{ok ? okText : "Missing"}
			</Badge>
		</div>
		<InputGroup.Root>
			<InputGroup.Input
				{id}
				{placeholder}
				{value}
				oninput={(e) => onChange(e.currentTarget.value)}
			/>
			<InputGroup.Addon align="inline-end">
				{#if value.trim()}
					<InputGroup.Button
						size="icon-xs"
						onclick={() => onChange("")}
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
			{@const help = TOOL_HELP[kind]}
			<div class="flex flex-col items-start gap-1.5 pt-0.5">
				<Field.FieldDescription>{help.missingHint}</Field.FieldDescription>
				<Button size="xs" variant="outline" onclick={() => void openDownloadPage(kind)}>
					<ExternalLinkIcon data-icon="inline-start" />
					{help.linkLabel}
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
	<Field.FieldGroup class="gap-4">
		<h4 class="text-muted-foreground text-xs font-medium">Downloader & transport</h4>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="dl-label">Downloader</Field.FieldLabel>
				<Field.FieldDescription>
					Auto tries Native, yt-dlp, FFmpeg, then direct download; PDFs fetch over HTTP
				</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="dl-label"
				value={draft.downloader}
				options={DOWNLOADER_OPTIONS}
				onChange={(v) => (draft.downloader = v as DownloaderKind)}
			/>
		</Field.Field>

		{#if !deps.browserOk}
			<Alert.Root variant="destructive">
				<TriangleAlertIcon />
				<Alert.Description>
					A Chromium-based browser (Chromium, Chrome, Edge, or Brave) is required for SharePoint
					sign-in and link extraction.
				</Alert.Description>
				<Alert.Action>
					<Button size="sm" variant="outline" onclick={() => void openDownloadPage("browser")}>
						<ExternalLinkIcon data-icon="inline-start" />
						Download
					</Button>
				</Alert.Action>
			</Alert.Root>
		{/if}

		{#if missingEngineTool}
			{@const engineTool = missingEngineTool}
			<Alert.Root variant="destructive">
				<TriangleAlertIcon />
				<Alert.Description>{engineTool.message}</Alert.Description>
				<Alert.Action>
					<Button
						size="sm"
						variant="outline"
						onclick={() => void openDownloadPage(engineTool.kind)}
					>
						<ExternalLinkIcon data-icon="inline-start" />
						Download
					</Button>
				</Alert.Action>
			</Alert.Root>
		{/if}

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
		<h4 class="text-muted-foreground text-xs font-medium">Binaries</h4>
		{@render toolField(
			"ffmpeg-bin",
			"FFmpeg",
			"System PATH",
			deps.ffmpegOk,
			"Ready",
			draft.ffmpegPath,
			(v) => (draft.ffmpegPath = v),
			"ffmpeg",
		)}

		{@render toolField(
			"ytdlp-bin",
			"yt-dlp",
			"System PATH",
			deps.ytdlpOk,
			deps.ytdlpVersion || "Ready",
			draft.ytdlpPath,
			(v) => (draft.ytdlpPath = v),
			"ytdlp",
		)}

		{@render toolField(
			"browser-bin",
			"Browser",
			"Auto-detect Chrome, Chromium, or Edge",
			deps.browserOk,
			deps.browserVersion || "Ready",
			draft.browserPath,
			(v) => (draft.browserPath = v),
			"browser",
		)}
	</Field.FieldGroup>
</div>
