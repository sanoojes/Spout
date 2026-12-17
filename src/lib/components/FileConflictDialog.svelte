<script lang="ts">
	import { toast } from 'svelte-sonner';
	import { checkOutputConflict } from '$lib/api/tauri';
	import FormatMenuAddon from '$lib/components/FormatMenuAddon.svelte';
	import { Badge } from '$lib/components/ui/badge';
	import { Button } from '$lib/components/ui/button';
	import { Checkbox } from '$lib/components/ui/checkbox';
	import * as Dialog from '$lib/components/ui/dialog';
	import * as Field from '$lib/components/ui/field';
	import * as InputGroup from '$lib/components/ui/input-group';
	import { Spinner } from '$lib/components/ui/spinner';
	import { isDocumentFormat, splitTitleAndFormat } from '$lib/formats';
	import { formatError } from '$lib/utils';
	import type { FileConflictDecision, FileConflictPrompt, OutputFormat } from '$lib/types';

	interface Props {
		prompt: FileConflictPrompt | null;
		pendingCount?: number;
		onResolve: (decision: FileConflictDecision, rememberChoice: boolean) => Promise<void>;
	}

	let { prompt, pendingCount = 0, onResolve }: Props = $props();

	let customStem = $state('');
	let selectedFormat = $state<OutputFormat>('mp4');
	let rememberChoice = $state(false);
	let customExists = $state(false);
	let checking = $state(false);
	let busy = $state(false);
	let lastPromptKey = '';
	let checkSeq = 0;
	let debounceTimer: ReturnType<typeof setTimeout> | null = null;

	let parsedPromptName = $derived(prompt ? splitTitleAndFormat(prompt.filename) : null);
	let promptFormat = $derived<OutputFormat>(parsedPromptName?.format ?? 'mp4');
	let isDocument = $derived(isDocumentFormat(promptFormat));
	let suggestedStem = $derived(prompt ? splitTitleAndFormat(prompt.suggestedName).stem : '');
	let originalStem = $derived(parsedPromptName?.stem ?? '');
	let trimmedStem = $derived(customStem.trim());
	let matchesOriginal = $derived(
		Boolean(
			prompt &&
			selectedFormat === promptFormat &&
			trimmedStem.toLowerCase() === originalStem.toLowerCase(),
		),
	);
	let isSuggestedUntouched = $derived(
		Boolean(
			prompt && suggestedStem && selectedFormat === promptFormat && trimmedStem === suggestedStem,
		),
	);
	let isCustomEdit = $derived(Boolean(prompt && !isSuggestedUntouched));
	let hasConflict = $derived(matchesOriginal || customExists);
	let canSave = $derived(!busy && !checking && trimmedStem.length > 0 && !hasConflict);

	$effect(() => {
		if (!prompt) {
			lastPromptKey = '';
			customStem = '';
			selectedFormat = 'mp4';
			rememberChoice = false;
			customExists = false;
			checking = false;
			busy = false;
			if (debounceTimer) clearTimeout(debounceTimer);
			return;
		}

		const key = `${prompt.taskId}:${prompt.existingPath}`;
		if (key !== lastPromptKey) {
			lastPromptKey = key;
			const parsed = splitTitleAndFormat(prompt.filename);
			const parsedSuggested = splitTitleAndFormat(prompt.suggestedName);
			customStem = parsedSuggested.stem || parsed.stem;
			selectedFormat = parsed.format ?? 'mp4';
			rememberChoice = false;
			customExists = false;
			checking = false;
			busy = false;
		}
	});

	async function verifyStem(stem: string, fmt: OutputFormat = selectedFormat): Promise<boolean> {
		if (!prompt || !stem) {
			customExists = false;
			return false;
		}
		if (fmt === promptFormat && stem.toLowerCase() === originalStem.toLowerCase()) {
			customExists = true;
			return true;
		}
		const seq = ++checkSeq;
		checking = true;
		try {
			const exists = await checkOutputConflict(prompt.directory, stem, fmt);
			if (seq === checkSeq) {
				customExists = exists;
			}
			return exists;
		} catch {
			return false;
		} finally {
			if (seq === checkSeq) {
				checking = false;
			}
		}
	}

	function scheduleCheck() {
		if (debounceTimer) clearTimeout(debounceTimer);
		customExists = false;
		const next = trimmedStem;
		if (!next || matchesOriginal || isSuggestedUntouched) {
			checking = false;
			return;
		}
		const fmt = selectedFormat;
		debounceTimer = setTimeout(() => {
			void verifyStem(next, fmt);
		}, 150);
	}

	function handleFormatSelect(next: OutputFormat | undefined) {
		if (!next) return;
		selectedFormat = next;
		customExists = false;
		if (debounceTimer) clearTimeout(debounceTimer);
		if (trimmedStem && !(next === promptFormat && trimmedStem === suggestedStem)) {
			void verifyStem(trimmedStem, next);
		}
	}

	async function submitDecision(decision: FileConflictDecision) {
		if (!prompt || busy) return;
		busy = true;
		const shouldRemember =
			rememberChoice && (decision.action === 'overwrite' || decision.action === 'increment');
		try {
			await onResolve(decision, shouldRemember);
			rememberChoice = false;
		} catch (err) {
			toast.error(`Failed to resolve conflict: ${formatError(err)}`);
		} finally {
			busy = false;
		}
	}

	async function handlePrimarySave() {
		if (!trimmedStem || busy) return;
		if (debounceTimer) clearTimeout(debounceTimer);
		if (isSuggestedUntouched) {
			await submitDecision({ action: 'increment' });
			return;
		}
		if (matchesOriginal) {
			customExists = true;
			return;
		}
		const exists = await verifyStem(trimmedStem, selectedFormat);
		if (exists) return;
		await submitDecision({ action: 'custom', name: `${trimmedStem}.${selectedFormat}` });
	}
</script>

<Dialog.Root
	open={prompt !== null}
	onOpenChange={(nextOpen) => {
		if (!nextOpen && prompt && !busy) {
			void submitDecision({ action: 'cancel' });
		}
	}}
>
	<Dialog.Content class="sm:max-w-md">
		<Dialog.Header>
			<div class="flex items-center gap-2 pr-6">
				<Dialog.Title>File already exists</Dialog.Title>
				{#if pendingCount > 1}
					<Badge variant="secondary" class="tabular-nums">{pendingCount} left</Badge>
				{/if}
			</div>
			<Dialog.Description class="break-words">
				{prompt?.filename} is already in {prompt?.directory}.
			</Dialog.Description>
		</Dialog.Header>

		<Field.FieldGroup>
			<Field.Field data-invalid={hasConflict || undefined}>
				<Field.FieldLabel for="conflict-filename">Save as</Field.FieldLabel>
				<InputGroup.Root>
					<InputGroup.Input
						id="conflict-filename"
						bind:value={customStem}
						disabled={busy}
						aria-invalid={hasConflict || undefined}
						placeholder={suggestedStem || 'Filename'}
						oninput={scheduleCheck}
						onkeydown={(e) => {
							if (e.key === 'Enter' && canSave) {
								e.preventDefault();
								void handlePrimarySave();
							}
						}}
					/>
					{#if checking}
						<InputGroup.Addon align="inline-end">
							<Spinner />
						</InputGroup.Addon>
					{/if}
					<FormatMenuAddon
						format={selectedFormat}
						selected={selectedFormat}
						allowDefault={false}
						locked={isDocument}
						disabled={busy}
						onSelect={handleFormatSelect}
					/>
				</InputGroup.Root>
				{#if hasConflict}
					<Field.FieldError>A file with this name already exists.</Field.FieldError>
				{:else}
					<Field.FieldDescription>
						Saves as {trimmedStem || suggestedStem}.{selectedFormat}
					</Field.FieldDescription>
				{/if}
			</Field.Field>

			{#if !isCustomEdit}
				<Field.Field orientation="horizontal" data-disabled={busy || undefined}>
					<Checkbox id="conflict-remember" bind:checked={rememberChoice} disabled={busy} />
					<Field.FieldLabel for="conflict-remember">
						Always do this for existing files
					</Field.FieldLabel>
				</Field.Field>
			{/if}
		</Field.FieldGroup>

		<Dialog.Footer class="sm:justify-between">
			<Button
				variant="ghost"
				disabled={busy}
				onclick={() => void submitDecision({ action: 'cancel' })}
			>
				Skip
			</Button>

			<div class="flex flex-col-reverse gap-2 sm:flex-row">
				<Button
					variant="destructive"
					disabled={busy}
					onclick={() => void submitDecision({ action: 'overwrite' })}
				>
					Overwrite
				</Button>
				<Button disabled={!canSave} onclick={() => void handlePrimarySave()}>
					{#if busy}
						<Spinner data-icon="inline-start" />
					{/if}
					{isSuggestedUntouched ? 'Keep both' : 'Save'}
				</Button>
			</div>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
