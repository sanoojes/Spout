<script lang="ts">
	import SettingsDropdown, {
		type DropdownOption,
	} from '$lib/components/settings/SettingsDropdown.svelte';
	import { Button } from '$lib/components/ui/button';
	import * as Field from '$lib/components/ui/field';
	import { Switch } from '$lib/components/ui/switch';
	import type { AccessDeniedMode, AppSettings } from '$lib/types';

	interface Props {
		draft: AppSettings;
		accessDeniedCount: number;
		onClearAccessDenied: () => void;
	}

	let { draft = $bindable(), accessDeniedCount, onClearAccessDenied }: Props = $props();

	const ACCESS_DENIED_OPTIONS: readonly DropdownOption[] = [
		{ value: 'ask', label: 'Ask on retry' },
		{ value: 'retry', label: 'Always retry' },
		{ value: 'skip', label: 'Always skip' },
	];
</script>

<div class="flex flex-col gap-6">
	<Field.FieldGroup class="gap-4">
		<h4 class="text-muted-foreground text-xs font-medium">Access control</h4>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel id="access-denied-label">Access denied</Field.FieldLabel>
				<Field.FieldDescription>
					Denied links skip during runs; choose what Start does next time
				</Field.FieldDescription>
			</Field.FieldContent>
			<SettingsDropdown
				ariaLabelledby="access-denied-label"
				value={draft.accessDeniedMode}
				options={ACCESS_DENIED_OPTIONS}
				onChange={(v) => (draft.accessDeniedMode = v as AccessDeniedMode)}
			/>
		</Field.Field>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel>Denied link cache</Field.FieldLabel>
				<Field.FieldDescription>
					<span class="tabular-nums">{accessDeniedCount}</span>
					{accessDeniedCount === 1 ? ' link' : ' links'} remembered and skipped until retried or cleared
				</Field.FieldDescription>
			</Field.FieldContent>
			<Button
				size="sm"
				variant="outline"
				disabled={accessDeniedCount === 0}
				onclick={onClearAccessDenied}
			>
				Clear
			</Button>
		</Field.Field>
	</Field.FieldGroup>

	<Field.FieldSeparator />

	<Field.FieldGroup class="gap-4">
		<h4 class="text-muted-foreground text-xs font-medium">Browser & session</h4>

		<Field.Field orientation="horizontal">
			<Field.FieldContent>
				<Field.FieldLabel for="keep-browser">Keep browser open</Field.FieldLabel>
				<Field.FieldDescription>
					Keep Chromium minimized in the background between downloads; closing clears Microsoft
					session cookies
				</Field.FieldDescription>
			</Field.FieldContent>
			<Switch id="keep-browser" bind:checked={draft.keepAuthWindowOpen} />
		</Field.Field>
	</Field.FieldGroup>
</div>
