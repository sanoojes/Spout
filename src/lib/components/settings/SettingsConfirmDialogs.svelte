<script lang="ts">
	import LogOutIcon from "@lucide/svelte/icons/log-out";
	import RotateCcwIcon from "@lucide/svelte/icons/rotate-ccw";
	import SaveIcon from "@lucide/svelte/icons/save";
	import Trash2Icon from "@lucide/svelte/icons/trash-2";
	import * as AlertDialog from "$lib/components/ui/alert-dialog";
	import { Button } from "$lib/components/ui/button";
	import { Spinner } from "$lib/components/ui/spinner";

	interface Props {
		resetConfirmOpen: boolean;
		clearSessionConfirmOpen: boolean;
		resetAppConfirmOpen: boolean;
		discardConfirmOpen: boolean;
		clearingSession: boolean;
		resettingApp: boolean;
		saving: boolean;
		onResetDefaults: () => void;
		onClearSession: () => void;
		onResetApp: () => void;
		onDiscardChanges: () => void;
		onSaveFromDiscard: () => void;
	}

	let {
		resetConfirmOpen = $bindable(),
		clearSessionConfirmOpen = $bindable(),
		resetAppConfirmOpen = $bindable(),
		discardConfirmOpen = $bindable(),
		clearingSession,
		resettingApp,
		saving,
		onResetDefaults,
		onClearSession,
		onResetApp,
		onDiscardChanges,
		onSaveFromDiscard,
	}: Props = $props();
</script>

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
			<AlertDialog.Action variant="destructive" onclick={onResetDefaults}>Reset</AlertDialog.Action>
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
			<AlertDialog.Action variant="destructive" disabled={clearingSession} onclick={onClearSession}>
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
			<AlertDialog.Action variant="destructive" disabled={resettingApp} onclick={onResetApp}>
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
				<Button variant="outline" disabled={saving} onclick={onDiscardChanges}>Discard</Button>
				<AlertDialog.Action disabled={saving} onclick={onSaveFromDiscard}>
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
