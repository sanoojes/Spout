<script lang="ts">
	import DownloadIcon from "@lucide/svelte/icons/download";
	import MonitorIcon from "@lucide/svelte/icons/monitor";
	import RotateCcwIcon from "@lucide/svelte/icons/rotate-ccw";
	import ShieldCheckIcon from "@lucide/svelte/icons/shield-check";
	import WrenchIcon from "@lucide/svelte/icons/wrench";
	import XIcon from "@lucide/svelte/icons/x";
	import { setMode } from "mode-watcher";
	import { toast } from "svelte-sonner";
	import SettingsAppTab from "$lib/components/settings/SettingsAppTab.svelte";
	import SettingsApplyModal from "$lib/components/settings/SettingsApplyModal.svelte";
	import SettingsConfirmDialogs from "$lib/components/settings/SettingsConfirmDialogs.svelte";
	import SettingsDownloadsTab from "$lib/components/settings/SettingsDownloadsTab.svelte";
	import {
		hasActiveAffectingChanges,
		normalizeDraft,
		settingsEqual,
	} from "$lib/components/settings/settings-helpers";
	import SettingsSharePointTab from "$lib/components/settings/SettingsSharePointTab.svelte";
	import SettingsToolsTab from "$lib/components/settings/SettingsToolsTab.svelte";
	import { Badge } from "$lib/components/ui/badge";
	import { Button } from "$lib/components/ui/button";
	import * as Dialog from "$lib/components/ui/dialog";
	import { Spinner } from "$lib/components/ui/spinner";
	import * as ToggleGroup from "$lib/components/ui/toggle-group";
	import * as Tooltip from "$lib/components/ui/tooltip";
	import { DEFAULT_SETTINGS } from "$lib/state/settings.svelte";
	import { cn, formatError } from "$lib/utils";
	import type { ActiveDownloadApplyMode, AppSettings, DependencyStatus } from "$lib/types";

	type SettingsSection = "downloads" | "sharepoint" | "engine" | "app";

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
		onRefreshDeps?: (paths: {
			ffmpegPath: string;
			ytdlpPath: string;
			browserPath: string;
		}) => Promise<DependencyStatus>;
		checkingUpdate?: boolean;
		updateVersion?: string | null;
		onCheckUpdate?: () => void;
		onOpenUpdate?: () => void;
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
		onRefreshDeps,
		checkingUpdate = false,
		updateVersion = null,
		onCheckUpdate,
		onOpenUpdate,
	}: Props = $props();

	let clearingSession = $state(false);
	let resettingApp = $state(false);
	let resetConfirmOpen = $state(false);
	let clearSessionConfirmOpen = $state(false);
	let resetAppConfirmOpen = $state(false);
	let applyPromptOpen = $state(false);
	let discardConfirmOpen = $state(false);
	let selectedApplyMode = $state<ActiveDownloadApplyMode>("continue");

	const sections = [
		{ id: "downloads" as const, label: "Downloads", icon: DownloadIcon },
		{ id: "sharepoint" as const, label: "SharePoint", icon: ShieldCheckIcon },
		{ id: "engine" as const, label: "Engine", icon: WrenchIcon },
		{ id: "app" as const, label: "App", icon: MonitorIcon },
	];

	let activeMeta = $derived(sections.find((s) => s.id === activeSection) ?? sections[0]);
	let isModifiedFromDefaults = $derived(!settingsEqual(draft, DEFAULT_SETTINGS));
	let hasUnsavedChanges = $derived(!settingsEqual(draft, savedSettings));
	let hasChildDialogOpen = $derived(
		resetConfirmOpen ||
			clearSessionConfirmOpen ||
			resetAppConfirmOpen ||
			applyPromptOpen ||
			discardConfirmOpen,
	);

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
		if (!hasUnsavedChanges) {
			open = false;
			return;
		}
		const next = normalizeDraft(draft);
		if (isDownloading && hasActiveAffectingChanges(next, savedSettings)) {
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

<Dialog.Root bind:open>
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
						<SettingsToolsTab bind:draft {deps} {onRefreshDeps} />
					{:else}
						<SettingsAppTab
							bind:draft
							{isDownloading}
							{clearingSession}
							{resettingApp}
							{checkingUpdate}
							{updateVersion}
							{onCheckUpdate}
							{onOpenUpdate}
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
			<Button disabled={saving || !hasUnsavedChanges} onclick={handleSave}>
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

<SettingsConfirmDialogs
	bind:resetConfirmOpen
	bind:clearSessionConfirmOpen
	bind:resetAppConfirmOpen
	bind:discardConfirmOpen
	{clearingSession}
	{resettingApp}
	{saving}
	onResetDefaults={handleResetDefaults}
	onClearSession={handleClearSession}
	onResetApp={handleResetApp}
	onDiscardChanges={handleDiscardChanges}
	onSaveFromDiscard={handleSaveFromDiscardPrompt}
/>

<SettingsApplyModal
	bind:open={applyPromptOpen}
	bind:selectedMode={selectedApplyMode}
	{saving}
	onApply={(mode) => commitSave(normalizeDraft(draft), mode)}
/>
