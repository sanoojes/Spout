import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { ImageResponse } from 'next/og';
import { SpoutLogo } from '@/lib/layout.shared';
import { appName, siteUrl } from '@/lib/shared';

const [sansRegular, sansMedium, sansBold, monoRegular] = await Promise.all([
  readFile(join(process.cwd(), 'node_modules/@fontsource/geist/files/geist-latin-400-normal.woff')),
  readFile(join(process.cwd(), 'node_modules/@fontsource/geist/files/geist-latin-500-normal.woff')),
  readFile(join(process.cwd(), 'node_modules/@fontsource/geist/files/geist-latin-700-normal.woff')),
  readFile(
    join(
      process.cwd(),
      'node_modules/@fontsource/geist-mono/files/geist-mono-latin-400-normal.woff',
    ),
  ),
]);

const siteHost = new URL(siteUrl).host;

export const ogImageStyle = {
  backgroundColor: '#090b0b',
  backgroundImage:
    'radial-gradient(circle at 92% 8%, rgba(43, 182, 188, 0.16) 0%, rgba(3, 131, 135, 0.05) 38%, rgba(9, 11, 11, 0) 68%)',
  color: '#ededed',
  fontFamily: 'Geist',
} as const;

export const ogImageOptions = {
  width: 1200,
  height: 630,
  fonts: [
    {
      name: 'Geist',
      data: sansRegular,
      weight: 400 as const,
      style: 'normal' as const,
    },
    {
      name: 'Geist',
      data: sansMedium,
      weight: 500 as const,
      style: 'normal' as const,
    },
    {
      name: 'Geist',
      data: sansBold,
      weight: 700 as const,
      style: 'normal' as const,
    },
    {
      name: 'Geist Mono',
      data: monoRegular,
      weight: 400 as const,
      style: 'normal' as const,
    },
  ],
};

export interface SpoutOGOptions {
  title: string;
  description?: string;
  path?: string;
}

function clampText(text: string, maxLength: number): string {
  const normalized = text.trim().replace(/\s+/g, ' ');
  if (normalized.length <= maxLength) return normalized;
  return `${normalized.slice(0, maxLength - 1).trimEnd()}…`;
}

function getTitleFontSize(length: number): number {
  if (length <= 24) return 52;
  if (length <= 44) return 44;
  return 40;
}

export function generateSpoutOGImage({
  title,
  description,
  path = '',
}: SpoutOGOptions): ImageResponse {
  const safeTitle = clampText(title, 96);
  const safeDescription = description ? clampText(description, 150) : undefined;
  const titleFontSize = getTitleFontSize(safeTitle.length);
  const displayUrl = `${siteHost}${path === '/' ? '' : path}`;

  return new ImageResponse(
    <div
      style={{
        display: 'flex',
        flexDirection: 'column',
        justifyContent: 'space-between',
        width: '100%',
        height: '100%',
        ...ogImageStyle,
        padding: '56px 64px',
      }}
    >
      <div
        style={{
          display: 'flex',
          flexDirection: 'row',
          alignItems: 'center',
          gap: '16px',
        }}
      >
        <SpoutLogo size={52} />
        <span
          style={{
            fontSize: '32px',
            fontWeight: 550,
            color: '#ededed',
          }}
        >
          {appName}
        </span>
      </div>

      <div
        style={{
          display: 'flex',
          flexDirection: 'column',
          justifyContent: 'center',
          maxWidth: '960px',
        }}
      >
        <div
          style={{
            display: 'flex',
            fontSize: `${titleFontSize}px`,
            fontWeight: 500,
            lineHeight: 1.15,
            letterSpacing: '-0.02em',
            color: '#ededed',
          }}
        >
          {safeTitle}
        </div>

        {safeDescription ? (
          <div
            style={{
              display: 'flex',
              marginTop: '20px',
              fontSize: '24px',
              lineHeight: 1.45,
              color: '#a1a1a6',
              maxWidth: '880px',
            }}
          >
            {safeDescription}
          </div>
        ) : null}
      </div>

      <div
        style={{
          display: 'flex',
          flexDirection: 'row',
          alignItems: 'center',
          width: '100%',
          paddingTop: '20px',
          borderTop: '1px solid rgba(237, 237, 237, 0.08)',
          fontFamily: 'Geist Mono',
          fontSize: '16px',
          color: '#85858b',
        }}
      >
        <span>{displayUrl}</span>
      </div>
    </div>,
    ogImageOptions,
  );
}
