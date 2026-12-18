import { cn } from "cn";
import { ImageResponse } from "next/og";
import { SpoutLogo } from "@/lib/layout.shared";
import { ogImageOptions } from "@/lib/og";
import { appName } from "@/lib/shared";

export const revalidate = false;

const WIDTH = 1600;
const HEIGHT = 840;
const GRID_STEP = 64;
const GRID_OFFSET_X = (WIDTH % GRID_STEP) / 2;
const GRID_OFFSET_Y = (HEIGHT % GRID_STEP) / 2;

const VERTICAL_LINES = Array.from(
  { length: Math.floor(WIDTH / GRID_STEP) + 1 },
  (_, index) => GRID_OFFSET_X + index * GRID_STEP,
);
const HORIZONTAL_LINES = Array.from(
  { length: Math.floor(HEIGHT / GRID_STEP) + 1 },
  (_, index) => GRID_OFFSET_Y + index * GRID_STEP,
);

const queueRows = [
  {
    name: "CS240 Lecture 09",
    format: "MP4",
    state: "active" as const,
    progress: 68,
  },
  {
    name: "Week 04 Reading",
    format: "PDF",
    state: "queued" as const,
  },
  {
    name: "Lab 02 Recording",
    format: "MP4",
    state: "done" as const,
  },
];

function renderRowStatus(row: (typeof queueRows)[number]) {
  if (row.state === "active") {
    return (
      <div tw="flex flex-row items-center">
        <div tw="flex w-44 h-2 mr-4 rounded-full bg-[#242829] overflow-hidden">
          <div
            tw="flex h-full rounded-full"
            style={{
              width: `${row.progress}%`,
              backgroundImage: "linear-gradient(90deg, #038387 0%, #2bb6bc 100%)",
            }}
          />
        </div>
        <span tw="text-base text-zinc-200" style={{ fontFamily: "Geist Mono" }}>
          {row.progress}%
        </span>
      </div>
    );
  }

  if (row.state === "queued") {
    return (
      <div tw="flex flex-row items-center px-3.5 py-1.5 rounded-full bg-[#181c1d] border border-[#25292a]">
        <div tw="flex w-2 h-2 mr-2 rounded-full bg-[#185c5f]" />
        <span tw="text-sm text-[#a1a1a6]" style={{ fontFamily: "Geist Mono" }}>
          Queued
        </span>
      </div>
    );
  }

  return (
    <div tw="flex flex-row items-center px-3.5 py-1.5 rounded-full bg-[#13221e] border border-[#1b3d32]">
      <svg
        width="16"
        height="16"
        viewBox="0 0 16 16"
        fill="none"
        stroke="#34d399"
        strokeWidth="1.9"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        <path d="M3.5 8.5 6.5 11.5 12.5 5" />
      </svg>
      <span tw="ml-2 text-base font-medium text-emerald-400">Done</span>
    </div>
  );
}

export function GET() {
  return new ImageResponse(
    <div
      tw="relative flex flex-row items-center justify-between w-full h-full bg-[#090b0b] text-[#ededed] p-20 px-32"
      style={{
        fontFamily: "Geist",
        backgroundImage:
          "radial-gradient(circle at 86% 16%, rgba(43, 182, 188, 0.24) 0%, rgba(3, 131, 135, 0.09) 36%, rgba(9, 11, 11, 0) 68%)",
      }}
    >
      <div tw="absolute inset-0 flex">
        <svg width={WIDTH} height={HEIGHT} viewBox={`0 0 ${WIDTH} ${HEIGHT}`}>
          {VERTICAL_LINES.map((x) => (
            <line
              key={`v-${x}`}
              x1={x}
              y1={0}
              x2={x}
              y2={HEIGHT}
              stroke="rgba(237, 237, 237, 0.032)"
              strokeWidth="1"
            />
          ))}
          {HORIZONTAL_LINES.map((y) => (
            <line
              key={`h-${y}`}
              x1={0}
              y1={y}
              x2={WIDTH}
              y2={y}
              stroke="rgba(237, 237, 237, 0.032)"
              strokeWidth="1"
            />
          ))}
        </svg>
      </div>

      <div
        tw="absolute right-28 top-36 w-96 h-96 rounded-full"
        style={{
          backgroundImage:
            "radial-gradient(circle, rgba(43, 182, 188, 0.14) 0%, rgba(3, 131, 135, 0.04) 45%, rgba(9, 11, 11, 0) 72%)",
        }}
      />

      <div tw="relative flex flex-col justify-center flex-1 mr-16">
        <div tw="flex">
          <SpoutLogo size={144} />
        </div>

        <div tw="flex mt-8 text-8xl font-bold leading-none tracking-tight text-[#ededed]">
          {appName}
        </div>

        <div tw="flex mt-5 text-2xl font-normal leading-normal text-[#a1a1a6]">
          SharePoint, OneDrive, and Microsoft Stream downloader.
        </div>
      </div>

      <div
        tw="relative flex flex-col w-full max-w-3xl bg-[#101314] border border-[#222526] rounded-2xl overflow-hidden"
        style={{ boxShadow: "0 28px 84px rgba(0, 0, 0, 0.65)" }}
      >
        <div tw="flex flex-row items-center px-7 py-5 bg-[#16191a] border-b border-[#222526]">
          <div tw="flex w-2 h-2 mr-2.5 rounded-full bg-[#2bb6bc]" />
          <span tw="text-lg font-medium text-[#ededed]">Queue</span>
        </div>

        <div tw="flex flex-col">
          {queueRows.map((row, index) => (
            <div
              key={row.name}
              tw={cn(
                "flex flex-row items-center justify-between p-7",
                index > 0 && "border-t border-[#1f2223]",
              )}
            >
              <div tw="flex flex-row items-center">
                <span tw="mr-3.5 text-xl font-medium text-[#ededed]">{row.name}</span>
                <span
                  tw={cn(
                    "text-xs px-2.5 py-1 rounded-lg border",
                    row.state === "queued"
                      ? "text-[#a1a1a6] bg-[#1b1f20] border-[#2b2e2f]"
                      : "text-[#7dd3d8] bg-[#132325] border-[#173a3d]",
                  )}
                  style={{ fontFamily: "Geist Mono" }}
                >
                  {row.format}
                </span>
              </div>

              {renderRowStatus(row)}
            </div>
          ))}
        </div>
      </div>
    </div>,
    {
      ...ogImageOptions,
      width: WIDTH,
      height: HEIGHT,
    },
  );
}
