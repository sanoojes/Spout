import type { Metadata } from 'next';
import { HomePage } from '@/components/home-page';
import { appDescription, appName, releasesUrl, siteUrl } from '@/lib/shared';

export const metadata: Metadata = {
  title: {
    absolute: appName,
  },
  description: appDescription,
  alternates: {
    canonical: '/',
  },
  openGraph: {
    title: appName,
    description: appDescription,
    url: '/',
    type: 'website',
    siteName: appName,
    images: [{ url: '/og/image.png', width: 1200, height: 630, alt: appName }],
  },
  twitter: {
    card: 'summary_large_image',
    title: appName,
    description: appDescription,
    images: ['/og/image.png'],
  },
};

const jsonLd = JSON.stringify({
  '@context': 'https://schema.org',
  '@type': 'SoftwareApplication',
  name: appName,
  applicationCategory: 'UtilitiesApplication',
  operatingSystem: 'Linux, Windows, macOS',
  description: appDescription,
  url: siteUrl,
  downloadUrl: releasesUrl,
  license: 'https://www.gnu.org/licenses/gpl-3.0.html',
  offers: {
    '@type': 'Offer',
    price: '0',
    priceCurrency: 'USD',
  },
});

export default function Page() {
  return (
    <>
      <script type="application/ld+json">{jsonLd}</script>
      <HomePage />
    </>
  );
}
