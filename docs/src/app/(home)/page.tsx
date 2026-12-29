import type { Metadata } from "next";
import { HomePage } from "@/components/home-page";
import {
  appDescription,
  appName,
  appTitle,
  defaultOgImage,
  gitConfig,
  releasesUrl,
  siteUrl,
} from "@/lib/shared";

export const metadata: Metadata = {
  title: {
    absolute: appTitle,
  },
  description: appDescription,
  alternates: {
    canonical: siteUrl,
  },
  openGraph: {
    title: appTitle,
    description: appDescription,
    url: siteUrl,
    type: "website",
    siteName: appName,
    images: [defaultOgImage],
  },
};

const jsonLd = JSON.stringify({
  "@context": "https://schema.org",
  "@type": "SoftwareApplication",
  name: appName,
  alternateName: "Spout SharePoint Downloader",
  applicationCategory: "UtilitiesApplication",
  operatingSystem: "Linux, Windows, macOS",
  softwareVersion: "1.1.0",
  isAccessibleForFree: true,
  description: appDescription,
  url: siteUrl,
  image: defaultOgImage.url,
  downloadUrl: releasesUrl,
  codeRepository: `https://github.com/${gitConfig.user}/${gitConfig.repo}`,
  license: "https://www.gnu.org/licenses/gpl-3.0.html",
  author: {
    "@type": "Person",
    name: gitConfig.user,
    url: `https://github.com/${gitConfig.user}`,
  },
  featureList: [
    "Download SharePoint, OneDrive, and Microsoft Stream videos",
    "Local Chromium SSO and MFA authentication",
    "Native HTTP/2 DASH, yt-dlp, and FFmpeg download engines",
    "Transcript (.vtt, .srt, .txt, .json) and PDF document downloads",
    "Batch URL, JSON, and folder imports with queue management",
    "Adaptive SharePoint rate-limit handling and in-app updates",
  ],
  offers: {
    "@type": "Offer",
    price: "0",
    priceCurrency: "USD",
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
