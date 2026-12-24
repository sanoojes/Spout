import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { toast } from "svelte-sonner";
import { formatError } from "$lib/utils";

export class UpdaterState {
	available = $state<Update | null>(null);
	checking = $state(false);
	installing = $state(false);
	progress = $state(0);
	downloadedBytes = $state(0);
	totalBytes = $state<number | null>(null);
	dismissed = $state(false);
	lastChecked = $state(false);

	async checkForUpdate(silent = false): Promise<Update | null> {
		if (this.checking || this.installing) return this.available;
		this.checking = true;
		try {
			const update = await check();
			this.available = update;
			this.lastChecked = true;
			if (update) {
				this.dismissed = false;
				if (!silent) {
					toast.info(`Update available: v${update.version}`);
				}
			} else if (!silent) {
				toast.success("Spout is up to date");
			}
			return update;
		} catch (err) {
			if (!silent) {
				toast.error(`Update check failed: ${formatError(err)}`);
			}
			return null;
		} finally {
			this.checking = false;
		}
	}

	async installAndRestart(beforeInstall?: () => Promise<void>): Promise<void> {
		const update = this.available;
		if (!update || this.installing) return;

		this.installing = true;
		this.progress = 0;
		this.downloadedBytes = 0;
		this.totalBytes = null;

		try {
			if (beforeInstall) {
				await beforeInstall();
			}
			await update.downloadAndInstall((event) => {
				switch (event.event) {
					case "Started":
						this.totalBytes = event.data.contentLength ?? null;
						break;
					case "Progress":
						this.downloadedBytes += event.data.chunkLength;
						if (this.totalBytes && this.totalBytes > 0) {
							this.progress = Math.min(
								100,
								Math.round((this.downloadedBytes / this.totalBytes) * 100),
							);
						}
						break;
					case "Finished":
						this.progress = 100;
						break;
				}
			});
			await relaunch();
		} catch (err) {
			this.installing = false;
			toast.error(`Update failed: ${formatError(err)}`);
		}
	}

	dismiss(): void {
		this.dismissed = true;
	}
}
