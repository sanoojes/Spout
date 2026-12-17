import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { cn } from "cn";
import { ImageResponse } from "next/og";
import { SpoutLogo } from "@/lib/layout.shared";
import { appName, siteUrl } from "@/lib/shared";

const [sansRegular, sansMedium, sansBold, monoRegular] = await Promise.all([
  readFile(join(process.cwd(), "node_modules/@fontsource/geist/files/geist-latin-400-normal.woff")),
  readFile(join(process.cwd(), "node_modules/@fontsource/geist/files/geist-latin-500-normal.woff")),
  readFile(join(process.cwd(), "node_modules/@fontsource/geist/files/geist-latin-700-normal.woff")),
  readFile(
    join(
      process.cwd(),
      "node_modules/@fontsource/geist-mono/files/geist-mono-latin-400-normal.woff",
    ),
  ),
]);

const siteHost = new URL(siteUrl).host;

export const ogImageOptions = {
  width: 1200,
  height: 630,
  fonts: [
    {
      name: "Geist",
      data: sansRegular,
      weight: 400 as const,
      style: "normal" as const,
    },
    {
      name: "Geist",
      data: sansMedium,
      weight: 500 as const,
      style: "normal" as const,
    },
    {
      name: "Geist",
      data: sansBold,
      weight: 700 as const,
      style: "normal" as const,
    },
    {
      name: "Geist Mono",
      data: monoRegular,
      weight: 400 as const,
      style: "normal" as const,
    },
  ],
};

export interface SpoutOGOptions {
  title: string;
  description?: string;
  path?: string;
}

function clampText(text: string, maxLength: number): string {
  const normalized = text.trim().replace(/\s+/g, " ");
  if (normalized.length <= maxLength) return normalized;
  return `${normalized.slice(0, maxLength - 1).trimEnd()}…`;
}

function getTitleSizeClass(length: number): string {
  if (length <= 24) return "text-5xl";
  if (length <= 44) return "text-4xl";
  return "text-3xl";
}

export function generateSpoutOGImage({
  title,
  description,
  path = "",
}: SpoutOGOptions): ImageResponse {
  const safeTitle = clampText(title, 96);
  const safeDescription = description ? clampText(description, 150) : undefined;
  const titleSizeClass = getTitleSizeClass(safeTitle.length);
  const displayUrl = `${siteHost}${path === "/" ? "" : path}`;

  return new ImageResponse(
    <div
      tw="flex flex-col justify-between w-full h-full bg-[#090b0b] text-[#ededed] px-16 py-14"
      style={{
        fontFamily: "Geist",
        backgroundImage:
          "radial-gradient(circle at 92% 8%, rgba(43, 182, 188, 0.16) 0%, rgba(3, 131, 135, 0.05) 38%, rgba(9, 11, 11, 0) 68%)",
      }}
    >
      <div tw="flex flex-row items-center">
        <div tw="flex mr-4">
          <SpoutLogo size={52} />
        </div>
        <span tw="text-3xl font-medium text-[#ededed]">{appName}</span>
      </div>

      <div tw="flex flex-col justify-center max-w-5xl">
        <div
          tw={cn("flex font-medium leading-tight tracking-tight text-[#ededed]", titleSizeClass)}
        >
          {safeTitle}
        </div>

        {safeDescription ? (
          <div tw="flex mt-5 text-2xl leading-relaxed text-[#a1a1a6] max-w-4xl">
            {safeDescription}
          </div>
        ) : null}
      </div>

      <div
        tw="flex flex-row items-center w-full pt-5 border-t border-[#1b1d1d] text-base text-[#85858b]"
        style={{ fontFamily: "Geist Mono" }}
      >
        <span>{displayUrl}</span>
      </div>
    </div>,
    ogImageOptions,
  );
}
