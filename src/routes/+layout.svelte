<script lang="ts">
	import "./layout.css";
	import { ModeWatcher } from "mode-watcher";
	import { Toaster } from "$lib/components/ui/sonner";
	import * as Tooltip from "$lib/components/ui/tooltip";
	import type { Snippet } from "svelte";

	let { children }: { children: Snippet } = $props();
</script>

<ModeWatcher defaultMode="dark" />
<Toaster richColors position="bottom-left" />
<Tooltip.Provider delayDuration={250} ignoreNonKeyboardFocus>
	{@render children()}
</Tooltip.Provider>
