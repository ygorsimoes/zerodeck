import type { APIRoute } from 'astro';
import { revision } from '@/lib/revision';
import { getSource } from '@/lib/source';

export const GET: APIRoute = async () => {
  const source = await getSource();
  const pages = [...source.getPages()].sort((a, b) => a.url.localeCompare(b.url));
  const documents = await Promise.all(
    pages.map(async (page) => {
      const content = page.data.content ?? '';
      return `# ${page.data.title}\n\nURL: ${page.url}\n\n${content}`;
    }),
  );
  const header = [
    '# ZeroDeck documentation (full)',
    '',
    '> **Development documentation from the `main` branch.** This is not the official documentation',
    '> for any released version. **Pre-release — no ZeroDeck version has been published yet.**',
    '> Build from `main` with `git clone https://github.com/ygorsimoes/zerodeck.git && cd zerodeck',
    '> && ./scripts/dev-run.sh`. Official artifacts and release notes do not exist yet.',
    '',
    `Revision: \`${revision}\``,
  ];
  return new Response(`${[...header, '', documents.join('\n\n---\n\n')].join('\n')}\n`, {
    headers: { 'content-type': 'text/markdown; charset=utf-8' },
  });
};
