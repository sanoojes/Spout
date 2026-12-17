<script lang="ts">
	import TriangleAlertIcon from "@lucide/svelte/icons/triangle-alert";
	import * as AlertDialog from "$lib/components/ui/alert-dialog";
	import { Button } from "$lib/components/ui/button";
	import { Checkbox } from "$lib/components/ui/checkbox";
	import * as Field from "$lib/components/ui/field";
	import { Spinner } from "$lib/components/ui/spinner";

	interface Props {
		open: boolean;
		activeCount: number;
		queuedCount: number;
		stopping: boolean;
		onMoveToTray: (rememberChoice: boolean) => void | Promise<void>;
		onStopAndQuit: (rememberChoice: boolean) => void | Promise<void>;
	}

	let {
		open = $bindable(),
		activeCount,
		queuedCount,
		stopping,
		onMoveToTray,
		onStopAndQuit,
	}: Props = $props();

	let rememberChoice = $state(false);

	let summaryText = $derived.by(() => {
		const parts: string[] = [];
		if (activeCount > 0) {
			parts.push(`${activeCount} active ${activeCount === 1 ? "download" : "downloads"}`);
		}
		if (queuedCount > 0) {
			parts.push(`${queuedCount} queued ${queuedCount === 1 ? "item" : "items"}`);
		}
		return parts.join(" and ");
	});

	async function handleMoveToTray() {
		const remember = rememberChoice;
		rememberChoice = false;
		await onMoveToTray(remember);
	}

	async function handleStopAndQuit() {
		const remember = rememberChoice;
		rememberChoice = false;
		await onStopAndQuit(remember);
	}
</script>

<AlertDialog.Root
	bind:open
	onOpenChange={(nextOpen) => {
		if (!nextOpen) {
			if (stopping) {
				open = true;
			} else {
				rememberChoice = false;
			}
		}
	}}
>
	<AlertDialog.Content class="sm:max-w-md">
		<AlertDialog.Header>
			<AlertDialog.Media class="bg-warning/10 text-warning">
				<TriangleAlertIcon />
			</AlertDialog.Media>
			<AlertDialog.Title>Downloads are still running</AlertDialog.Title>
			<AlertDialog.Description>
				{#if summaryText}
					{summaryText}
					{activeCount + queuedCount === 1 ? "is" : "are"} still in progress. Move Spout to the tray to
					keep downloading, or stop all downloads and quit.
				{:else}
					Active downloads are still in progress. Move Spout to the tray to keep downloading, or
					stop all downloads and quit.
				{/if}
			</AlertDialog.Description>
		</AlertDialog.Header>

		<Field.FieldGroup>
			<Field.FieldLabel for="close-active-remember">
				<Field.Field orientation="horizontal" data-disabled={stopping || undefined}>
					<Checkbox id="close-active-remember" bind:checked={rememberChoice} disabled={stopping} />
					<Field.FieldContent>
						<Field.FieldTitle>Remember my choice</Field.FieldTitle>
						<Field.FieldDescription>Can be changed anytime in Settings</Field.FieldDescription>
					</Field.FieldContent>
				</Field.Field>
			</Field.FieldLabel>
		</Field.FieldGroup>

		<AlertDialog.Footer class="sm:items-center sm:justify-between">
			<AlertDialog.Cancel variant="ghost" disabled={stopping}>Cancel</AlertDialog.Cancel>
			<div class="flex flex-col-reverse gap-2 sm:flex-row">
				<Button variant="outline" disabled={stopping} onclick={() => void handleMoveToTray()}>
					Move to tray
				</Button>
				<AlertDialog.Action
					variant="destructive"
					disabled={stopping}
					onclick={() => void handleStopAndQuit()}
				>
					{#if stopping}
						<Spinner data-icon="inline-start" />
						Stopping
					{:else}
						Stop all &amp; quit
					{/if}
				</AlertDialog.Action>
			</div>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>
