<script lang="ts">
	import DownloadIcon from "@lucide/svelte/icons/download";
	import InfoIcon from "@lucide/svelte/icons/info";
	import LogOutIcon from "@lucide/svelte/icons/log-out";
	import MonitorIcon from "@lucide/svelte/icons/monitor";
	import RotateCcwIcon from "@lucide/svelte/icons/rotate-ccw";
	import SaveIcon from "@lucide/svelte/icons/save";
	import ShieldCheckIcon from "@lucide/svelte/icons/shield-check";
	import SlidersIcon from "@lucide/svelte/icons/sliders";
	import Trash2Icon from "@lucide/svelte/icons/trash-2";
	import WrenchIcon from "@lucide/svelte/icons/wrench";
	import XIcon from "@lucide/svelte/icons/x";
	import { setMode } from "mode-watcher";
	import { toast } from "svelte-sonner";
	import SettingsAppTab from "$lib/components/settings/SettingsAppTab.svelte";
	import SettingsDownloadsTab from "$lib/components/settings/SettingsDownloadsTab.svelte";
	import SettingsSharePointTab from "$lib/components/settings/SettingsSharePointTab.svelte";
	import SettingsToolsTab from "$lib/components/settings/SettingsToolsTab.svelte";
	import * as Alert from "$lib/components/ui/alert";
	import * as AlertDialog from "$lib/components/ui/alert-dialog";
	import { Badge } from "$lib/components/ui/badge";
	import { Button } from "$lib/components/ui/button";
	import * as Dialog from "$lib/components/ui/dialog";
	import * as Field from "$lib/components/ui/field";
	import { Spinner } from "$lib/components/ui/spinner";
	import * as ToggleGroup from "$lib/components/ui/toggle-group";
	import * as Tooltip from "$lib/components/ui/tooltip";
	import { DEFAULT_SETTINGS } from "$lib/state/settings.svelte";
	import { cn, formatError } from "$lib/utils";
	import type { ActiveDownloadApplyMode, AppSettings, DependencyStatus } from "$lib/types";

	type SettingsSection = "downloads" | "sharepoint" | "engine" | "app";

	const DOWNLOAD_SETTING_KEYS: (keyof AppSettings)[] = [
		"outputPath",
		"downloader",
		"outputFormat",
		"maxQuality",
		"conflictMode",
		"accessDeniedMode",
		"subtitles",
		"transcriptFormat",
		"transcriptSpeakerNames",
		"transcriptGroupedTimestamps",
		"ytdlpTmpOut",
		"keepYtdlpTmpOnFail",
		"ytdlpN",
		"forceIpv4",
		"httpChunkSizeMb",
		"cleanManifest",
		"concurrency",
		"retryOnFail",
		"retryCount",
		"keepAuthWindowOpen",
		"ffmpegPath",
		"ytdlpPath",
		"browserPath",
	];

	interface Props {
		open: boolean;
		activeSection?: SettingsSection;
		draft: AppSettings;
		savedSettings: AppSettings;
		defaultDownloadsDir: string;
		deps: DependencyStatus;
		isDownloading: boolean;
		saving: boolean;
		accessDeniedCount: number;
		onSave: (next: AppSettings, activeMode: ActiveDownloadApplyMode) => Promise<void>;
		onClearSession: () => Promise<void>;
		onClearAccessDenied: () => number;
		onResetApp: () => Promise<AppSettings>;
	}

	let {
		open = $bindable(),
		activeSection = $bindable<SettingsSection>("downloads"),
		draft = $bindable(),
		savedSettings,
		defaultDownloadsDir,
		deps,
		isDownloading,
		saving,
		accessDeniedCount,
		onSave,
		onClearSession,
		onClearAccessDenied,
		onResetApp,
	}: Props = $props();

	const ACTIVE_NOTICE_KEY = "spout.activeNoticeSeen";

	let clearingSession = $state(false);
	let resettingApp = $state(false);
	let resetConfirmOpen = $state(false);
	let clearSessionConfirmOpen = $state(false);
	let resetAppConfirmOpen = $state(false);
	let applyPromptOpen = $state(false);
	let discardConfirmOpen = $state(false);
	let selectedApplyMode = $state<ActiveDownloadApplyMode>("continue");
	let activeNoticeDismissed = $state(readActiveNoticeSeen());

	const APPLY_OPTIONS: { value: ActiveDownloadApplyMode; label: string; hint: string }[] = [
		{
			value: "continue",
			label: "Keep active running",
			hint: "Next downloads use the new settings",
		},
		{
			value: "skip",
			label: "Skip current & start next",
			hint: "Stop active downloads and start queued items",
		},
		{
			value: "restart",
			label: "Restart active",
			hint: "Cancel running downloads and restart them",
		},
	];

	function readActiveNoticeSeen(): boolean {
		try {
			return typeof localStorage !== "undefined" && localStorage.getItem(ACTIVE_NOTICE_KEY) === "1";
		} catch {
			return false;
		}
	}

	function dismissActiveNotice() {
		activeNoticeDismissed = true;
		try {
			localStorage.setItem(ACTIVE_NOTICE_KEY, "1");
		} catch {}
	}

	function handleOpenChange(nextOpen: boolean) {
		if (!nextOpen && isDownloading && !activeNoticeDismissed) {
			dismissActiveNotice();
		}
	}

	const sections = [
		{ id: "downloads" as const, label: "Downloads", icon: DownloadIcon },
		{ id: "sharepoint" as const, label: "SharePoint", icon: ShieldCheckIcon },
		{ id: "engine" as const, label: "Engine", icon: WrenchIcon },
		{ id: "app" as const, label: "App", icon: MonitorIcon },
	];

	let activeMeta = $derived(sections.find((s) => s.id === activeSection) ?? sections[0]);
	let isModifiedFromDefaults = $derived(
		(Object.keys(DEFAULT_SETTINGS) as (keyof AppSettings)[]).some(
			(key) => draft[key] !== DEFAULT_SETTINGS[key],
		),
	);
	let hasUnsavedChanges = $derived(
		(Object.keys(DEFAULT_SETTINGS) as (keyof AppSettings)[]).some(
			(key) => draft[key] !== savedSettings[key],
		),
	);
	let hasChildDialogOpen = $derived(
		resetConfirmOpen ||
			clearSessionConfirmOpen ||
			resetAppConfirmOpen ||
			applyPromptOpen ||
			discardConfirmOpen,
	);

	function normalizedDraft(): AppSettings {
		const rawN = Number(draft.ytdlpN);
		return {
			...draft,
			ytdlpN: Number.isFinite(rawN) ? Math.min(16, Math.max(0, Math.trunc(rawN))) : 0,
			httpChunkSizeMb: Math.min(64, Math.max(0, Number(draft.httpChunkSizeMb) || 0)),
			concurrency: Math.min(3, Math.max(1, Number(draft.concurrency) || 2)),
			retryCount: Math.min(4, Math.max(1, Number(draft.retryCount) || 3)),
		};
	}

	function hasDownloadSettingChanges(next: AppSettings): boolean {
		return DOWNLOAD_SETTING_KEYS.some((key) => next[key] !== savedSettings[key]);
	}

	async function commitSave(next: AppSettings, mode: ActiveDownloadApplyMode) {
		try {
			await onSave(next, mode);
			toast.success("Settings saved");
			applyPromptOpen = false;
			open = false;
		} catch (err) {
			toast.error(`Save failed: ${formatError(err)}`);
		}
	}

	async function handleSave() {
		const next = normalizedDraft();
		if (isDownloading && hasDownloadSettingChanges(next)) {
			selectedApplyMode = "continue";
			applyPromptOpen = true;
			return;
		}
		await commitSave(next, "continue");
	}

	async function handleClearSession() {
		clearingSession = true;
		try {
			await onClearSession();
			clearSessionConfirmOpen = false;
			toast.success("Browser session cleared");
		} catch (err) {
			toast.error(`Clear failed: ${formatError(err)}`);
		} finally {
			clearingSession = false;
		}
	}

	async function handleResetApp() {
		resettingApp = true;
		try {
			const defaults = await onResetApp();
			draft = { ...defaults };
			setMode("dark");
			activeNoticeDismissed = false;
			try {
				localStorage.removeItem(ACTIVE_NOTICE_KEY);
			} catch {}
			resetAppConfirmOpen = false;
			open = false;
			toast.success("App reset to defaults");
		} catch (err) {
			toast.error(`Reset failed: ${formatError(err)}`);
		} finally {
			resettingApp = false;
		}
	}

	function handleClearAccessDenied() {
		const cleared = onClearAccessDenied();
		toast.success(
			cleared > 0
				? `Cleared ${cleared} remembered ${cleared === 1 ? "link" : "links"}`
				: "Denied link cache cleared",
		);
	}

	function handleResetDefaults() {
		draft = { ...DEFAULT_SETTINGS };
		resetConfirmOpen = false;
		toast.info("Defaults restored — save to apply");
	}

	function requestClose() {
		if (saving) return;
		if (hasUnsavedChanges) {
			discardConfirmOpen = true;
			return;
		}
		open = false;
	}

	function handleDialogDismiss(e: Event) {
		if (saving || hasChildDialogOpen) {
			e.preventDefault();
			return;
		}
		if (hasUnsavedChanges) {
			e.preventDefault();
			discardConfirmOpen = true;
		}
	}

	function handleDiscardChanges() {
		draft = { ...savedSettings };
		discardConfirmOpen = false;
		open = false;
	}

	async function handleSaveFromDiscardPrompt() {
		discardConfirmOpen = false;
		await handleSave();
	}
</script>

<Dialog.Root bind:open onOpenChange={handleOpenChange}>
	<Dialog.Content
		showCloseButton={false}
		onEscapeKeydown={handleDialogDismiss}
		onInteractOutside={handleDialogDismiss}
		class="flex h-144 max-h-5/6 flex-col gap-0 overflow-hidden p-0 sm:max-w-3xl"
	>
		<Dialog.Header
			class="flex shrink-0 flex-row items-center justify-between border-b py-2.5 pr-3 pl-4 sm:pr-4 sm:pl-6"
		>
			<div class="flex items-center gap-2">
				<Dialog.Title class="text-base">Settings</Dialog.Title>
				{#if hasUnsavedChanges}
					<Badge variant="secondary">Unsaved</Badge>
				{/if}
			</div>
			<Dialog.Description class="sr-only">
				Configure output folder, formats, download tools, and desktop preferences
			</Dialog.Description>
			<div class="flex items-center gap-1">
				{#if isModifiedFromDefaults || resetConfirmOpen}
					<Tooltip.Root>
						<Tooltip.Trigger>
							{#snippet child({ props })}
								{#if saving}
									<span {...props} class="inline-flex w-fit">
										<Button variant="ghost" size="icon-sm" disabled aria-label="Reset defaults">
											<RotateCcwIcon />
										</Button>
									</span>
								{:else}
									<Button
										{...props}
										variant="ghost"
										size="icon-sm"
										aria-label="Reset defaults"
										onclick={() => (resetConfirmOpen = true)}
									>
										<RotateCcwIcon />
									</Button>
								{/if}
							{/snippet}
						</Tooltip.Trigger>
						<Tooltip.Content side="bottom">Reset defaults</Tooltip.Content>
					</Tooltip.Root>
				{/if}
				<Button variant="ghost" size="icon-sm" aria-label="Close" onclick={requestClose}>
					<XIcon />
				</Button>
			</div>
		</Dialog.Header>

		<div class="flex shrink-0 border-b px-4 py-2 sm:hidden">
			<ToggleGroup.Root
				type="single"
				variant="outline"
				size="sm"
				class="grid w-full grid-cols-4"
				value={activeSection}
				onValueChange={(v) => {
					if (v) activeSection = v as SettingsSection;
				}}
			>
				{#each sections as sec (sec.id)}
					{@const Icon = sec.icon}
					<ToggleGroup.Item value={sec.id} class="min-w-0 px-1.5 text-xs">
						<Icon class="hidden min-[400px]:block" />
						<span class="truncate">{sec.label}</span>
					</ToggleGroup.Item>
				{/each}
			</ToggleGroup.Root>
		</div>

		<div class="flex min-h-0 flex-1">
			<nav
				aria-label="Settings sections"
				class="bg-muted/20 hidden w-44 shrink-0 flex-col gap-1 border-r p-3 sm:flex"
			>
				{#each sections as sec (sec.id)}
					{@const Icon = sec.icon}
					{@const selected = activeSection === sec.id}
					<button
						type="button"
						class={cn(
							"focus-visible:ring-ring/50 flex h-9 w-full items-center gap-2.5 rounded-md px-2.5 text-sm font-medium transition-colors outline-none focus-visible:ring-3",
							selected
								? "bg-secondary text-foreground"
								: "text-muted-foreground hover:bg-muted/50 hover:text-foreground",
						)}
						aria-current={selected ? "page" : undefined}
						onclick={() => (activeSection = sec.id)}
					>
						<Icon class="size-4 shrink-0" />
						<span class="truncate">{sec.label}</span>
					</button>
				{/each}
			</nav>

			<div class="min-h-0 flex-1 overflow-y-auto px-4 py-4 sm:px-6 sm:py-5">
				<div class="flex flex-col gap-5">
					<h3 class="text-foreground text-sm font-medium">{activeMeta.label}</h3>

					{#if isDownloading && !activeNoticeDismissed}
						<Alert.Root>
							<InfoIcon />
							<Alert.Title>Downloads active</Alert.Title>
							<Alert.Description>
								Changes can continue, skip, or restart active downloads when saving.
							</Alert.Description>
							<Alert.Action>
								<Button
									size="icon-xs"
									variant="ghost"
									onclick={dismissActiveNotice}
									aria-label="Dismiss notice"
								>
									<XIcon />
								</Button>
							</Alert.Action>
						</Alert.Root>
					{/if}

					{#if activeSection === "downloads"}
						<SettingsDownloadsTab
							bind:draft
							{defaultDownloadsDir}
							{deps}
							onOpenEngine={() => (activeSection = "engine")}
						/>
					{:else if activeSection === "sharepoint"}
						<SettingsSharePointTab
							bind:draft
							{accessDeniedCount}
							onClearAccessDenied={handleClearAccessDenied}
						/>
					{:else if activeSection === "engine"}
						<SettingsToolsTab bind:draft {deps} />
					{:else}
						<SettingsAppTab
							bind:draft
							{isDownloading}
							{clearingSession}
							{resettingApp}
							onRequestClearSession={() => (clearSessionConfirmOpen = true)}
							onRequestResetApp={() => (resetAppConfirmOpen = true)}
						/>
					{/if}
				</div>
			</div>
		</div>

		<Dialog.Footer
			class="bg-muted/20 shrink-0 flex-row items-center justify-end gap-2 border-t px-4 py-3 sm:px-6"
		>
			<Button variant="ghost" disabled={saving} onclick={requestClose}>Cancel</Button>
			<Button disabled={saving} onclick={handleSave}>
				{#if saving}
					<Spinner data-icon="inline-start" />
					Saving
				{:else}
					Save
				{/if}
			</Button>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>

<AlertDialog.Root bind:open={resetConfirmOpen}>
	<AlertDialog.Content size="sm">
		<AlertDialog.Header>
			<AlertDialog.Media class="bg-destructive/10 text-destructive">
				<RotateCcwIcon />
			</AlertDialog.Media>
			<AlertDialog.Title>Reset settings to defaults?</AlertDialog.Title>
			<AlertDialog.Description>
				All custom paths, download options, and tool overrides will revert to default values.
			</AlertDialog.Description>
		</AlertDialog.Header>
		<AlertDialog.Footer>
			<AlertDialog.Cancel variant="outline">Cancel</AlertDialog.Cancel>
			<AlertDialog.Action variant="destructive" onclick={handleResetDefaults}>
				Reset
			</AlertDialog.Action>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>

<AlertDialog.Root bind:open={clearSessionConfirmOpen}>
	<AlertDialog.Content size="sm">
		<AlertDialog.Header>
			<AlertDialog.Media class="bg-destructive/10 text-destructive">
				<LogOutIcon />
			</AlertDialog.Media>
			<AlertDialog.Title>Clear browser session?</AlertDialog.Title>
			<AlertDialog.Description>
				Closes Chromium, deletes saved Microsoft cookies, and clears the denied-link cache. You will
				need to sign in again on the next download.
			</AlertDialog.Description>
		</AlertDialog.Header>
		<AlertDialog.Footer>
			<AlertDialog.Cancel variant="outline" disabled={clearingSession}>Cancel</AlertDialog.Cancel>
			<AlertDialog.Action
				variant="destructive"
				disabled={clearingSession}
				onclick={handleClearSession}
			>
				{#if clearingSession}
					<Spinner data-icon="inline-start" />
					Clearing
				{:else}
					Clear session
				{/if}
			</AlertDialog.Action>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>

<AlertDialog.Root bind:open={resetAppConfirmOpen}>
	<AlertDialog.Content class="sm:max-w-md">
		<AlertDialog.Header>
			<AlertDialog.Media class="bg-destructive/10 text-destructive">
				<Trash2Icon />
			</AlertDialog.Media>
			<AlertDialog.Title>Reset Spout to defaults?</AlertDialog.Title>
			<AlertDialog.Description>
				Restores all settings to defaults, clears the queue and denied-link cache, removes saved
				browser sign-in data, and deletes logs. Files already downloaded to disk are kept.
			</AlertDialog.Description>
		</AlertDialog.Header>
		<AlertDialog.Footer>
			<AlertDialog.Cancel variant="outline" disabled={resettingApp}>Cancel</AlertDialog.Cancel>
			<AlertDialog.Action variant="destructive" disabled={resettingApp} onclick={handleResetApp}>
				{#if resettingApp}
					<Spinner data-icon="inline-start" />
					Resetting
				{:else}
					Reset app
				{/if}
			</AlertDialog.Action>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>

<AlertDialog.Root bind:open={applyPromptOpen}>
	<AlertDialog.Content class="sm:max-w-md">
		<AlertDialog.Header>
			<AlertDialog.Media>
				<SlidersIcon />
			</AlertDialog.Media>
			<AlertDialog.Title>Apply settings to active downloads?</AlertDialog.Title>
			<AlertDialog.Description>
				Downloads are currently running. Choose how to handle them.
			</AlertDialog.Description>
		</AlertDialog.Header>

		<Field.FieldSet role="radiogroup" aria-label="Active download handling">
			<Field.FieldLegend class="sr-only">Active download handling</Field.FieldLegend>
			{#each APPLY_OPTIONS as opt (opt.value)}
				{@const checked = selectedApplyMode === opt.value}
				<button
					type="button"
					role="radio"
					aria-checked={checked}
					onclick={() => (selectedApplyMode = opt.value)}
					class={cn(
						"focus-visible:ring-ring/50 flex w-full items-start gap-3 rounded-lg border px-3.5 py-2.5 text-left transition-colors outline-none focus-visible:ring-3",
						checked
							? "border-primary bg-muted/50"
							: "border-border hover:bg-muted/30 bg-transparent",
					)}
				>
					<span
						aria-hidden="true"
						class={cn(
							"mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border transition-colors",
							checked ? "border-primary bg-primary" : "border-muted-foreground/50",
						)}
					>
						{#if checked}
							<span class="bg-primary-foreground size-1.5 rounded-full"></span>
						{/if}
					</span>
					<span class="flex min-w-0 flex-col gap-0.5">
						<span class="text-foreground text-sm leading-tight font-medium">{opt.label}</span>
						<span class="text-muted-foreground text-xs">{opt.hint}</span>
					</span>
				</button>
			{/each}
		</Field.FieldSet>

		<AlertDialog.Footer>
			<AlertDialog.Cancel variant="outline" disabled={saving}>Cancel</AlertDialog.Cancel>
			<AlertDialog.Action
				disabled={saving}
				onclick={() => commitSave(normalizedDraft(), selectedApplyMode)}
			>
				{#if saving}
					<Spinner data-icon="inline-start" />
					Applying
				{:else}
					Apply
				{/if}
			</AlertDialog.Action>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>

<AlertDialog.Root bind:open={discardConfirmOpen}>
	<AlertDialog.Content class="sm:max-w-md">
		<AlertDialog.Header>
			<AlertDialog.Media>
				<SaveIcon />
			</AlertDialog.Media>
			<AlertDialog.Title>Save changes before closing?</AlertDialog.Title>
			<AlertDialog.Description>
				You have unsaved settings changes. Save them now or discard your edits.
			</AlertDialog.Description>
		</AlertDialog.Header>
		<AlertDialog.Footer class="sm:items-center sm:justify-between">
			<AlertDialog.Cancel variant="ghost" disabled={saving}>Keep editing</AlertDialog.Cancel>
			<div class="flex flex-col-reverse gap-2 sm:flex-row">
				<Button variant="outline" disabled={saving} onclick={handleDiscardChanges}>Discard</Button>
				<AlertDialog.Action disabled={saving} onclick={handleSaveFromDiscardPrompt}>
					{#if saving}
						<Spinner data-icon="inline-start" />
						Saving
					{:else}
						Save changes
					{/if}
				</AlertDialog.Action>
			</div>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>
