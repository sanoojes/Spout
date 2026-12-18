import Link from "fumadocs-core/link";
import { DocsLayout } from "fumadocs-ui/layouts/docs";
import { baseOptions } from "@/lib/layout.shared";
import { changelogRoute } from "@/lib/shared";
import { source } from "@/lib/source";

function ChangelogIcon() {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 16 16"
      className="size-4 shrink-0"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M8 4v4l2.5 1.5" />
      <path d="M3.05 8a5 5 0 1 1 1.15 3.2" />
      <path d="M2.5 11.5H5V9" />
    </svg>
  );
}

export default function Layout({ children }: LayoutProps<"/docs">) {
  return (
    <DocsLayout
      tree={source.getPageTree()}
      {...baseOptions()}
      sidebar={{
        footer: (
          <Link
            href={changelogRoute}
            className="text-fd-muted-foreground hover:bg-fd-accent/50 hover:text-fd-accent-foreground mt-2 flex items-center gap-2 rounded-lg border px-2.5 py-2 text-sm transition-colors"
          >
            <ChangelogIcon />
            <span>Changelog</span>
          </Link>
        ),
      }}
    >
      {children}
    </DocsLayout>
  );
}
