import { generateOGImage } from 'fumadocs-ui/og';
import { SpoutLogo } from '@/lib/layout.shared';
import { appDescription, appName } from '@/lib/shared';

export const revalidate = false;

export function GET() {
  return generateOGImage({
    title: 'Download SharePoint videos, PDFs, and transcripts',
    description: appDescription,
    site: appName,
    primaryColor: 'rgba(3, 131, 135, 0.28)',
    icon: <SpoutLogo size={32} />,
  });
}
