# Spout

## 1.1.1 - 2026-12-29

Throttle reporting, countdown accuracy, and docs SEO fixes.

### Fixed

- Tick rate-limit and retry countdowns live every 250ms and clear countdown timers cleanly on stop, failure, and reset
- Surface exact throttle reasons (`HTTP 429`, `HTTP 503`, `throttle.htm`) across Native DASH, `yt-dlp`, direct HTTP downloads, and queue retries
- Parse `yt-dlp` throttle warnings and tagged `Sleeping ...` retry lines from both `stdout` and `stderr`, with safe duration bounds and `ERROR:` preservation
- Enforce shared per-host concurrency backoff on rate limits even when using a fixed DASH connection count, and stop in-flight segment completions from overwriting active cooldown countdowns
- Detect DOM-based SharePoint throttling via `throttleerror.js` and read `#errortext` instead of full body text
- Tightened `throttleReasonLabel` matching to avoid false positives on filenames or URLs containing `429`/`503`
- Avoid logging `"HTTP throttle.htm"` in Native DASH throttle warnings
- Pass desktop, display, GPU, and WebKit environment variables through Turborepo `spout#dev` (`passThroughEnv`) to fix WebKitGTK GBM buffer errors under `turbo dev`

### Improved

- Show immediate `Stopping…` feedback (and clear active countdowns) when stopping downloads, and use a distinct `ListX` icon for `Unqueue` on queued items
- Enriched docs site metadata, Open Graph/Twitter titles, canonical URLs, and `SoftwareApplication` JSON-LD
- Removed unused `auto_mode` parameters from `DashHostGate::acquire` and `DashHostGate::record_success_at`
- Extracted countdown and download event handlers from `QueueState` to reduce complexity
- Extracted `stopControl` snippet in `HeaderBar` to reduce template complexity

## 1.1.0 - 2026-12-25

Reliability, throttling, and onboarding improvements across downloads, settings, and queue UX.

### Added

- In-app updater via GitHub Releases (`tauri-plugin-updater` + `tauri-plugin-process`) with silent startup check, dismissible banner, release-notes dialog with download progress, and manual `Check now` in Settings → App
- Single-instance enforcement (`tauri-plugin-single-instance`) so launching Spout again focuses the existing window
- Window size and position persistence (`tauri-plugin-window-state`)
- Rate-limit status syncing from Native DASH downloads directly to the queue UI (`Rate-limited` status label, amber dot, retry countdown, and connection count)
- Adaptive AIMD ceiling probing in `DashHostGate` so downloads recover back toward full speed after temporary SharePoint throttling
- `Throttle.htm` detection across browser extraction, HTTP redirects, and manifest/segment downloads
- Resolved executable paths shown as placeholders in Engine settings (instead of generic `System PATH`), plus clean FFmpeg version parsing
- Live `Re-check` button in Engine settings and one-click `Use Native` switch when `yt-dlp` is missing and `FFmpeg` is available

### Improved

- Gate initial parallel queue startup to 1 item until the first download verifies SharePoint sign-in, preventing multiple login tabs
- Downloader-aware dependency checks: `Native` and `FFmpeg` no longer warn about missing `yt-dlp`; `Auto` skips missing `yt-dlp` (and missing `FFmpeg` when direct fallback is available)
- Consolidated `wait_for_cancel` checks and hardened stop/unqueue handling with a joined split button in `HeaderBar`
- Modularized `SettingsDialog` and refined save/apply flow: disabled Save when unchanged, trimmed equality checks, and prompt only for active-download-affecting changes
- Fixed `Alert.Action` grid layout to prevent wide buttons from overlapping alert text

### Fixed

- HTTP `503` and `throttle.htm` now trigger shared host cooldown, jitter, sticky backoff streak, and `Retry-After` honoring up to 180s
- Stop `Auto` fallback from hammering SharePoint with `yt-dlp`/`FFmpeg` on `429`/`503`/`throttle.htm`
- Prevent late `stopped` events from overwriting `idle` queue items

## 1.0.0 - 2026-12-17

Initial desktop release for Linux and Windows (macOS from source).

- Local Chromium SSO and MFA authentication
- SharePoint, OneDrive, and Microsoft Stream downloads via HTTP/2 DASH, yt-dlp, and FFmpeg
- Transcript (`.vtt`) and PDF document downloads
- URL, JSON batch, and folder imports with queue management and system tray support
