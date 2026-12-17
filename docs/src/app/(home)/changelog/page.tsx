import type { Metadata } from "next";
import { ChangelogTimeline, type ChangelogTimelineEntry } from "@/components/changelog";
import { getMDXComponents } from "@/components/mdx";
import { appName, changelogRoute, releasesUrl, siteUrl } from "@/lib/shared";
import { changelogSource } from "@/lib/source";

export const metadata: Metadata = {
  title: "Changelog",
  description: `Release history and updates for ${appName}.`,
  alternates: {
    canonical: `${siteUrl}${changelogRoute}`,
  },
};

export default function Page() {
  const entries: ChangelogTimelineEntry[] = changelogSource.getPages().map((page) => {
    const MDX = page.data.body;
    const title = page.data.title ?? page.url;
    const version = page.data.version;

    return {
      id: page.url,
      title,
      date: new Date(page.data.date),
      versions: version && !title.includes(version) ? [{ name: "spout", version }] : undefined,
      url: releasesUrl,
      body: <MDX components={getMDXComponents()} />,
    };
  });

  return (
    <main className="mx-auto flex w-full max-w-4xl flex-1 flex-col gap-10 px-4 py-12 sm:px-6 lg:py-16">
      <header className="flex flex-col gap-2">
        <h1 className="text-fd-foreground text-3xl font-medium tracking-tight">Changelog</h1>
        <p className="text-fd-muted-foreground text-sm">
          Release history and updates for {appName}
        </p>
      </header>

      <ChangelogTimeline entries={entries} />
    </main>
  );
}
