<script lang="ts">
	import TriangleAlertIcon from "@lucide/svelte/icons/triangle-alert";
	import XIcon from "@lucide/svelte/icons/x";
	import { onMount } from "svelte";
	import { toast } from "svelte-sonner";
	import {
		confirmAppExit,
		focusBrowserWindow,
		hideToTray,
		showMainWindow,
		subscribeAppCloseRequested,
		subscribeTrayActions,
	} from "$lib/api/tauri";
	import AccessDeniedDialog from "$lib/components/AccessDeniedDialog.svelte";
	import AddUrlsDialog from "$lib/components/AddUrlsDialog.svelte";
	import CloseConfirmDialog from "$lib/components/CloseConfirmDialog.svelte";
	import FileConflictDialog from "$lib/components/FileConflictDialog.svelte";
	import FolderImportDialog from "$lib/components/FolderImportDialog.svelte";
	import HeaderBar from "$lib/components/HeaderBar.svelte";
	import LogViewerSheet from "$lib/components/LogViewerSheet.svelte";
	import QueueFloatingProgress from "$lib/components/QueueFloatingProgress.svelte";
	import QueueList from "$lib/components/QueueList.svelte";
	import SettingsDialog from "$lib/components/SettingsDialog.svelte";
	import UpdateDialog from "$lib/components/UpdateDialog.svelte";
	import * as Alert from "$lib/components/ui/alert";
	import { Button } from "$lib/components/ui/button";
	import { Spinner } from "$lib/components/ui/spinner";
	import { LogsState } from "$lib/state/logs.svelte";
	import { QueueState } from "$lib/state/queue.svelte";
	import {
		formatMissingTools,
		getMissingRequiredTools,
		SettingsState,
	} from "$lib/state/settings.svelte";
	import { UpdaterState } from "$lib/state/updater.svelte";
	import type { AppSettings } from "$lib/types";

	const settingsState = new SettingsState();
	const queueState = new QueueState(settingsState);
	const logsState = new LogsState();
	const updaterState = new UpdaterState();

	let addUrlsOpen = $state(false);
	let folderImportOpen = $state(false);
	let settingsOpen = $state(false);
	let updateDialogOpen = $state(false);
	let settingsSection = $state<"downloads" | "sharepoint" | "engine" | "app">("downloads");
	let logsOpen = $state(false);
	let closeConfirmOpen = $state(false);
	let stoppingForExit = $state(false);
	let addUrlText = $state("");
	let settingsDraft = $state<AppSettings>({ ...settingsState.current });
	let queueListRef = $state<QueueList | undefined>(undefined);

	let missingTools = $derived.by(() => {
		if (!settingsState.initialized) return [];
		return getMissingRequiredTools(settingsState.current.downloader, settingsState.deps);
	});
	let missingToolsLabel = $derived(
		formatMissingTools(missingTools, settingsState.current.downloader),
	);

	onMount(() => {
		let disposed = false;
		let unlistenTray: (() => void) | null = null;
		let unlistenClose: (() => void) | null = null;

		void (async () => {
			try {
				await Promise.all([settingsState.init(), logsState.init()]);
				await queueState.init();
				void updaterState.checkForUpdate(true);
				const [trayFn, closeFn] = await Promise.all([
					subscribeTrayActions((action) => {
						switch (action) {
							case "start-queue":
								if (queueState.canResume) {
									queueState.resumeQueue();
								} else {
									void queueState.startQueue().then(() => {
										if (queueState.accessDeniedPrompt || !queueState.isRunning) {
											void showMainWindow().catch(() => {});
										}
									});
								}
								break;
							case "stop-all":
								void queueState.stopAll();
								break;
							case "add-urls":
								addUrlsOpen = true;
								break;
							case "import-folder":
								folderImportOpen = true;
								break;
							case "logs":
								logsOpen = true;
								break;
							case "settings":
								openSettings();
								break;
						}
					}),
					subscribeAppCloseRequested(() => {
						closeConfirmOpen = true;
					}),
				]);
				if (disposed) {
					trayFn();
					closeFn();
				} else {
					unlistenTray = trayFn;
					unlistenClose = closeFn;
				}
			} catch (err) {
				toast.error(`Startup failed: ${String(err)}`);
			}
		})();

		return () => {
			disposed = true;
			unlistenTray?.();
			unlistenClose?.();
			queueState.destroy();
			logsState.destroy();
		};
	});

	function openSettings(section: "downloads" | "sharepoint" | "engine" | "app" = "downloads") {
		settingsDraft = { ...settingsState.current };
		settingsSection = section;
		settingsOpen = true;
	}

	async function cycleQueueLinkDisplay() {
		const order = ["show", "redact", "hide"] as const;
		const current = settingsState.current.queueLinkDisplay ?? "show";
		const next = order[(order.indexOf(current) + 1) % order.length];
		try {
			await settingsState.save({ ...settingsState.current, queueLinkDisplay: next });
		} catch (err) {
			toast.error(`Failed to update setting: ${String(err)}`);
		}
	}

	async function handleFocusBrowser() {
		try {
			await focusBrowserWindow();
		} catch (err) {
			toast.error(String(err));
		}
	}

	function handleFolderImported(urls: string[]) {
		const trimmed = addUrlText.trim();
		if (trimmed.startsWith("[")) {
			try {
				const existing = JSON.parse(trimmed);
				if (Array.isArray(existing)) {
					const merged = [...existing, ...urls.map((link) => ({ filename: "", link }))];
					addUrlText = JSON.stringify(merged, null, 2);
					addUrlsOpen = true;
					return;
				}
			} catch {
				// Fall through to line append if existing text is incomplete JSON
			}
		}
		const prefix = addUrlText && !addUrlText.endsWith("\n") ? "\n" : "";
		addUrlText += `${prefix}${urls.join("\n")}\n`;
		addUrlsOpen = true;
	}
</script>

<main class="bg-background text-foreground flex h-dvh flex-col overflow-hidden">
	<HeaderBar
		canStart={queueState.canStart}
		canPause={queueState.canPause}
		canResume={queueState.canResume}
		canStop={queueState.canStop}
		activeCount={queueState.activeCount}
		queuedCount={queueState.queuedCount}
		pausedCount={queueState.pausedCount}
		onOpenAddUrls={() => (addUrlsOpen = true)}
		onOpenSettings={() => openSettings()}
		onOpenLogs={() => (logsOpen = true)}
		onStart={() => queueState.startQueue()}
		onPauseAll={() => void queueState.pauseAll()}
		onResume={() => queueState.resumeQueue()}
		onStopAll={() => queueState.stopAll()}
		onClearQueued={() => queueState.clearQueued()}
	/>

	{#if missingTools.length > 0}
		<div class="border-b px-4 py-3 sm:px-6">
			<Alert.Root variant="destructive">
				<TriangleAlertIcon />
				<Alert.Title>Missing {missingToolsLabel}</Alert.Title>
				<Alert.Description>Install on PATH or set custom paths in Settings</Alert.Description>
				<Alert.Action>
					<Button size="sm" variant="outline" onclick={() => openSettings("engine")}>
						Settings
					</Button>
				</Alert.Action>
			</Alert.Root>
		</div>
	{:else if updaterState.available && !updaterState.dismissed}
		<div class="border-b px-4 py-3 sm:px-6">
			<Alert.Root>
				<Alert.Title>Update available: v{updaterState.available.version}</Alert.Title>
				<Alert.Description>A newer version of Spout is ready to install.</Alert.Description>
				<Alert.Action>
					<div class="flex items-center gap-1.5">
						<Button size="sm" variant="outline" onclick={() => (updateDialogOpen = true)}>
							Update
						</Button>
						<Button
							size="icon-sm"
							variant="ghost"
							aria-label="Dismiss update notice"
							onclick={() => updaterState.dismiss()}
						>
							<XIcon />
						</Button>
					</div>
				</Alert.Action>
			</Alert.Root>
		</div>
	{:else if queueState.signInPending}
		{@const isSignIn = queueState.attentionDetail.toLowerCase().includes("sign-in")}
		<div class="border-b px-4 py-3 sm:px-6">
			<Alert.Root>
				<Spinner />
				<Alert.Title>{isSignIn ? "Sign in required" : "Browser attention required"}</Alert.Title>
				<Alert.Description>
					{isSignIn
						? "Finish Microsoft sign-in inside the Chromium window"
						: "Check the Chromium window to complete verification or sign-in"}
				</Alert.Description>
				<Alert.Action>
					<Button size="sm" variant="outline" onclick={handleFocusBrowser}>Open browser</Button>
				</Alert.Action>
			</Alert.Root>
		</div>
	{/if}

	<QueueList
		bind:this={queueListRef}
		items={queueState.items}
		queuePositions={queueState.queuePositions}
		completedCount={queueState.completedCount}
		signInPending={queueState.signInPending}
		outputDir={settingsState.resolvedOutputDir()}
		defaultFormat={settingsState.current.outputFormat}
		linkDisplay={settingsState.current.queueLinkDisplay}
		onCycleLinkDisplay={() => void cycleQueueLinkDisplay()}
		onFocusBrowser={handleFocusBrowser}
		onOpenAddUrls={() => (addUrlsOpen = true)}
		onOpenFolderImport={() => (folderImportOpen = true)}
		onClearCompleted={() => queueState.clearCompleted()}
		onRemove={(id) => queueState.removeItem(id)}
		onRemoveMany={(ids) => queueState.removeItems(ids)}
		onStart={(id) => queueState.startItem(id)}
		onStartMany={(ids) => queueState.startItems(ids)}
		onPause={(id) => void queueState.pauseItem(id)}
		onResume={(id) => queueState.resumeItem(id)}
		onStop={(id) => queueState.stopItem(id)}
		onSkip={(id) => queueState.skipItem(id)}
		onRetry={(id) => queueState.retryItem(id)}
		onToggleSkipOnStartAll={(id, skip) => queueState.setSkipOnStartAll(id, skip)}
		onRename={(id, customTitle) => queueState.setCustomTitle(id, customTitle)}
		onSetFormat={(id, fmt) => queueState.setOutputFormat(id, fmt)}
	/>

	<QueueFloatingProgress
		visible={queueState.hasGlobalProgress}
		activeItems={queueState.activeItems}
		queuedItems={queueState.queuedItems}
		completedCount={queueState.batchCompletedCount}
		totalCount={queueState.batchTotalCount}
		overallProgress={queueState.overallProgress}
		onStop={() => queueState.stopAll()}
		onSelectItem={(id) => void queueListRef?.scrollToItem(id)}
	/>

	<AddUrlsDialog
		bind:open={addUrlsOpen}
		bind:urlText={addUrlText}
		onSubmit={(rawText) => queueState.addInput(rawText)}
	/>

	<FolderImportDialog
		bind:open={folderImportOpen}
		keepAuthWindowOpen={settingsState.current.keepAuthWindowOpen}
		onImported={handleFolderImported}
	/>

	<SettingsDialog
		bind:open={settingsOpen}
		bind:activeSection={settingsSection}
		bind:draft={settingsDraft}
		savedSettings={settingsState.current}
		defaultDownloadsDir={settingsState.defaultDownloadsDir}
		deps={settingsState.deps}
		isDownloading={queueState.activeCount > 0}
		saving={settingsState.saving}
		accessDeniedCount={queueState.knownAccessDeniedCount}
		onSave={async (next, activeMode) => {
			const prev = { ...settingsState.current };
			await settingsState.save(next);
			await queueState.applySettingsUpdate(prev, settingsState.current, activeMode);
		}}
		onClearSession={async () => {
			await settingsState.clearSession();
			queueState.resetAuthVerified();
			queueState.clearKnownAccessDenied();
		}}
		onClearAccessDenied={() => queueState.clearKnownAccessDenied()}
		onRefreshDeps={(paths) => settingsState.refreshDependencies(paths)}
		checkingUpdate={updaterState.checking}
		updateVersion={updaterState.available?.version ?? null}
		onCheckUpdate={() => void updaterState.checkForUpdate(false)}
		onOpenUpdate={() => {
			settingsOpen = false;
			updateDialogOpen = true;
		}}
		onResetApp={async () => {
			const defaults = await settingsState.resetAll();
			queueState.resetAll();
			logsState.clear();
			settingsDraft = { ...defaults };
			return defaults;
		}}
	/>

	<LogViewerSheet bind:open={logsOpen} {logsState} />

	<UpdateDialog
		bind:open={updateDialogOpen}
		updater={updaterState}
		hasActiveDownloads={queueState.activeCount > 0 || queueState.queuedCount > 0}
		onInstall={() =>
			updaterState.installAndRestart(async () => {
				if (queueState.activeCount > 0 || queueState.queuedCount > 0) {
					await queueState.stopAll();
				}
			})}
	/>

	<FileConflictDialog
		prompt={queueState.activeConflict}
		pendingCount={queueState.conflictQueue.length}
		onResolve={(decision, remember) => queueState.answerConflict(decision, remember)}
	/>

	<AccessDeniedDialog
		prompts={queueState.accessDeniedPrompt}
		hasOtherPending={queueState.pendingCount > 0}
		onResolve={(choice, remember) => queueState.answerAccessDenied(choice, remember)}
		onCancel={() => queueState.dismissAccessDeniedPrompt()}
	/>

	<CloseConfirmDialog
		bind:open={closeConfirmOpen}
		activeCount={queueState.activeCount}
		queuedCount={queueState.queuedCount}
		stopping={stoppingForExit}
		onMoveToTray={async (rememberChoice) => {
			closeConfirmOpen = false;
			try {
				if (rememberChoice && settingsState.current.closeWhileDownloading !== "tray") {
					await settingsState.save({
						...settingsState.current,
						closeWhileDownloading: "tray",
					});
					toast.info("Saved — change anytime in Settings → App");
				}
				await hideToTray();
			} catch (err) {
				toast.error(`Cannot hide to tray: ${String(err)}`);
			}
		}}
		onStopAndQuit={async (rememberChoice) => {
			stoppingForExit = true;
			try {
				if (rememberChoice && settingsState.current.closeWhileDownloading !== "quit") {
					await settingsState.save({
						...settingsState.current,
						closeWhileDownloading: "quit",
					});
				}
				await queueState.stopAll();
				await confirmAppExit();
			} catch (err) {
				stoppingForExit = false;
				toast.error(`Cannot stop downloads: ${String(err)}`);
			}
		}}
	/>
</main>
