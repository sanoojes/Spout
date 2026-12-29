import { createGetUrl } from "fumadocs-core/source";

export const appName = "Spout";
export const appTitle = "Spout — SharePoint & Microsoft Stream Video Downloader";
export const appDescription =
  "Free open-source desktop SharePoint downloader for Linux, Windows, and macOS. Download SharePoint, OneDrive, and Microsoft Stream videos, audio, transcripts, and PDFs with local Chromium sign-in and MFA.";
export const siteUrl = (process.env.NEXT_PUBLIC_SITE_URL || "https://spout.sanooj.uk").replace(
  /\/+$/,
  "",
);
export const docsRoute = "/docs";
export const changelogRoute = "/changelog";
const docsImageRoute = "/og/docs";

export const gitConfig = {
  user: "sanoojes",
  repo: "Spout",
  branch: "main",
};

export const releasesUrl = `https://github.com/${gitConfig.user}/${gitConfig.repo}/releases/latest`;

export const docLinks = [
  {
    title: "Getting Started",
    description: "GitHub Releases, packages, and runtime tools",
    href: "/docs/getting-started",
  },
  {
    title: "Adding Downloads",
    description: "URLs, JSON batches, and folder imports",
    href: "/docs/adding-downloads",
  },
  {
    title: "Authentication & Access",
    description: "Sign-in, MFA, sessions, and denied links",
    href: "/docs/authentication-and-access",
  },
  {
    title: "Settings Reference",
    description: "Downloads, SharePoint, Engine, and tray",
    href: "/docs/settings-reference",
  },
] as const;

const getImageUrl = createGetUrl(docsImageRoute);

export function getPageImageUrl(page: { slugs: string[]; locale?: string }) {
  const segments = [...page.slugs, "image.png"];

  return { segments, url: getImageUrl(segments, page.locale) };
}

export function createOgImage(path: string, alt: string, width = 1200, height = 630) {
  const normalizedPath = path.startsWith("/") ? path : `/${path}`;

  return {
    url: `${siteUrl}${normalizedPath}`,
    width,
    height,
    alt,
  };
}

export const defaultOgImage = createOgImage(
  "/og/image.png",
  `${appName} — ${appDescription}`,
  1600,
  840,
);
