import { cn } from "cn";
import { SpoutLogo } from "@/lib/layout.shared";

interface PreviewRow {
  id: string;
  name: string;
  format: string;
  url: string;
  status: "downloading" | "queued" | "done";
  progress: number;
  detail: string;
}

const PREVIEW_ROWS: PreviewRow[] = [
  {
    id: "lecture-09",
    name: "CS240 Lecture 09",
    format: "MP4",
    url: "tenant.sharepoint.com/sites/cs240/Lecture_09",
    status: "downloading",
    progress: 68,
    detail: "14.2 MB/s (+VTT)",
  },
  {
    id: "week-04",
    name: "Week 04 Reading",
    format: "PDF",
    url: "tenant.sharepoint.com/sites/cs240/Week_04.pdf",
    status: "queued",
    progress: 0,
    detail: "Up next (#1)",
  },
  {
    id: "lab-02",
    name: "Lab 02 Recording",
    format: "MP4",
    url: "tenant.sharepoint.com/sites/cs240/Lab_02",
    status: "done",
    progress: 100,
    detail: "100%",
  },
  {
    id: "seminar-vtt",
    name: "Seminar Transcript",
    format: "VTT",
    url: "tenant.sharepoint.com/sites/cs240/Seminar.vtt",
    status: "done",
    progress: 100,
    detail: "100%",
  },
];

function CheckIcon() {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      className="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
    >
      <path d="M3.5 8.5 6.5 11.5 12.5 5" />
    </svg>
  );
}

export function SpoutWindowPreview() {
  return (
    <div className="border-fd-border bg-fd-card overflow-hidden rounded-xl border shadow-sm">
      <div className="border-fd-border bg-fd-card flex h-12 items-center gap-2 border-b px-4">
        <SpoutLogo size={18} />
        <span className="text-fd-foreground text-sm font-semibold tracking-tight">Spout</span>
      </div>

      <div className="divide-fd-border divide-y">
        <div className="text-fd-muted-foreground grid grid-cols-12 items-center gap-3 px-4 py-2 text-xs font-medium">
          <span className="col-span-7 sm:col-span-6">File</span>
          <span className="hidden sm:col-span-2 sm:block">Status</span>
          <span className="col-span-5 sm:col-span-4">Progress</span>
        </div>

        {PREVIEW_ROWS.map((row) => {
          const dotClass =
            row.status === "done"
              ? "bg-emerald-600 dark:bg-emerald-400"
              : row.status === "downloading"
                ? "bg-sky-500 dark:bg-sky-400"
                : "bg-sky-500/45 dark:bg-sky-400/45";
          const statusLabel =
            row.status === "done"
              ? "Done"
              : row.status === "downloading"
                ? "Downloading"
                : "Queued";

          return (
            <div key={row.id} className="grid grid-cols-12 items-center gap-3 px-4 py-3">
              <div className="col-span-7 min-w-0 sm:col-span-6">
                <div className="flex items-center gap-2">
                  <span className="text-fd-foreground truncate text-sm font-medium">
                    {row.name}
                  </span>
                  <span className="border-fd-border bg-fd-muted text-fd-muted-foreground shrink-0 rounded border px-1.5 py-0.5 font-mono text-xs leading-none">
                    {row.format}
                  </span>
                </div>
                <p className="text-fd-muted-foreground mt-0.5 truncate font-mono text-xs">
                  {row.url}
                </p>
              </div>

              <div className="text-fd-foreground hidden items-center gap-1.5 text-xs font-medium sm:col-span-2 sm:flex">
                <span className={cn("size-1.5 shrink-0 rounded-full", dotClass)} />
                <span className="truncate">{statusLabel}</span>
              </div>

              <div className="col-span-5 min-w-0 sm:col-span-4">
                {row.status === "downloading" ? (
                  <div className="flex flex-col gap-1">
                    <div className="flex items-center gap-2">
                      <div className="bg-fd-muted h-1.5 flex-1 overflow-hidden rounded-full">
                        <div
                          className="h-full rounded-full bg-sky-500 dark:bg-sky-400"
                          style={{ width: `${row.progress}%` }}
                        />
                      </div>
                      <span className="text-fd-foreground w-9 text-right font-mono text-xs font-medium tabular-nums">
                        {row.progress}%
                      </span>
                    </div>
                    <span className="text-fd-muted-foreground truncate font-mono text-xs tabular-nums">
                      {row.detail}
                    </span>
                  </div>
                ) : row.status === "done" ? (
                  <div className="text-fd-muted-foreground flex items-center gap-1.5 font-mono text-xs tabular-nums">
                    <CheckIcon />
                    <span>{row.detail}</span>
                  </div>
                ) : (
                  <span className="text-fd-muted-foreground font-mono text-xs tabular-nums">
                    {row.detail}
                  </span>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
