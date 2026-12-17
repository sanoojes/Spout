<script lang="ts">
	import { toast } from "svelte-sonner";
	import { focusBrowserWindow, importFolderUrls } from "$lib/api/tauri";
	import * as Alert from "$lib/components/ui/alert";
	import { Badge } from "$lib/components/ui/badge";
	import { Button } from "$lib/components/ui/button";
	import * as Dialog from "$lib/components/ui/dialog";
	import * as Field from "$lib/components/ui/field";
	import * as Select from "$lib/components/ui/select";
	import { Spinner } from "$lib/components/ui/spinner";
	import { Switch } from "$lib/components/ui/switch";
	import { Textarea } from "$lib/components/ui/textarea";
	import { isValidSharePointUrl } from "$lib/state/queue-input";

	interface Props {
		open: boolean;
		keepAuthWindowOpen: boolean;
		onImported: (urls: string[]) => void;
	}

	let { open = $bindable(), keepAuthWindowOpen, onImported }: Props = $props();

	let folderText = $state("");
	let recursive = $state(false);
	let sortValue = $state("0");
	let busy = $state(false);
	let statusText = $state("");

	const sortLabels: Record<string, string> = {
		"0": "Default order",
		"1": "Date created",
		"2": "Last modified",
		"3": "Name (A-Z)",
	};

	let lineCount = $derived(folderText.split(/\r?\n/).filter((l) => l.trim() !== "").length);

	let attentionNeeded = $derived.by(() => {
		const lower = statusText.toLowerCase();
		return (
			lower.includes("sign-in") ||
			lower.includes("verification") ||
			lower.includes("attention needed")
		);
	});

	async function handleFocusBrowser() {
		try {
			await focusBrowserWindow();
		} catch (err) {
			toast.error(String(err));
		}
	}

	async function handleImport() {
		const rawLines = folderText
			.split(/\r?\n/)
			.map((l) => l.trim())
			.filter(Boolean);

		if (rawLines.length === 0) return;

		const valid: string[] = [];
		const invalid: string[] = [];
		for (const url of rawLines) {
			if (isValidSharePointUrl(url)) valid.push(url);
			else invalid.push(url);
		}

		if (valid.length === 0) {
			toast.error("No valid folder links found");
			return;
		}

		busy = true;
		statusText = "Starting Chromium";
		try {
			const urls = await importFolderUrls(
				valid,
				recursive,
				parseInt(sortValue, 10),
				keepAuthWindowOpen,
				(status) => {
					statusText = status;
				},
			);
			if (urls.length === 0) {
				toast.info("No videos found");
				return;
			}
			onImported(urls);
			if (invalid.length > 0) {
				folderText = invalid.join("\n");
				toast.warning(`Found ${urls.length}; skipped ${invalid.length} invalid`);
			} else {
				folderText = "";
				open = false;
				toast.success(`Found ${urls.length} video${urls.length === 1 ? "" : "s"}`);
			}
		} catch (err) {
			toast.error(`Import failed: ${String(err)}`);
		} finally {
			busy = false;
			statusText = "";
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="flex max-h-5/6 flex-col sm:max-w-xl">
		<Dialog.Header class="shrink-0">
			<Dialog.Title>Import folder</Dialog.Title>
			<Dialog.Description>One folder link per line</Dialog.Description>
		</Dialog.Header>

		<Field.FieldGroup class="min-h-0 flex-1">
			<Field.Field class="min-h-0 flex-1">
				<Field.FieldLabel for="folder-urls" class="sr-only">Folder links</Field.FieldLabel>
				<Textarea
					id="folder-urls"
					bind:value={folderText}
					rows={8}
					disabled={busy}
					placeholder="https://tenant.sharepoint.com/:f:/..."
					class="field-sizing-fixed min-h-36 resize-none overflow-y-auto font-mono text-xs sm:min-h-44"
				/>
			</Field.Field>

			<div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
				<Field.Field orientation="horizontal" class="w-auto">
					<Switch id="fold-recursive" bind:checked={recursive} disabled={busy} />
					<Field.FieldLabel for="fold-recursive">Include subfolders</Field.FieldLabel>
				</Field.Field>

				<Select.Root type="single" bind:value={sortValue} disabled={busy}>
					<Select.Trigger class="w-full sm:w-44">
						{sortLabels[sortValue]}
					</Select.Trigger>
					<Select.Content>
						<Select.Group>
							<Select.Item value="0">Default order</Select.Item>
							<Select.Item value="1">Date created</Select.Item>
							<Select.Item value="2">Last modified</Select.Item>
							<Select.Item value="3">Name (A-Z)</Select.Item>
						</Select.Group>
					</Select.Content>
				</Select.Root>
			</div>

			{#if busy && statusText}
				<Alert.Root>
					<Spinner />
					<Alert.Title>{statusText}</Alert.Title>
					{#if attentionNeeded}
						<Alert.Action>
							<Button size="sm" variant="outline" onclick={handleFocusBrowser}>Open browser</Button>
						</Alert.Action>
					{/if}
				</Alert.Root>
			{/if}
		</Field.FieldGroup>

		<Dialog.Footer class="shrink-0 sm:items-center sm:justify-between">
			<Badge variant="secondary" class="w-fit tabular-nums">
				{lineCount}
				{lineCount === 1 ? "folder" : "folders"}
			</Badge>

			<div class="flex flex-col-reverse gap-2 sm:flex-row">
				<Button variant="ghost" disabled={busy} onclick={() => (folderText = "")}>Clear</Button>
				<Button disabled={busy || lineCount === 0} onclick={handleImport}>
					{#if busy}
						<Spinner data-icon="inline-start" />
						Importing
					{:else}
						Import
					{/if}
				</Button>
			</div>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
