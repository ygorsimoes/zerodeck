import type { APIRoute } from 'astro';
import { getSource } from '@/lib/source';

export const GET: APIRoute = async () => {
  const source = await getSource();
  const lines = [
    '# ZeroDeck documentation',
    '',
    'This is the development documentation built from the main branch.',
    'Official release documentation: https://github.com/ygorsimoes/zerodeck/tree/main/docs',
    '',
    ...source.getPages().map((page) => `- [${page.data.title}](${page.url}.md)`),
  ];
  return new Response(`${lines.join('\n')}\n`, {
    headers: { 'content-type': 'text/plain; charset=utf-8' },
  });
};
