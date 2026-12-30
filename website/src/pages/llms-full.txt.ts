import type { APIRoute } from 'astro';
import { BUILD_FROM_MAIN_COMMAND } from '@/lib/install';
import { revision } from '@/lib/revision';
import { getSource } from '@/lib/source';

const buildFromMainOneLiner = BUILD_FROM_MAIN_COMMAND.replaceAll('\n', ' && ');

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
    '> for any released version. **Pre-release — No Blood-era ZeroDeck release has been published yet;',
    '> legacy pre-Blood `v0.1.x` builds are historical only.** There are no Blood-era official',
    `> artifacts or release notes yet. Build from \`main\` with \`${buildFromMainOneLiner}\`.`,
    '',
    `Revision: \`${revision}\``,
  ];
  return new Response(`${[...header, '', documents.join('\n\n---\n\n')].join('\n')}\n`, {
    headers: { 'content-type': 'text/markdown; charset=utf-8' },
  });
};
