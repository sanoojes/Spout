<script lang="ts">
	import ShieldAlertIcon from '@lucide/svelte/icons/shield-alert';
	import { toast } from 'svelte-sonner';
	import { Button } from '$lib/components/ui/button';
	import { Checkbox } from '$lib/components/ui/checkbox';
	import * as Dialog from '$lib/components/ui/dialog';
	import * as Field from '$lib/components/ui/field';
	import { Spinner } from '$lib/components/ui/spinner';
	import { formatError } from '$lib/utils';
	import type { AccessDeniedChoice, AccessDeniedPrompt } from '$lib/types';

	interface Props {
		prompts: AccessDeniedPrompt[] | null;
		hasOtherPending?: boolean;
		onResolve: (choice: AccessDeniedChoice, rememberChoice: boolean) => Promise<void>;
		onCancel: () => void;
	}

	let { prompts, hasOtherPending = false, onResolve, onCancel }: Props = $props();

	let rememberChoice = $state(false);
	let busy = $state(false);
	let count = $derived(prompts?.length ?? 0);
	let sharedReason = $derived.by(() => {
		if (!prompts || prompts.length === 0) return '';
		const first = prompts[0].error;
		return prompts.every((p) => p.error === first) ? first : '';
	});

	function formatPromptTarget(item: AccessDeniedPrompt): { primary: string; secondary: string } {
		const hasCustomTitle = item.title && item.title !== item.url;
		try {
			const parsed = new URL(item.url);
			const idParam = parsed.searchParams.get('id');
			const rawPath = idParam || parsed.pathname;
			const segments = rawPath.split('/').filter(Boolean);
			const last =
				segments.length > 0 ? decodeURIComponent(segments[segments.length - 1]) : parsed.hostname;
			if (hasCustomTitle) {
				return { primary: item.title, secondary: last };
			}
			const parent =
				segments.length > 1 ? decodeURIComponent(segments[segments.length - 2]) : parsed.hostname;
			return { primary: last, secondary: parent };
		} catch {
			return { primary: item.title || item.url, secondary: '' };
		}
	}

	async function submit(choice: AccessDeniedChoice) {
		if (!prompts || prompts.length === 0 || busy) return;
		busy = true;
		try {
			await onResolve(choice, rememberChoice);
			rememberChoice = false;
		} catch (err) {
			toast.error(`Failed to save choice: ${formatError(err)}`);
		} finally {
			busy = false;
		}
	}

	function handleCancel() {
		if (busy) return;
		rememberChoice = false;
		onCancel();
	}
</script>

<Dialog.Root
	open={prompts !== null && prompts.length > 0}
	onOpenChange={(nextOpen) => {
		if (!nextOpen && !busy) {
			handleCancel();
		}
	}}
>
	<Dialog.Content class="sm:max-w-md">
		<Dialog.Header>
			<Dialog.Title class="flex items-center gap-2">
				<ShieldAlertIcon class="text-warning size-4 shrink-0" />
				<span>
					No access to <span class="tabular-nums">{count}</span>
					{count === 1 ? 'item' : 'items'}
				</span>
			</Dialog.Title>
			<Dialog.Description class="break-words">
				{#if sharedReason}
					{sharedReason} Retry now or keep skipped
				{:else}
					Previously denied by SharePoint. Retry now or keep skipped
				{/if}
			</Dialog.Description>
		</Dialog.Header>

		{#if prompts && prompts.length > 0}
			<div
				class="bg-muted/30 flex max-h-44 flex-col divide-y overflow-y-auto rounded-md border px-3 py-1 text-xs"
			>
				{#each prompts as item (item.taskId)}
					{@const target = formatPromptTarget(item)}
					<div class="flex flex-col gap-0.5 py-2">
						<p class="text-foreground truncate font-medium">{target.primary}</p>
						{#if !sharedReason}
							<p class="text-muted-foreground truncate">{item.error}</p>
						{:else if target.secondary}
							<p class="text-muted-foreground truncate">{target.secondary}</p>
						{/if}
					</div>
				{/each}
			</div>
		{/if}

		<Field.Field orientation="horizontal" data-disabled={busy || undefined}>
			<Checkbox id="access-denied-remember" bind:checked={rememberChoice} disabled={busy} />
			<Field.FieldLabel for="access-denied-remember">
				Always do this for denied links
			</Field.FieldLabel>
		</Field.Field>

		<Dialog.Footer class="sm:justify-between">
			<Button variant="ghost" disabled={busy} onclick={handleCancel}>Cancel</Button>

			<div class="flex flex-col-reverse gap-2 sm:flex-row">
				<Button variant="outline" disabled={busy} onclick={() => void submit('skip')}>
					{hasOtherPending ? 'Skip & start others' : 'Keep skipped'}
				</Button>
				<Button disabled={busy} onclick={() => void submit('retry')}>
					{#if busy}
						<Spinner data-icon="inline-start" />
					{/if}
					{count === 1 ? 'Retry item' : `Retry (${count})`}
				</Button>
			</div>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
