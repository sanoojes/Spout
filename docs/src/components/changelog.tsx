import type { ChangelogEntry } from "@fumadocs/changelog";
import { createMarkdownRenderer } from "fumadocs-core/content/md";
import { rehypeCode } from "fumadocs-core/mdx-plugins/rehype-code";
import { remarkGfm } from "fumadocs-core/mdx-plugins/remark-gfm";
import defaultMdxComponents from "fumadocs-ui/mdx";
import { type ReactNode, Suspense } from "react";

export interface ChangelogTimelineEntry extends ChangelogEntry {
  /** rendered content, replaces `content` */
  body?: ReactNode;
}

const { Markdown } = createMarkdownRenderer({
  remarkPlugins: [remarkGfm],
  rehypePlugins: [[rehypeCode, { fallbackLanguage: "plaintext", tab: false }]],
});

const mdxComponents = {
  ...defaultMdxComponents,
  img: "img" as const,
};

const monthFormat = new Intl.DateTimeFormat("en-US", {
  month: "long",
  year: "numeric",
  timeZone: "UTC",
});

const dayFormat = new Intl.DateTimeFormat("en-US", {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});

export function ChangelogTimeline({ entries }: { entries: ChangelogTimelineEntry[] }) {
  const months = new Map<string, ChangelogTimelineEntry[]>();

  for (const entry of [...entries].sort((a, b) => b.date.getTime() - a.date.getTime())) {
    const month = monthFormat.format(entry.date);
    const items = months.get(month);
    if (items) items.push(entry);
    else months.set(month, [entry]);
  }

  return (
    <div className="flex flex-col gap-8">
      {Array.from(months, ([month, items]) => (
        <section key={month}>
          <h2 className="bg-fd-background/80 text-fd-muted-foreground sticky top-14 z-10 py-4 text-sm font-medium backdrop-blur-sm">
            {month}
          </h2>
          <ol className="border-fd-border ms-3 border-s ps-6">
            {items.map((entry) => (
              <ChangelogItem key={entry.id} entry={entry} />
            ))}
          </ol>
        </section>
      ))}
    </div>
  );
}

function ChangelogItem({ entry }: { entry: ChangelogTimelineEntry }) {
  const versions = entry.versions?.filter(
    ({ name, version }) => `${name}@${version}` !== entry.title,
  );

  return (
    <li id={entry.id} className="scroll-mt-28 pb-10 last:pb-0">
      <div className="mb-2 flex flex-wrap items-center gap-1.5">
        <time
          dateTime={entry.date.toISOString()}
          className="text-fd-primary relative pe-2 text-xs font-medium tabular-nums"
        >
          <span className="bg-fd-primary absolute -start-6 top-1/2 size-2 -translate-x-1/2 -translate-y-1/2 rounded-full rtl:translate-x-1/2" />
          {dayFormat.format(entry.date)}
        </time>
        {versions?.map(({ name, version }) => (
          <span
            key={name}
            className="border-fd-border bg-fd-secondary text-fd-secondary-foreground rounded-md border px-1.5 py-0.5 font-mono text-xs"
          >
            {name}@{version}
          </span>
        ))}
      </div>
      <h3 className="mb-4 text-lg font-semibold">
        {entry.url ? (
          <a href={entry.url} target="_blank" rel="noreferrer" className="hover:text-fd-primary">
            {entry.title}
          </a>
        ) : (
          entry.title
        )}
      </h3>
      <div className="prose prose-sm text-fd-muted-foreground max-w-none">
        {entry.body ??
          (entry.content ? (
            <Suspense>
              <Markdown async components={mdxComponents}>
                {entry.content}
              </Markdown>
            </Suspense>
          ) : null)}
      </div>
    </li>
  );
}
