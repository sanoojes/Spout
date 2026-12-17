import type { Metadata } from 'next';
import Script from 'next/script';
import { Provider } from '@/components/provider';
import { appDescription, appName, defaultOgImage, siteUrl } from '@/lib/shared';
import './global.css';

const cfBeacon = JSON.stringify({ token: '0019c35a411d42949a68e261a2b138cc' });

export const metadata: Metadata = {
  metadataBase: new URL(siteUrl),
  applicationName: appName,
  title: {
    template: `%s | ${appName}`,
    default: appName,
  },
  description: appDescription,
  keywords: [
    'Spout',
    'SharePoint downloader',
    'Microsoft Stream downloader',
    'OneDrive downloader',
    'SharePoint PDF downloader',
    'SharePoint transcripts',
  ],
  openGraph: {
    type: 'website',
    siteName: appName,
    locale: 'en_US',
    title: appName,
    description: appDescription,
    images: [defaultOgImage],
  },
  twitter: {
    card: 'summary_large_image',
    title: appName,
    description: appDescription,
    images: [defaultOgImage],
  },
};

export default function Layout({ children }: LayoutProps<'/'>) {
  return (
    <html lang="en" suppressHydrationWarning>
      <body className="flex min-h-screen flex-col">
        <Provider>{children}</Provider>
        <Script
          type="module"
          src="https://static.cloudflareinsights.com/beacon.min.js"
          data-cf-beacon={cfBeacon}
          strategy="afterInteractive"
        />
      </body>
    </html>
  );
}
