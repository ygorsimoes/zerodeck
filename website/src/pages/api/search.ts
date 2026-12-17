import type { APIRoute } from 'astro';
import { createFromSource } from 'fumadocs-core/search/server';
import { getSource } from '@/lib/source';

export const GET: APIRoute = async () => {
  const source = await getSource();
  const server = createFromSource(source, { language: 'english' });
  return server.staticGET();
};
