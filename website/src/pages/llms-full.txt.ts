import type { APIRoute } from 'astro';
import { getSource } from '@/lib/source';

export const GET: APIRoute = async () => {
  const source = await getSource();
  const pages = await Promise.all(
    source.getPages().map(async (page) => {
      const content = page.data.content ?? '';
      return `# ${page.data.title}\n\nURL: ${page.url}\n\n${content}`;
    }),
  );
  return new Response(`${pages.join('\n\n---\n\n')}\n`, {
    headers: { 'content-type': 'text/markdown; charset=utf-8' },
  });
};
