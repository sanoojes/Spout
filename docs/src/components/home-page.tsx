import Link from "fumadocs-core/link";
import { SpoutWindowPreview } from "@/components/spout-preview";
import { changelogRoute, docLinks, releasesUrl } from "@/lib/shared";

export function HomePage() {
  return (
    <main className="flex flex-1 flex-col">
      <section className="mx-auto flex w-full max-w-5xl flex-col items-center px-4 pt-14 pb-16 sm:px-6 lg:pt-20 lg:pb-20">
        <div className="flex max-w-3xl flex-col items-center text-center">
          <h1 className="text-fd-foreground text-[clamp(2.25rem,4.4vw,3.5rem)] leading-[1.06] font-medium tracking-tight text-balance">
            Download SharePoint lectures, PDFs, and transcripts
          </h1>

          <p className="text-fd-muted-foreground mt-4 max-w-xl text-base leading-relaxed text-pretty">
            Sign in once and save videos, audio, and documents offline
          </p>

          <div className="mt-7 flex flex-wrap items-center justify-center gap-3">
            <Link
              href="/docs/getting-started"
              className="bg-fd-primary text-fd-primary-foreground focus-visible:outline-fd-ring inline-flex h-10 items-center rounded-lg px-5 text-sm font-medium transition-opacity duration-150 hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2"
            >
              Get started
            </Link>
            <Link
              href="/docs"
              className="border-fd-border bg-fd-card text-fd-foreground hover:bg-fd-accent focus-visible:outline-fd-ring inline-flex h-10 items-center rounded-lg border px-5 text-sm font-medium transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2"
            >
              Read docs
            </Link>
          </div>

          <p className="text-fd-muted-foreground mt-4 text-xs">
            Available for Linux and Windows on{" "}
            <a
              href={releasesUrl}
              target="_blank"
              rel="noreferrer"
              className="text-fd-foreground decoration-fd-border hover:decoration-fd-primary underline underline-offset-4 transition-colors"
            >
              GitHub Releases
            </a>
            , or built from source on macOS
          </p>
        </div>

        <div className="mt-12 w-full">
          <SpoutWindowPreview />
        </div>
      </section>

      <section aria-label="Documentation" className="border-fd-border border-t">
        <div className="mx-auto grid w-full max-w-5xl grid-cols-1 gap-6 px-4 py-12 sm:px-6 lg:grid-cols-12">
          <Link
            href={docLinks[0].href}
            className="group border-fd-border bg-fd-card hover:bg-fd-accent focus-visible:outline-fd-ring flex flex-col justify-between rounded-xl border p-6 transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2 lg:col-span-5"
          >
            <div>
              <span className="text-fd-muted-foreground font-mono text-xs">Quickstart</span>
              <h2 className="text-fd-foreground mt-2 text-lg font-medium tracking-tight">
                {docLinks[0].title}
              </h2>
              <p className="text-fd-muted-foreground mt-2 text-sm leading-relaxed text-pretty">
                {docLinks[0].description}
              </p>
            </div>
            <span className="text-fd-primary mt-6 text-sm font-medium">Install and setup</span>
          </Link>

          <div className="border-fd-border bg-fd-card divide-fd-border divide-y overflow-hidden rounded-xl border lg:col-span-7">
            {docLinks.slice(1).map((link) => (
              <Link
                key={link.href}
                href={link.href}
                className="hover:bg-fd-accent focus-visible:outline-fd-ring flex items-center justify-between gap-4 px-5 py-4 transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2"
              >
                <div className="min-w-0">
                  <div className="text-fd-foreground text-sm font-medium">{link.title}</div>
                  <p className="text-fd-muted-foreground mt-0.5 text-sm text-pretty">
                    {link.description}
                  </p>
                </div>
                <span className="text-fd-muted-foreground shrink-0 font-mono text-xs">Guide</span>
              </Link>
            ))}
          </div>
        </div>
      </section>

      <footer className="border-fd-border text-fd-muted-foreground mt-auto border-t">
        <div className="mx-auto flex w-full max-w-5xl flex-wrap items-center justify-between gap-3 px-4 py-5 text-xs sm:px-6">
          <span>Built for educational purposes. Not affiliated with Microsoft Corporation.</span>
          <div className="flex items-center gap-4">
            <Link href={changelogRoute} className="hover:text-fd-foreground transition-colors">
              Changelog
            </Link>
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
