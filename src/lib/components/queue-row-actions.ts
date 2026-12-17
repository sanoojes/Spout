import { toast } from "svelte-sonner";
import { copyToClipboard, openSystemPath } from "$lib/api/tauri";
import { formatError } from "$lib/utils";

export async function copyVideoLink(url: string): Promise<boolean> {
	try {
		await copyToClipboard(url);
		toast.success("Link copied");
		return true;
	} catch (err) {
		toast.error(`Copy failed: ${formatError(err)}`);
		return false;
	}
}

export async function copyErrorMessage(error: string, label = "Error"): Promise<boolean> {
	if (!error) return false;
	try {
		await copyToClipboard(error);
		toast.success(`${label} copied`);
		return true;
	} catch (err) {
		toast.error(`Copy failed: ${formatError(err)}`);
		return false;
	}
}

export async function openVideoFile(outputPath: string): Promise<void> {
	if (!outputPath) return;
	try {
		await openSystemPath(outputPath);
	} catch (err) {
		toast.error(`Cannot open file: ${formatError(err)}`);
	}
}
