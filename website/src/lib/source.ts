import { localMd } from '@fumadocs/local-md';
import { watchWithVite } from '@fumadocs/local-md/dev/vite';
import { dynamicLoader } from 'fumadocs-core/source';

import { rewriteLinks } from './remark-links';

const docs = localMd({
  dir: '.generated/content/docs',
  include: ['**/*.md'],
  mdOptions: {
    remarkPlugins: [rewriteLinks],
  },
});

if (import.meta.env.DEV) {
  watchWithVite(docs);
}

const docsLoader = dynamicLoader(docs.dynamicSource(), {
  baseUrl: '/docs',
});

export async function getSource() {
  return docsLoader.get();
}
