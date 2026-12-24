<script lang="ts">
	import LogOutIcon from "@lucide/svelte/icons/log-out";
	import MonitorIcon from "@lucide/svelte/icons/monitor";
	import MoonIcon from "@lucide/svelte/icons/moon";
	import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
	import SunIcon from "@lucide/svelte/icons/sun";
	import Trash2Icon from "@lucide/svelte/icons/trash-2";
	import { setMode, userPrefersMode } from "mode-watcher";
	import SettingsDropdown, {
		type DropdownOption,
	} from "$lib/components/settings/SettingsDropdown.svelte";
	import { Badge } from "$lib/components/ui/badge";
	import { Button } from "$lib/components/ui/button";
	import * as Card from "$lib/components/ui/card";
	import * as Field from "$lib/components/ui/field";
	import { Spinner } from "$lib/components/ui/spinner";
	import { Switch } from "$lib/components/ui/switch";
	import type { AppSettings, CloseWhileDownloading, QueueLinkDisplay } from "$lib/types";

	interface Props {
		draft: AppSettings;
		isDownloading: boolean;
		clearingSession: boolean;
		resettingApp: boolean;
		checkingUpdate?: boolean;
		updateVersion?: string | null;
		onCheckUpdate?: () => void;
		onOpenUpdate?: () => void;
		onRequestClearSession: () => void;
		onRequestResetApp: () => void;
	}

	let {
		draft = $bindable(),
		isDownloading,
		clearingSession,
		resettingApp,
		checkingUpdate = false,
		updateVersion = null,
		onCheckUpdate,
		onOpenUpdate,
		onRequestClearSession,
		onRequestResetApp,
	}: Props = $props();

	const THEME_OPTIONS: readonly DropdownOption[] = [
		{ value: "dark", label: "Dark", icon: MoonIcon },
		{ value: "light", label: "Light", icon: SunIcon },
		{ value: "system", label: "System", icon: MonitorIcon },
	];

	const LINK_DISPLAY_OPTIONS: readonly DropdownOption[] = [
		{ value: "show", label: "Show" },
		{ value: "redact", label: "Redact" },
		{ value: "hide", label: "Hide" },
	];

	const CLOSE_ACTIVE_OPTIONS: readonly DropdownOption[] = [
		{ value: "ask", label: "Ask every time" },
		{ value: "tray", label: "Move to tray" },
		{ value: "quit", label: "Stop all & quit" },
	];
</script>

<div class="flex flex-col gap-6">
	<Field.FieldGroup class="gap-4">
		<h4 class="text-muted-foreground text-xs font-medium">Appearance & privacy</h4>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="theme-label">Theme</Field.FieldLabel>
				<Field.FieldDescription>App color mode</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="theme-label"
				value={userPrefersMode.current}
				options={THEME_OPTIONS}
				onChange={(v) => {
					if (v === "dark" || v === "light" || v === "system") {
						setMode(v);
					}
				}}
			/>
		</Field.Field>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="queue-links-label">Queue links</Field.FieldLabel>
				<Field.FieldDescription>
					Show full URLs, redact tenant, or hide links in queue
				</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="queue-links-label"
				value={draft.queueLinkDisplay}
				options={LINK_DISPLAY_OPTIONS}
				onChange={(v) => (draft.queueLinkDisplay = v as QueueLinkDisplay)}
			/>
		</Field.Field>
	</Field.FieldGroup>

	<Field.FieldSeparator />

	<Field.FieldGroup class="gap-4">
		<h4 class="text-muted-foreground text-xs font-medium">Desktop & logs</h4>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel for="min-tray">Close to tray</Field.FieldLabel>
				<Field.FieldDescription>
					Hide to system tray when closed with no active downloads
				</Field.FieldDescription>
			</Field.FieldContent>
			<Switch id="min-tray" bind:checked={draft.minimizeToTray} />
		</Field.Field>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="close-active-label">Close while downloading</Field.FieldLabel>
				<Field.FieldDescription>
					Action when closing the window while downloads are active
				</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="close-active-label"
				value={draft.closeWhileDownloading}
				options={CLOSE_ACTIVE_OPTIONS}
				onChange={(v) => (draft.closeWhileDownloading = v as CloseWhileDownloading)}
			/>
		</Field.Field>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel for="os-notify">Notifications</Field.FieldLabel>
				<Field.FieldDescription>
					Alert when downloads finish or fail (sign-in prompts always notify)
				</Field.FieldDescription>
			</Field.FieldContent>
			<Switch id="os-notify" bind:checked={draft.notifyOnComplete} />
		</Field.Field>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel for="enable-logs">Save logs to disk</Field.FieldLabel>
				<Field.FieldDescription>Write log entries to spout.log</Field.FieldDescription>
			</Field.FieldContent>
			<Switch id="enable-logs" bind:checked={draft.logging} />
		</Field.Field>

		{#if onCheckUpdate}
			<Field.Field orientation="horizontal">
				<Field.FieldContent>
					<div class="flex items-center gap-2">
						<Field.FieldLabel>Updates</Field.FieldLabel>
						{#if updateVersion}
							<Badge variant="secondary">v{updateVersion} available</Badge>
						{/if}
					</div>
					<Field.FieldDescription>
						{updateVersion
							? "A new version is ready to download and install"
							: "Check GitHub Releases for a newer version of Spout"}
					</Field.FieldDescription>
				</Field.FieldContent>
				{#if updateVersion && onOpenUpdate}
					<Button size="sm" variant="default" onclick={onOpenUpdate}>Update</Button>
				{:else}
					<Button size="sm" variant="outline" disabled={checkingUpdate} onclick={onCheckUpdate}>
						<RefreshCwIcon data-icon="inline-start" class={checkingUpdate ? "animate-spin" : ""} />
						{checkingUpdate ? "Checking…" : "Check now"}
					</Button>
				{/if}
			</Field.Field>
		{/if}
	</Field.FieldGroup>

	<Field.FieldSeparator />

	<Card.Root class="border-destructive/30">
		<Card.Header>
			<Card.Title>Danger zone</Card.Title>
			<Card.Description>
				Irreversible actions for your SharePoint session and local app state.
			</Card.Description>
		</Card.Header>
		<Card.Content>
			<Field.FieldGroup class="gap-4">
				<Field.Field orientation="horizontal">
					<Field.FieldContent>
						<Field.FieldLabel>Browser session</Field.FieldLabel>
						<Field.FieldDescription>
							Clear saved Microsoft cookies and sign-in state
						</Field.FieldDescription>
					</Field.FieldContent>
					<Button
						variant="destructive"
						size="sm"
						disabled={isDownloading || clearingSession || resettingApp}
						onclick={onRequestClearSession}
					>
						{#if clearingSession}
							<Spinner data-icon="inline-start" />
							Clearing
						{:else}
							<LogOutIcon data-icon="inline-start" />
							Clear session
						{/if}
					</Button>
				</Field.Field>

				<Field.FieldSeparator />

				<Field.Field orientation="horizontal">
					<Field.FieldContent>
						<Field.FieldLabel>Reset app</Field.FieldLabel>
						<Field.FieldDescription>
							Restore default settings, clear queue and denied cache, sign out, and delete logs
						</Field.FieldDescription>
					</Field.FieldContent>
					<Button
						variant="destructive"
						size="sm"
						disabled={isDownloading || clearingSession || resettingApp}
						onclick={onRequestResetApp}
					>
						{#if resettingApp}
							<Spinner data-icon="inline-start" />
							Resetting
						{:else}
							<Trash2Icon data-icon="inline-start" />
							Reset app
						{/if}
					</Button>
				</Field.Field>

				{#if isDownloading}
					<Field.FieldDescription>
						Stop active downloads before clearing session data or resetting the app.
					</Field.FieldDescription>
				{/if}
			</Field.FieldGroup>
		</Card.Content>
	</Card.Root>
</div>
