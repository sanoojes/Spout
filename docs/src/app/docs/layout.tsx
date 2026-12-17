import { DocsLayout } from "fumadocs-ui/layouts/docs";
import { baseOptions } from "@/lib/layout.shared";
import { changelogRoute } from "@/lib/shared";
import { source } from "@/lib/source";

function ChangelogIcon() {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 16 16"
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
      links={[
        {
          text: "Changelog",
          url: changelogRoute,
          icon: <ChangelogIcon />,
          active: "nested-url",
        },
      ]}
    >
      {children}
    </DocsLayout>
  );
}
