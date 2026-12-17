import type { APIRoute } from 'astro';
import { getSource } from '@/lib/source';

export const prerender = true;

export const GET: APIRoute = async () => {
  const source = await getSource();
  const page = source.getPage([]);
  if (!page) {
    return new Response('Not found\n', {
      status: 404,
      headers: { 'content-type': 'text/plain; charset=utf-8' },
    });
  }
  return new Response(`# ${page.data.title}\n\n${page.data.content ?? ''}\n`, {
    headers: { 'content-type': 'text/markdown; charset=utf-8' },
  });
};
