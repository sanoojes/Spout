'use client';
import SearchDialog from '@/components/search';
import { RootProvider } from 'fumadocs-ui/provider/next';
import { type ReactNode } from 'react';

const SCRIPT_TAG_WARNING = 'Encountered a script tag while rendering React component.';

// next-themes@0.4.6 renders an inline <script> inside its client provider to prevent theme FOUC,
// which triggers a false-positive React 19 dev console error during client renders/HMR.
if (typeof window !== 'undefined' && process.env.NODE_ENV === 'development') {
  const globalConsole = console as typeof console & { __spoutPatchedScriptWarn?: boolean };
  if (!globalConsole.__spoutPatchedScriptWarn) {
    globalConsole.__spoutPatchedScriptWarn = true;
    const originalError = console.error;
    console.error = (...args: unknown[]) => {
      if (typeof args[0] === 'string' && args[0].includes(SCRIPT_TAG_WARNING)) {
        return;
      }
      originalError.apply(console, args);
    };
  }
}

export function Provider({ children }: { children: ReactNode }) {
  return <RootProvider search={{ SearchDialog }}>{children}</RootProvider>;
}
