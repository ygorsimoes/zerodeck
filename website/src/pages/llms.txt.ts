import type { APIRoute } from 'astro';
import { revision } from '@/lib/revision';
import { getSource } from '@/lib/source';
import { markdownRoute } from '@/lib/urls';

export const GET: APIRoute = async () => {
  const source = await getSource();
  const pages = [...source.getPages()].sort((a, b) => a.url.localeCompare(b.url));
  const lines = [
    '# ZeroDeck documentation',
    '',
    '> **Development documentation from the `main` branch.** This is not the official documentation',
    '> for any released version. Official artifacts and release notes are at',
    '> https://github.com/ygorsimoes/zerodeck/releases.',
    '',
    `Revision: \`${revision}\``,
    '',
    ...pages.map((page) => {
      const slug = page.slugs.join('/');
      return `- [${page.data.title}](${markdownRoute(slug)})`;
    }),
  ];
  return new Response(`${lines.join('\n')}\n`, {
    headers: { 'content-type': 'text/plain; charset=utf-8' },
  });
};
