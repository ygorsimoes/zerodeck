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
    '> for any released version. **Pre-release — no ZeroDeck version has been published yet.**',
    '> Build from `main` with `git clone https://github.com/ygorsimoes/zerodeck.git && cd zerodeck',
    '> && ./scripts/dev-run.sh`. Official artifacts and release notes do not exist yet.',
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
