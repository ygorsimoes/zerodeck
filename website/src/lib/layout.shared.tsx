import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';
import { BASE_PATH, DOCS_BASE_URL } from './urls';

function NavTitle() {
  return (
    <span className="inline-flex items-center gap-2 font-bold tracking-[0.06em] uppercase">
      <svg
        viewBox="0 0 28 36"
        width="14"
        height="18"
        fill="none"
        aria-hidden="true"
        className="shrink-0"
      >
        <path
          d="M14 1.5C14 1.5 2.5 15.2 2.5 23.2C2.5 29.7 7.65 34.5 14 34.5C20.35 34.5 25.5 29.7 25.5 23.2C25.5 15.2 14 1.5 14 1.5Z"
          fill="var(--zd-accent)"
        />
      </svg>
      <span>ZeroDeck</span>
    </span>
  );
}

export function baseOptions(): BaseLayoutProps {
  return {
    nav: {
      title: <NavTitle />,
      url: `${BASE_PATH}/`,
    },
    links: [
      { text: 'Documentation', url: `${DOCS_BASE_URL}/`, on: 'menu' },
      { text: 'Download', url: `${BASE_PATH}/download/`, on: 'menu' },
      {
        text: 'GitHub',
        url: 'https://github.com/ygorsimoes/zerodeck',
        external: true,
        on: 'menu',
      },
    ],
  };
}
