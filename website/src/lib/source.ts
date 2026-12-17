import { localMd } from '@fumadocs/local-md';
import { dynamicLoader } from 'fumadocs-core/source';

import { rewriteLinks } from './remark-links';
import { DOCS_BASE_URL } from './urls';

const docs = localMd({
  dir: '.generated/content/docs',
  include: ['**/*.md'],
  mdOptions: {
    remarkPlugins: [rewriteLinks],
  },
});

const docsLoader = dynamicLoader(docs.dynamicSource(), {
  baseUrl: DOCS_BASE_URL,
});

export async function getSource() {
  if (import.meta.env.DEV) {
    (docs as unknown as { invalidateAll: () => void }).invalidateAll();
  }
  return docsLoader.get();
}
