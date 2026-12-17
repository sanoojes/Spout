<script lang="ts">
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
	import * as InputGroup from '$lib/components/ui/input-group';
	import {
		AUDIO_FORMAT_OPTIONS,
		TRANSCRIPT_FORMAT_OPTIONS,
		VIDEO_FORMAT_OPTIONS,
		formatLabel,
	} from '$lib/formats';
	import type { OutputFormat } from '$lib/types';

	interface Props {
		format: OutputFormat;
		selected?: OutputFormat;
		defaultFormat?: OutputFormat;
		allowDefault?: boolean;
		locked?: boolean;
		disabled?: boolean;
		menuOpen?: boolean;
		onSelect: (format: OutputFormat | undefined) => void;
		onPicked?: () => void;
	}

	let {
		format,
		selected,
		defaultFormat = 'mp4',
		allowDefault = false,
		locked = false,
		disabled = false,
		menuOpen = $bindable(false),
		onSelect,
		onPicked,
	}: Props = $props();

	let radioValue = $derived(allowDefault ? (selected ?? 'default') : format);

	function handleValueChange(next: string) {
		onPicked?.();
		onSelect(next === 'default' ? undefined : (next as OutputFormat));
	}
</script>

<InputGroup.Addon align="inline-end">
	{#if locked}
		<InputGroup.Text class="text-muted-foreground pe-2 text-xs tabular-nums">
			.{format}
		</InputGroup.Text>
	{:else}
		<DropdownMenu.Root bind:open={menuOpen}>
			<DropdownMenu.Trigger>
				{#snippet child({ props })}
					<InputGroup.Button
						{...props}
						variant="ghost"
						size="xs"
						class="pe-1.5! text-xs tabular-nums"
						{disabled}
						aria-label={`Output format .${format}`}
					>
						.{format}
						<ChevronDownIcon class="size-3" />
					</InputGroup.Button>
				{/snippet}
			</DropdownMenu.Trigger>
			<DropdownMenu.Content align="end" sideOffset={8} alignOffset={-4} class="w-40">
				<DropdownMenu.RadioGroup value={radioValue} onValueChange={handleValueChange}>
					{#if allowDefault}
						<DropdownMenu.RadioItem value="default">
							Default ({formatLabel(defaultFormat)})
						</DropdownMenu.RadioItem>
						<DropdownMenu.Separator />
					{/if}
					<DropdownMenu.Group>
						<DropdownMenu.Label>Video</DropdownMenu.Label>
						{#each VIDEO_FORMAT_OPTIONS as opt (opt.value)}
							<DropdownMenu.RadioItem value={opt.value}>
								{opt.label}
							</DropdownMenu.RadioItem>
						{/each}
					</DropdownMenu.Group>
					<DropdownMenu.Separator />
					<DropdownMenu.Group>
						<DropdownMenu.Label>Audio only</DropdownMenu.Label>
						{#each AUDIO_FORMAT_OPTIONS as opt (opt.value)}
							<DropdownMenu.RadioItem value={opt.value}>
								{opt.label}
							</DropdownMenu.RadioItem>
						{/each}
					</DropdownMenu.Group>
					<DropdownMenu.Separator />
					<DropdownMenu.Group>
						<DropdownMenu.Label>Transcript only</DropdownMenu.Label>
						{#each TRANSCRIPT_FORMAT_OPTIONS as opt (opt.value)}
							<DropdownMenu.RadioItem value={opt.value}>
								{opt.label}
							</DropdownMenu.RadioItem>
						{/each}
					</DropdownMenu.Group>
				</DropdownMenu.RadioGroup>
			</DropdownMenu.Content>
		</DropdownMenu.Root>
	{/if}
</InputGroup.Addon>
