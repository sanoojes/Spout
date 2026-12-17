<script lang="ts">
	import type { Component } from 'svelte';
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import { Button, type ButtonSize } from '$lib/components/ui/button';
	import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
	import { cn } from '$lib/utils';

	export interface DropdownOption {
		value: string;
		label: string;
		icon?: Component;
	}

	interface Props {
		id?: string;
		ariaLabelledby?: string;
		value: string;
		options: readonly DropdownOption[];
		onChange: (value: string) => void;
		align?: 'start' | 'end';
		fullWidth?: boolean;
		size?: ButtonSize;
		tabular?: boolean;
		triggerClass?: string;
		contentClass?: string;
	}

	let {
		id,
		ariaLabelledby,
		value,
		options,
		onChange,
		align = 'end',
		fullWidth = false,
		size = 'sm',
		tabular = false,
		triggerClass,
		contentClass,
	}: Props = $props();

	let selected = $derived(options.find((opt) => opt.value === value) ?? options[0]);
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger>
		{#snippet child({ props })}
			<Button
				{...props}
				{id}
				aria-labelledby={ariaLabelledby}
				variant="outline"
				{size}
				class={cn(
					'shrink-0 justify-between gap-2 font-normal',
					fullWidth ? 'w-full' : 'min-w-28',
					tabular && 'tabular-nums',
					triggerClass,
				)}
			>
				<span class="flex min-w-0 items-center gap-2">
					{#if selected?.icon}
						{@const Icon = selected.icon}
						<Icon />
					{/if}
					<span class="truncate">{selected?.label ?? value}</span>
				</span>
				<ChevronDownIcon data-icon="inline-end" class="text-muted-foreground opacity-60" />
			</Button>
		{/snippet}
	</DropdownMenu.Trigger>
	<DropdownMenu.Content {align} class={cn('min-w-36', tabular && 'tabular-nums', contentClass)}>
		<DropdownMenu.Group>
			<DropdownMenu.RadioGroup
				{value}
				onValueChange={(next) => {
					if (next) onChange(next);
				}}
			>
				{#each options as opt (opt.value)}
					<DropdownMenu.RadioItem value={opt.value} closeOnSelect>
						{#if opt.icon}
							{@const Icon = opt.icon}
							<Icon />
						{/if}
						{opt.label}
					</DropdownMenu.RadioItem>
				{/each}
			</DropdownMenu.RadioGroup>
		</DropdownMenu.Group>
	</DropdownMenu.Content>
</DropdownMenu.Root>
