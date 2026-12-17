import { cn } from "cn";
import Link from "fumadocs-core/link";
import { docLinks, releasesUrl } from "@/lib/shared";

const workflowSteps = [
  {
    step: "01",
    title: "Local Auth",
    description: "Chromium SSO and MFA saved locally.",
  },
  {
    step: "02",
    title: "Extraction",
    description: "HTTP/2 DASH, yt-dlp, FFmpeg, transcripts, and PDFs.",
  },
  {
    step: "03",
    title: "Queue & Tray",
    description: "Batches, folder imports, and background tray runs.",
  },
] as const;

const queuePreview = [
  {
    name: "CS240 Lecture 09",
    format: "MP4",
    url: "<tenant>.sharepoint.com/…/Lecture_09",
    status: "Downloading",
    dotClass: "bg-fd-primary",
    progress: 68,
    detail: "14.2 MB/s · +VTT",
  },
  {
    name: "Week 04 Reading",
    format: "PDF",
    url: "<tenant>.sharepoint.com/…/Week_04.pdf",
    status: "Queued",
    dotClass: "bg-fd-primary/45",
    progress: 0,
    detail: "Up next (#1)",
  },
  {
    name: "Lab 02 Recording",
    format: "MP4",
    url: "<tenant>.sharepoint.com/…/Lab_02",
    status: "Done",
    dotClass: "bg-emerald-600 dark:bg-emerald-400",
    progress: 100,
    detail: "Captions embedded",
  },
  {
    name: "Seminar Transcript",
    format: "VTT",
    url: "<tenant>.sharepoint.com/…/Seminar.vtt",
    status: "Done",
    dotClass: "bg-emerald-600 dark:bg-emerald-400",
    progress: 100,
    detail: "Saved",
  },
] as const;

function ArrowIcon() {
  return (
    <svg aria-hidden="true" viewBox="0 0 16 16" className="size-4 shrink-0 rtl:-scale-x-100">
      <path
        d="M3 8h9M8.5 4.5 12 8l-3.5 3.5"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function HomePage() {
  return (
    <main className="flex flex-1 flex-col">
      <section className="mx-auto grid w-full max-w-6xl grid-cols-1 items-center gap-10 px-4 pt-12 pb-14 sm:px-6 lg:grid-cols-12 lg:gap-12 lg:pt-20 lg:pb-20">
        <div className="flex flex-col items-start lg:col-span-5">
          <h1 className="text-fd-foreground max-w-[16ch] text-[clamp(2.25rem,3.8vw,3.15rem)] leading-[1.06] font-medium tracking-[-0.025em] text-balance">
            Download SharePoint videos, PDFs, and transcripts
          </h1>

          <p className="text-fd-muted-foreground mt-4 max-w-[30rem] text-base leading-relaxed text-pretty">
            Local Chromium auth, HTTP/2 DASH, yt-dlp, and FFmpeg.
          </p>

          <div className="mt-7 flex flex-wrap items-center gap-3">
            <Link
              href="/docs/getting-started"
              className="bg-fd-primary text-fd-primary-foreground focus-visible:outline-fd-ring inline-flex h-10 items-center gap-2 rounded-lg px-5 text-sm font-medium transition-opacity duration-150 hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2"
            >
              Get started
              <ArrowIcon />
            </Link>
            <Link
              href="/docs"
              className="border-fd-border bg-fd-card text-fd-foreground hover:bg-fd-accent focus-visible:outline-fd-ring inline-flex h-10 items-center rounded-lg border px-5 text-sm font-medium transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2"
            >
              Docs
            </Link>
          </div>

          <p className="text-fd-muted-foreground mt-4 text-xs">
            <a
              href={releasesUrl}
              target="_blank"
              rel="noreferrer"
              className="text-fd-foreground decoration-fd-border hover:decoration-fd-primary underline underline-offset-4 transition-colors"
            >
              Releases
            </a>{" "}
            · Linux · Windows · macOS (source)
          </p>
        </div>

        <div className="lg:col-span-7">
          <div className="border-fd-border bg-fd-card overflow-hidden rounded-xl border shadow-sm">
            <div className="border-fd-border bg-fd-muted/35 text-fd-muted-foreground flex items-center justify-between gap-2 border-b px-4 py-2.5 text-xs tabular-nums">
              <span className="text-fd-foreground font-medium">Queue</span>
              <span>1 active · 1 queued · 2 done</span>
            </div>

            <div className="divide-fd-border divide-y">
              <div className="text-fd-muted-foreground grid grid-cols-12 items-center gap-3 px-4 py-2 text-xs font-medium">
                <span className="col-span-7 sm:col-span-6">File</span>
                <span className="hidden sm:col-span-2 sm:block">Status</span>
                <span className="col-span-5 sm:col-span-4">Progress</span>
              </div>

              {queuePreview.map((row) => (
                <div key={row.name} className="grid grid-cols-12 items-center gap-3 px-4 py-3">
                  <div className="col-span-7 min-w-0 sm:col-span-6">
                    <div className="flex items-center gap-2">
                      <span className="text-fd-foreground truncate text-sm font-medium">
                        {row.name}
                      </span>
                      <span className="border-fd-border bg-fd-muted text-fd-muted-foreground shrink-0 rounded border px-1.5 py-0.5 font-mono text-[11px] leading-none">
                        {row.format}
                      </span>
                    </div>
                    <p className="text-fd-muted-foreground mt-0.5 truncate font-mono text-xs">
                      {row.url}
                    </p>
                  </div>

                  <div className="text-fd-foreground hidden items-center gap-1.5 text-xs font-medium sm:col-span-2 sm:flex">
                    <span className={cn("size-1.5 shrink-0 rounded-full", row.dotClass)} />
                    <span className="truncate">{row.status}</span>
                  </div>

                  <div className="col-span-5 min-w-0 sm:col-span-4">
                    {row.progress > 0 && row.progress < 100 ? (
                      <div className="flex flex-col gap-1">
                        <div className="flex items-center gap-2">
                          <div className="bg-fd-muted h-1.5 flex-1 overflow-hidden rounded-full">
                            <div
                              className="bg-fd-primary h-full rounded-full"
                              style={{ width: `${row.progress}%` }}
                            />
                          </div>
                          <span className="text-fd-foreground w-8 text-right font-mono text-xs font-medium tabular-nums">
                            {row.progress}%
                          </span>
                        </div>
                        <span className="text-fd-muted-foreground truncate font-mono text-[11px] tabular-nums">
                          {row.detail}
                        </span>
                      </div>
                    ) : row.progress === 100 ? (
                      <div className="text-fd-foreground flex items-center gap-1.5 font-mono text-xs tabular-nums">
                        <svg
                          aria-hidden="true"
                          viewBox="0 0 16 16"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="1.5"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                          className="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
                        >
                          <path d="M3.5 8.5 6.5 11.5 12.5 5" />
                        </svg>
                        <span className="truncate">{row.detail}</span>
                      </div>
                    ) : (
                      <span className="text-fd-muted-foreground font-mono text-xs">
                        {row.detail}
                      </span>
                    )}
                  </div>
                </div>
              ))}
            </div>
          </div>
        </div>
      </section>

      <section aria-label="How Spout works" className="border-fd-border border-t">
        <div className="mx-auto grid w-full max-w-6xl grid-cols-1 gap-8 px-4 py-10 sm:px-6 md:grid-cols-3">
          {workflowSteps.map((item) => (
            <div key={item.step} className="flex flex-col gap-1.5">
              <div className="flex items-center gap-2">
                <span className="text-fd-primary font-mono text-xs font-medium">{item.step}</span>
                <h2 className="text-fd-foreground text-sm font-medium">{item.title}</h2>
              </div>
              <p className="text-fd-muted-foreground text-sm leading-relaxed text-pretty">
                {item.description}
              </p>
            </div>
          ))}
        </div>
      </section>

      <section aria-label="Documentation" className="border-fd-border border-t">
        <div className="mx-auto grid w-full max-w-6xl grid-cols-1 gap-4 px-4 py-10 sm:grid-cols-2 sm:px-6 lg:grid-cols-4">
          {docLinks.map((link) => (
            <Link
              key={link.href}
              href={link.href}
              className="group border-fd-border bg-fd-card hover:bg-fd-accent focus-visible:outline-fd-ring flex flex-col justify-between rounded-xl border p-5 transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2"
            >
              <div>
                <div className="text-fd-foreground flex items-center justify-between gap-2 text-sm font-medium">
                  <span>{link.title}</span>
                  <span className="text-fd-muted-foreground group-hover:text-fd-foreground transition-transform duration-150 group-hover:translate-x-0.5">
                    <ArrowIcon />
                  </span>
                </div>
                <p className="text-fd-muted-foreground mt-2 text-sm leading-relaxed text-pretty">
                  {link.description}
                </p>
              </div>
            </Link>
          ))}
        </div>
      </section>

      <footer className="border-fd-border text-fd-muted-foreground mt-auto border-t">
        <div className="mx-auto flex w-full max-w-6xl flex-wrap items-center justify-between gap-3 px-4 py-5 text-xs sm:px-6">
          <span>Built for educational purposes · Not affiliated with Microsoft Corporation</span>
          <div className="flex items-center gap-4">
            <a
              href={releasesUrl}
              target="_blank"
              rel="noreferrer"
              className="hover:text-fd-foreground transition-colors"
            >
              Releases
            </a>
            <Link href="/docs/privacy" className="hover:text-fd-foreground transition-colors">
              Privacy
            </Link>
            <Link href="/docs/terms" className="hover:text-fd-foreground transition-colors">
              Terms
            </Link>
          </div>
        </div>
      </footer>
    </main>
  );
}
