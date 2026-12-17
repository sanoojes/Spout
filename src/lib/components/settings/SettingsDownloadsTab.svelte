<script lang="ts">
	import FolderOpenIcon from "@lucide/svelte/icons/folder-open";
	import InfoIcon from "@lucide/svelte/icons/info";
	import TriangleAlertIcon from "@lucide/svelte/icons/triangle-alert";
	import XIcon from "@lucide/svelte/icons/x";
	import { pickDirectory } from "$lib/api/tauri";
	import SettingsDropdown, {
		type DropdownOption,
	} from "$lib/components/settings/SettingsDropdown.svelte";
	import * as Alert from "$lib/components/ui/alert";
	import { Button } from "$lib/components/ui/button";
	import * as Field from "$lib/components/ui/field";
	import * as InputGroup from "$lib/components/ui/input-group";
	import * as Select from "$lib/components/ui/select";
	import { Switch } from "$lib/components/ui/switch";
	import {
		AUDIO_FORMAT_OPTIONS,
		TRANSCRIPT_FORMAT_OPTIONS,
		VIDEO_FORMAT_OPTIONS,
		formatLabel,
	} from "$lib/formats";
	import type {
		AppSettings,
		ConflictMode,
		DependencyStatus,
		MaxQuality,
		OutputFormat,
		SubtitleMode,
		TranscriptSidecarFormat,
	} from "$lib/types";

	interface Props {
		draft: AppSettings;
		defaultDownloadsDir: string;
		deps: DependencyStatus;
		onOpenEngine?: () => void;
	}

	let { draft = $bindable(), defaultDownloadsDir, deps, onOpenEngine }: Props = $props();

	const QUALITY_OPTIONS: readonly DropdownOption[] = [
		{ value: "best", label: "Best" },
		{ value: "1080", label: "1080p" },
		{ value: "720", label: "720p" },
		{ value: "480", label: "480p" },
	];

	const SUBTITLE_OPTIONS: readonly DropdownOption[] = [
		{ value: "embed", label: "Embed" },
		{ value: "save", label: "Save sidecar" },
		{ value: "off", label: "Off" },
	];

	const TRANSCRIPT_FORMAT_DROPDOWN: readonly DropdownOption[] = [
		{ value: "vtt", label: "VTT (.vtt)" },
		{ value: "srt", label: "SRT (.srt)" },
		{ value: "txt", label: "Grouped (.txt)" },
		{ value: "json", label: "RAW JSON (.json)" },
	];

	const CONFLICT_OPTIONS: readonly DropdownOption[] = [
		{ value: "ask", label: "Ask" },
		{ value: "rename", label: "Rename" },
		{ value: "overwrite", label: "Overwrite" },
	];

	const CONCURRENCY_OPTIONS: readonly DropdownOption[] = [
		{ value: "1", label: "1" },
		{ value: "2", label: "2" },
		{ value: "3", label: "3" },
	];

	const RETRY_OPTIONS: readonly DropdownOption[] = [
		{ value: "1", label: "1" },
		{ value: "2", label: "2" },
		{ value: "3", label: "3" },
		{ value: "4", label: "4" },
	];

	let subtitleDescription = $derived.by(() => {
		switch (draft.subtitles) {
			case "embed":
				return "Embeds SharePoint transcript into MP4, MOV, MKV, and WebM videos using FFmpeg";
			case "save":
				return "Saves SharePoint transcript alongside each video";
			case "off":
				return "Skip fetching SharePoint transcripts for videos";
		}
	});
	let embedUnsupportedFormat = $derived(
		draft.subtitles === "embed" && (draft.outputFormat === "avi" || draft.outputFormat === "flv"),
	);
	let showSpeakerNames = $derived(
		draft.subtitles === "embed" ||
			(draft.subtitles === "save" &&
				draft.transcriptFormat !== "txt" &&
				draft.transcriptFormat !== "json") ||
			draft.outputFormat === "vtt" ||
			draft.outputFormat === "srt",
	);
	let showGroupedTimestamps = $derived(
		(draft.subtitles === "save" && draft.transcriptFormat === "txt") ||
			draft.outputFormat === "txt",
	);

	async function browseOutputDir() {
		const path = await pickDirectory("Select output folder");
		if (path) draft.outputPath = path;
	}
</script>

<div class="flex flex-col gap-6">
	<Field.FieldGroup class="gap-4">
		<h4 class="text-muted-foreground text-xs font-medium">Files & media</h4>

		<Field.Field>
			<Field.FieldLabel for="out-dir">Output folder</Field.FieldLabel>
			<InputGroup.Root>
				<InputGroup.Input
					id="out-dir"
					bind:value={draft.outputPath}
					placeholder={defaultDownloadsDir || "Downloads/Spout Downloads"}
				/>
				<InputGroup.Addon align="inline-end">
					{#if draft.outputPath.trim()}
						<InputGroup.Button
							size="icon-xs"
							onclick={() => (draft.outputPath = "")}
							aria-label="Reset output folder"
						>
							<XIcon />
						</InputGroup.Button>
					{/if}
					<InputGroup.Button
						size="icon-xs"
						onclick={browseOutputDir}
						aria-label="Browse output folder"
					>
						<FolderOpenIcon />
					</InputGroup.Button>
				</InputGroup.Addon>
			</InputGroup.Root>
		</Field.Field>

		<div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
			<Field.Field>
				<Field.FieldLabel for="output-format">Default media format</Field.FieldLabel>
				<Select.Root
					type="single"
					value={draft.outputFormat}
					onValueChange={(v) => {
						if (v) draft.outputFormat = v as OutputFormat;
					}}
				>
					<Select.Trigger id="output-format" class="w-full">
						{formatLabel(draft.outputFormat)}
					</Select.Trigger>
					<Select.Content>
						<Select.Group>
							<Select.Label>Video</Select.Label>
							{#each VIDEO_FORMAT_OPTIONS as opt (opt.value)}
								<Select.Item value={opt.value} label={opt.label}>{opt.label}</Select.Item>
							{/each}
						</Select.Group>
						<Select.Separator />
						<Select.Group>
							<Select.Label>Audio only</Select.Label>
							{#each AUDIO_FORMAT_OPTIONS as opt (opt.value)}
								<Select.Item value={opt.value} label={opt.label}>{opt.label}</Select.Item>
							{/each}
						</Select.Group>
						<Select.Separator />
						<Select.Group>
							<Select.Label>Transcript only</Select.Label>
							{#each TRANSCRIPT_FORMAT_OPTIONS as opt (opt.value)}
								<Select.Item value={opt.value} label={opt.label}>{opt.label}</Select.Item>
							{/each}
						</Select.Group>
					</Select.Content>
				</Select.Root>
				<Field.FieldDescription>
					Applies to media and transcripts; PDF documents always keep .pdf
				</Field.FieldDescription>
			</Field.Field>

			<Field.Field>
				<Field.FieldLabel id="quality-label">Max quality</Field.FieldLabel>
				<SettingsDropdown
					ariaLabelledby="quality-label"
					value={draft.maxQuality}
					options={QUALITY_OPTIONS}
					align="start"
					fullWidth
					size="default"
					tabular
					onChange={(v) => (draft.maxQuality = v as MaxQuality)}
				/>
				<Field.FieldDescription>Cap height for DASH video streams</Field.FieldDescription>
			</Field.Field>
		</div>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="subs-label">Subtitles & transcripts</Field.FieldLabel>
				<Field.FieldDescription>{subtitleDescription}</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="subs-label"
				value={draft.subtitles}
				options={SUBTITLE_OPTIONS}
				onChange={(v) => (draft.subtitles = v as SubtitleMode)}
			/>
		</Field.Field>

		{#if draft.subtitles === "embed" && !deps.ffmpegOk}
			<Alert.Root variant="destructive">
				<TriangleAlertIcon />
				<Alert.Description>
					FFmpeg is required to embed subtitles. Videos will still download, with a warning.
				</Alert.Description>
				{#if onOpenEngine}
					<Alert.Action>
						<Button size="xs" variant="outline" onclick={onOpenEngine}>Engine</Button>
					</Alert.Action>
				{/if}
			</Alert.Root>
		{:else if embedUnsupportedFormat}
			<Alert.Root>
				<InfoIcon />
				<Alert.Description>
					AVI and FLV do not support embedded captions. Use MP4, MOV, MKV, WebM, or Save sidecar.
				</Alert.Description>
			</Alert.Root>
		{/if}

		{#if draft.subtitles === "save"}
			<Field.Field orientation="horizontal">
				<Field.FieldContent>
					<Field.FieldLabel id="tr-fmt-label">Transcript file format</Field.FieldLabel>
					<Field.FieldDescription>Format saved alongside each video</Field.FieldDescription>
				</Field.FieldContent>
				<SettingsDropdown
					ariaLabelledby="tr-fmt-label"
					value={draft.transcriptFormat}
					options={TRANSCRIPT_FORMAT_DROPDOWN}
					onChange={(v) => (draft.transcriptFormat = v as TranscriptSidecarFormat)}
				/>
			</Field.Field>
		{/if}

		{#if showSpeakerNames}
			<Field.Field orientation="horizontal">
				<Field.FieldContent>
					<Field.FieldLabel for="tr-speakers">Speaker names in captions</Field.FieldLabel>
					<Field.FieldDescription>
						Prefix VTT/SRT lines with speaker name when available
					</Field.FieldDescription>
				</Field.FieldContent>
				<Switch id="tr-speakers" bind:checked={draft.transcriptSpeakerNames} />
			</Field.Field>
		{/if}

		{#if showGroupedTimestamps}
			<Field.Field orientation="horizontal">
				<Field.FieldContent>
					<Field.FieldLabel for="tr-grouped-ts">Grouped timestamps</Field.FieldLabel>
					<Field.FieldDescription>
						Include [hh:mm:ss] before each speaker block in Grouped TXT
					</Field.FieldDescription>
				</Field.FieldContent>
				<Switch id="tr-grouped-ts" bind:checked={draft.transcriptGroupedTimestamps} />
			</Field.Field>
		{/if}
	</Field.FieldGroup>

	<Field.FieldSeparator />

	<Field.FieldGroup class="gap-4">
		<h4 class="text-muted-foreground text-xs font-medium">Queue & retries</h4>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="conc-label">Parallel downloads</Field.FieldLabel>
				<Field.FieldDescription>Concurrent active jobs</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="conc-label"
				value={String(draft.concurrency)}
				options={CONCURRENCY_OPTIONS}
				tabular
				onChange={(v) => (draft.concurrency = Number(v))}
			/>
		</Field.Field>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="conflict-label">File conflict</Field.FieldLabel>
				<Field.FieldDescription>When output file already exists</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="conflict-label"
				value={draft.conflictMode}
				options={CONFLICT_OPTIONS}
				onChange={(v) => (draft.conflictMode = v as ConflictMode)}
			/>
		</Field.Field>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel for="retry-fail">Retry failed</Field.FieldLabel>
				<Field.FieldDescription>
					Retry transient network failures automatically
				</Field.FieldDescription>
			</Field.FieldContent>
			<Switch id="retry-fail" bind:checked={draft.retryOnFail} />
		</Field.Field>

		{#if draft.retryOnFail}
			<Field.Field orientation="horizontal">
				<Field.FieldContent>
					<Field.FieldLabel id="retry-count-label">Max retries</Field.FieldLabel>
					<Field.FieldDescription>Attempts per failed item</Field.FieldDescription>
				</Field.FieldContent>
				<SettingsDropdown
					ariaLabelledby="retry-count-label"
					value={String(draft.retryCount)}
					options={RETRY_OPTIONS}
					tabular
					onChange={(v) => (draft.retryCount = Number(v))}
				/>
			</Field.Field>
		{/if}
	</Field.FieldGroup>
</div>
