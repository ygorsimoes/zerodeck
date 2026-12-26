import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';
import { BASE_PATH, DOCS_BASE_URL } from './urls';

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: 'ZeroDeck',
      url: `${BASE_PATH}/`,
    },
    links: [
      { text: 'Documentation', url: `${DOCS_BASE_URL}/`, on: 'menu' },
      { text: 'Download', url: `${BASE_PATH}/download/`, on: 'menu' },
      { text: 'Changelog', url: `${BASE_PATH}/changelog/`, on: 'menu' },
      {
        text: 'GitHub',
        url: 'https://github.com/ygorsimoes/zerodeck',
        external: true,
        on: 'menu',
      },
    ],
  };
}
