<script lang="ts">
	import SlidersIcon from "@lucide/svelte/icons/sliders";
	import { APPLY_OPTIONS } from "$lib/components/settings/settings-helpers";
	import * as AlertDialog from "$lib/components/ui/alert-dialog";
	import * as Field from "$lib/components/ui/field";
	import { Spinner } from "$lib/components/ui/spinner";
	import { cn } from "$lib/utils";
	import type { ActiveDownloadApplyMode } from "$lib/types";

	interface Props {
		open: boolean;
		selectedMode: ActiveDownloadApplyMode;
		saving: boolean;
		onApply: (mode: ActiveDownloadApplyMode) => void;
	}

	let {
		open = $bindable(),
		selectedMode = $bindable<ActiveDownloadApplyMode>("continue"),
		saving,
		onApply,
	}: Props = $props();
</script>

<AlertDialog.Root bind:open>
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
				{@const checked = selectedMode === opt.value}
				<button
					type="button"
					role="radio"
					aria-checked={checked}
					onclick={() => (selectedMode = opt.value)}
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
			<AlertDialog.Action disabled={saving} onclick={() => onApply(selectedMode)}>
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
