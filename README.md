![Spout](src-tauri/icons/64x64.png)

# Spout

Desktop downloader for SharePoint, OneDrive, and Microsoft Stream videos, audio, transcripts, and PDF documents.

> **Disclaimer:** Built for educational purposes, with no intent to cause harm. Only download content you are authorized to access and comply with your organization's SharePoint and Microsoft 365 rules; you are solely responsible for your actions, and the author assumes no liability for misuse. Not affiliated with or endorsed by Microsoft Corporation.

### Documentation & Legal

- Docs: [spout.sanooj.uk](https://spout.sanooj.uk)
- [Privacy Policy](https://spout.sanooj.uk/docs/privacy) · [Terms of Service](https://spout.sanooj.uk/docs/terms) · Contact: [hi@sanooj.es](mailto:hi@sanooj.es) / [mail@sanooj.uk](mailto:mail@sanooj.uk)

### Features

- Native HTTP/2 DASH downloader with `yt-dlp`, `FFmpeg`, and direct fallback
- Video (`mp4`, `mkv`, `mov`, `webm`, `avi`, `flv`), audio (`m4a`, `mp3`), PDFs, and transcripts (`vtt`, `srt`, `txt`, `json`)
- Persistent background Chromium session for SSO/MFA sign-in
- Batch URL/folder import, automatic retries, file-conflict prompts, and token-redacted logs

### Requirements

- A [Chromium-based browser](https://www.chromium.org/getting-involved/download-chromium/) (`chromium`, `google-chrome`, `microsoft-edge`, or `brave-browser`; snapshots also at [download-chromium.appspot.com](https://download-chromium.appspot.com))
- [FFmpeg](https://ffmpeg.org/download.html)
- [yt-dlp](https://github.com/yt-dlp/yt-dlp#installation) _(optional — used for `yt-dlp`/`Direct` modes and `Auto` fallback)_
- Windows, Linux, or macOS

Building or running from source also requires [Rust](https://www.rust-lang.org/tools/install), [Bun](https://bun.sh/), and [Tauri v2 system prerequisites](https://v2.tauri.app/start/prerequisites/).

### Build

Prebuilt releases target Linux and Windows; macOS users can build directly from the repository root:

```bash
bun install
bun run tauri build
```

### Run from source

```bash
bun install
bun run tauri dev
```

### AI Disclosure

This codebase and documentation are AI-generated, with roughly 10-25% human input, direction, and review.

### License

GPL-3.0 — see [LICENSE](./LICENSE).
