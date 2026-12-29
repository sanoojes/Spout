import type { Metadata } from "next";
import Script from "next/script";
import { Provider } from "@/components/provider";
import { appDescription, appName, appTitle, defaultOgImage, siteUrl } from "@/lib/shared";
import "./global.css";

const cfBeacon = JSON.stringify({ token: "0019c35a411d42949a68e261a2b138cc" });

export const metadata: Metadata = {
  metadataBase: new URL(siteUrl),
  applicationName: appName,
  title: {
    template: `%s | ${appName}`,
    default: appTitle,
  },
  description: appDescription,
  keywords: [
    "Spout",
    "SharePoint downloader",
    "SharePoint video downloader",
    "download SharePoint video",
    "Microsoft Stream downloader",
    "Microsoft Stream video downloader",
    "OneDrive downloader",
    "OneDrive video downloader",
    "SharePoint PDF downloader",
    "SharePoint transcript downloader",
    "SharePoint transcripts",
    "open source SharePoint downloader",
  ],
  authors: [{ name: "sanoojes", url: "https://github.com/sanoojes" }],
  creator: "sanoojes",
  robots: {
    index: true,
    follow: true,
    googleBot: {
      index: true,
      follow: true,
      "max-image-preview": "large",
      "max-snippet": -1,
    },
  },
  openGraph: {
    type: "website",
    url: siteUrl,
    siteName: appName,
    locale: "en_US",
    title: appTitle,
    description: appDescription,
    images: [defaultOgImage],
  },
  twitter: {
    card: "summary_large_image",
    title: appTitle,
    description: appDescription,
    images: [defaultOgImage],
  },
};

export default function Layout({ children }: LayoutProps<"/">) {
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
