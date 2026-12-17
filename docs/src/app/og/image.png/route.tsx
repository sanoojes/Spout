import { ImageResponse } from 'next/og';
import { SpoutLogo } from '@/lib/layout.shared';
import { ogImageOptions, ogImageStyle } from '@/lib/og';
import { appName } from '@/lib/shared';

export const revalidate = false;

export function GET() {
  return new ImageResponse(
    <div
      style={{
        display: 'flex',
        flexDirection: 'column',
        justifyContent: 'space-between',
        width: '100%',
        height: '100%',
        ...ogImageStyle,
        backgroundImage:
          'radial-gradient(circle at 88% 14%, rgba(43, 182, 188, 0.2) 0%, rgba(3, 131, 135, 0.06) 36%, rgba(9, 11, 11, 0) 66%)',
        padding: '72px 80px',
      }}
    >
      <div style={{ display: 'flex' }}>
        <SpoutLogo size={96} />
      </div>

      <div
        style={{
          display: 'flex',
          flexDirection: 'column',
          gap: '14px',
          maxWidth: '780px',
        }}
      >
        <div
          style={{
            display: 'flex',
            fontSize: '72px',
            fontWeight: 700,
            lineHeight: 1.02,
            letterSpacing: '-0.03em',
            color: '#ededed',
          }}
        >
          {appName}
        </div>

        <div
          style={{
            display: 'flex',
            fontSize: '26px',
            fontWeight: 400,
            lineHeight: 1.4,
            color: '#a1a1a6',
          }}
        >
          SharePoint, OneDrive, and Microsoft Stream downloader.
        </div>
      </div>
    </div>,
    ogImageOptions,
  );
}
