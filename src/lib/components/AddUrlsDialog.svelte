<script lang="ts">
	import BracesIcon from "@lucide/svelte/icons/braces";
	import ClipboardPasteIcon from "@lucide/svelte/icons/clipboard-paste";
	import FileUpIcon from "@lucide/svelte/icons/file-up";
	import { mode } from "mode-watcher";
	import type { ThemeSpec } from "svelte-codemirror-editor";
	import { toast } from "svelte-sonner";
	import { loadLinksFromFile, readFromClipboard } from "$lib/api/tauri";
	import { Badge } from "$lib/components/ui/badge";
	import { Button } from "$lib/components/ui/button";
	import * as Dialog from "$lib/components/ui/dialog";
	import * as Field from "$lib/components/ui/field";
	import { Spinner } from "$lib/components/ui/spinner";
	import { countInputEntries, type AddInputResult } from "$lib/state/queue-input";
	import { cn, formatError } from "$lib/utils";

	interface Props {
		open: boolean;
		urlText: string;
		onSubmit: (rawText: string) => AddInputResult;
	}

	let { open = $bindable(), urlText = $bindable(), onSubmit }: Props = $props();

	type EditorBundle = {
		CodeMirror: typeof import("svelte-codemirror-editor").default;
		jsonLang: ReturnType<typeof import("@codemirror/lang-json").json>;
		githubDark: typeof import("@fsegurai/codemirror-theme-github-dark").githubDark;
	};

	let editorPromise = $state<Promise<EditorBundle> | null>(null);

	function ensureEditor(): Promise<EditorBundle> {
		if (!editorPromise) {
			editorPromise = Promise.all([
				import("svelte-codemirror-editor"),
				import("@codemirror/lang-json"),
				import("@fsegurai/codemirror-theme-github-dark"),
			]).then(([cm, lang, theme]) => ({
				CodeMirror: cm.default,
				jsonLang: lang.json(),
				githubDark: theme.githubDark,
			}));
		}
		return editorPromise;
	}

	$effect(() => {
		if (open) {
			void ensureEditor();
		}
	});

	const editorStyles: ThemeSpec = {
		"&": {
			height: "13rem",
			maxHeight: "40vh",
			fontSize: "var(--text-xs)",
		},
		".cm-scroller": {
			overflow: "auto",
			fontFamily: "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
		},
		".cm-content": {
			padding: "0.5rem 0.25rem",
		},
	};
	const keybindings = [
		{
			key: "Mod-Enter",
			run: () => {
				handleAdd();
				return true;
			},
		},
	];

	let entryCount = $derived(countInputEntries(urlText));
	let isJsonMode = $derived.by(() => {
		const t = urlText.trim();
		return t.startsWith("[") || t.startsWith("{");
	});
	let hasJsonError = $derived.by(() => {
		if (!isJsonMode) return false;
		try {
			JSON.parse(urlText);
			return false;
		} catch {
			return true;
		}
	});

	function appendInputText(incoming: string) {
		const trimmed = incoming.trim();
		if (!urlText.trim() || trimmed.startsWith("[") || trimmed.startsWith("{")) {
			urlText = incoming;
			return;
		}
		const prefix = urlText.endsWith("\n") ? "" : "\n";
		urlText += `${prefix}${incoming}`;
	}

	async function handlePasteClipboard() {
		try {
			const clip = await readFromClipboard();
			if (!clip.trim()) {
				toast.info("Clipboard is empty");
				return;
			}
			appendInputText(clip);
			toast.success("Pasted from clipboard");
		} catch (err) {
			toast.error(`Paste failed: ${formatError(err)}`);
		}
	}

	async function handleLoadFile() {
		try {
			const file = await loadLinksFromFile();
			if (!file) return;
			if (!file.content.trim()) {
				toast.info("Selected file is empty");
				return;
			}
			appendInputText(file.content);
			toast.success("File loaded");
		} catch (err) {
			toast.error(`Load failed: ${formatError(err)}`);
		}
	}

	function handleFormatJson() {
		try {
			urlText = JSON.stringify(JSON.parse(urlText), null, 2);
		} catch {
			toast.error("Invalid JSON syntax");
		}
	}

	function handleAdd() {
		const res = onSubmit(urlText);

		if (res.parseError) {
			toast.error(res.parseError);
			return;
		}
		if (res.added > 0) {
			if (res.accessDenied === res.added) {
				toast.info(
					`${res.accessDenied} ${res.accessDenied === 1 ? "link" : "links"} flagged No access from earlier run`,
				);
			} else if (res.accessDenied > 0) {
				toast.success(`Added ${res.added} to queue (${res.accessDenied} flagged No access)`);
			} else {
				toast.success(`Added ${res.added} to queue`);
			}
		}
		if (res.duplicates > 0) {
			toast.info(`Skipped ${res.duplicates} duplicate${res.duplicates === 1 ? "" : "s"}`);
		}
		if (res.invalid.length > 0) {
			if (!isJsonMode) {
				urlText = res.invalid.join("\n");
			}
			toast.error(
				`Skipped ${res.invalid.length} invalid link${res.invalid.length === 1 ? "" : "s"}`,
			);
			return;
		}

		urlText = "";
		open = false;
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="flex max-h-5/6 flex-col sm:max-w-xl">
		<Dialog.Header class="shrink-0">
			<Dialog.Title>Add URLs</Dialog.Title>
			<Dialog.Description>Paste links, [title](url), or JSON</Dialog.Description>
		</Dialog.Header>

		<div class="flex min-h-0 flex-1 flex-col gap-3">
			<div class="flex flex-wrap items-center justify-between gap-2">
				<div class="flex flex-wrap items-center gap-1.5">
					<Button size="sm" variant="outline" onclick={handleLoadFile}>
						<FileUpIcon data-icon="inline-start" />
						Load file
					</Button>
					<Button size="sm" variant="outline" onclick={handlePasteClipboard}>
						<ClipboardPasteIcon data-icon="inline-start" />
						Paste
					</Button>
					{#if isJsonMode}
						<Button size="sm" variant="outline" disabled={hasJsonError} onclick={handleFormatJson}>
							<BracesIcon data-icon="inline-start" />
							Format
						</Button>
					{/if}
				</div>

				<div class="flex items-center gap-2">
					{#if hasJsonError}
						<Badge variant="destructive">Invalid JSON</Badge>
					{/if}
					<Badge variant="secondary" class="tabular-nums">
						{entryCount}
						{entryCount === 1 ? "item" : "items"}
					</Badge>
				</div>
			</div>

			<Field.FieldGroup class="min-h-0 flex-1">
				<Field.Field class="min-h-0 flex-1" data-invalid={hasJsonError || undefined}>
					<Field.FieldLabel for="url-lines" class="sr-only">
						SharePoint links or JSON
					</Field.FieldLabel>
					<div
						id="url-lines"
						class={cn(
							"border-input bg-background focus-within:border-ring focus-within:ring-ring/50 overflow-hidden rounded-md border shadow-xs transition focus-within:ring-3",
							hasJsonError &&
								"border-destructive focus-within:border-destructive focus-within:ring-destructive/20",
						)}
					>
						{#if editorPromise}
							{#await editorPromise}
								<div class="flex h-52 items-center justify-center">
									<Spinner />
								</div>
							{:then editor}
								<editor.CodeMirror
									bind:value={urlText}
									lang={isJsonMode ? editor.jsonLang : undefined}
									theme={mode.current === "dark" ? editor.githubDark : undefined}
									nodebounce
									lineWrapping
									lineNumbers
									foldGutter={false}
									useTab={isJsonMode}
									closeBrackets={isJsonMode}
									placeholder={`https://tenant.sharepoint.com/:v:/...\nhttps://tenant.sharepoint.com/:b:/...\n[Lecture 01.mp4](https://...)\n[{"filename": "Lecture 01.mp4", "link": "https://..."}]`}
									{keybindings}
									styles={editorStyles}
								/>
							{/await}
						{/if}
					</div>
				</Field.Field>
			</Field.FieldGroup>
		</div>

		<Dialog.Footer class="shrink-0 sm:justify-between">
			<Button variant="ghost" disabled={!urlText.trim()} onclick={() => (urlText = "")}>
				Clear
			</Button>
			<Button disabled={entryCount === 0 || hasJsonError} onclick={handleAdd}>Add</Button>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
