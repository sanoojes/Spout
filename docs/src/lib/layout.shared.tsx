import type { BaseLayoutProps } from "fumadocs-ui/layouts/shared";
import { appName, changelogRoute, docsRoute, gitConfig, releasesUrl } from "./shared";

export function SpoutLogo({ size = 20 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 32 32" aria-hidden="true">
      <g transform="translate(-1.769 -.4364)scale(.444226)">
        <circle cx="48" cy="24" r="20" fill="#036c70" />
        <circle cx="56" cy="52" r="18" fill="#1a9ba1" />
        <rect width="44" height="44" x="6" y="22" fill="#038387" rx="10" />
        <path
          fill="none"
          stroke="#fff"
          strokeLinecap="round"
          strokeLinejoin="round"
          strokeWidth="4.5"
          d="M28 32v18m-9-9 9 9 9-9"
        />
        <path fill="none" stroke="#fff" strokeLinecap="round" strokeWidth="4.5" d="M18 57h20" />
      </g>
    </svg>
  );
}

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: (
        <>
          <SpoutLogo size={20} />
          <span>{appName}</span>
        </>
      ),
    },
    githubUrl: `https://github.com/${gitConfig.user}/${gitConfig.repo}`,
  };
}

export function homeOptions(): BaseLayoutProps {
  return {
    ...baseOptions(),
    links: [
      {
        text: "Docs",
        url: docsRoute,
        active: "nested-url",
      },
      {
        text: "Changelog",
        url: changelogRoute,
        active: "nested-url",
      },
      {
        text: "Releases",
        url: releasesUrl,
        external: true,
      },
    ],
  };
}
