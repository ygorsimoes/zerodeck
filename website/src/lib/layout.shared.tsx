import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';

export function baseOptions(): BaseLayoutProps {
  const base = import.meta.env.BASE_URL.replace(/\/$/, '');
  return {
    nav: {
      title: 'ZeroDeck',
      url: `${base}/`,
    },
    links: [
      { text: 'Documentation', url: `${base}/docs/` },
      { text: 'Download', url: `${base}/download/` },
    ],
  };
}
