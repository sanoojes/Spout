import type { Metadata } from "next";
import Link from "fumadocs-core/link";
import { HomeLayout } from "fumadocs-ui/layouts/home";
import { homeOptions } from "@/lib/layout.shared";
import { docLinks } from "@/lib/shared";

export const metadata: Metadata = {
  title: "404",
  description: "Page not found.",
  robots: {
    index: false,
    follow: false,
  },
};

export default function NotFound() {
  return (
    <HomeLayout {...homeOptions()}>
      <main className="mx-auto flex w-full max-w-3xl flex-1 flex-col justify-center px-4 py-16 sm:px-6">
        <span className="text-fd-primary font-mono text-xs font-medium">404</span>

        <h1 className="text-fd-foreground mt-2 text-2xl font-medium tracking-[-0.02em] sm:text-3xl">
          Page not found
        </h1>

        <p className="text-fd-muted-foreground mt-2 text-sm">
          The page you requested does not exist or moved.
        </p>

        <div className="mt-6 flex flex-wrap items-center gap-3">
          <Link
            href="/"
            className="bg-fd-primary text-fd-primary-foreground focus-visible:outline-fd-ring inline-flex h-9 items-center rounded-lg px-4 text-sm font-medium transition-opacity duration-150 hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2"
          >
            Home
          </Link>
          <Link
            href="/docs"
            className="border-fd-border bg-fd-card text-fd-foreground hover:bg-fd-accent focus-visible:outline-fd-ring inline-flex h-9 items-center rounded-lg border px-4 text-sm font-medium transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2"
          >
            Docs
          </Link>
        </div>

        <div className="border-fd-border mt-10 border-t pt-6">
          <p className="text-fd-muted-foreground mb-3 text-xs font-medium">Documentation</p>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            {docLinks.map((link) => (
              <Link
                key={link.href}
                href={link.href}
                className="border-fd-border bg-fd-card hover:bg-fd-accent focus-visible:outline-fd-ring flex items-center justify-between gap-3 rounded-lg border px-3.5 py-2.5 text-sm transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-2"
              >
                <span className="text-fd-foreground font-medium">{link.title}</span>
                <span className="text-fd-muted-foreground truncate font-mono text-xs">
                  {link.href}
                </span>
              </Link>
            ))}
          </div>
        </div>
      </main>
    </HomeLayout>
  );
}
