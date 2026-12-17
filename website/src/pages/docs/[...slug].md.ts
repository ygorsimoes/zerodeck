import type { APIRoute, GetStaticPaths } from 'astro';
import { getSource } from '@/lib/source';

export const prerender = true;

export const getStaticPaths = (async () => {
  const source = await getSource();
  return source
    .getPages()
    .filter((page) => page.slugs.length > 0)
    .map((page) => ({
      params: { slug: decodeURI(page.slugs.join('/')) },
      props: { page },
    }));
}) satisfies GetStaticPaths;

export const GET: APIRoute = ({ props }) => {
  const page = (props as { page: { data: { title: string; content?: string } } }).page;
  return new Response(`# ${page.data.title}\n\n${page.data.content ?? ''}\n`, {
    headers: { 'content-type': 'text/markdown; charset=utf-8' },
  });
};
