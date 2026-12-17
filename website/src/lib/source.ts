import { existsSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { localMd } from '@fumadocs/local-md';
import { dynamicLoader } from 'fumadocs-core/source';

import { rewriteLinks } from './remark-links';
import { DOCS_BASE_URL } from './urls';

declare global {
  var __zerodeckDocsInvalidators: Set<() => void> | undefined;
}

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

function listMarkdownFiles(directory: string): string[] {
  if (!existsSync(directory)) return [];
  const files: string[] = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name);
    if (entry.isDirectory()) files.push(...listMarkdownFiles(absolute));
    else if (entry.name.endsWith('.md')) files.push(absolute);
  }
  return files;
}

function invalidateLocalDocs() {
  for (const file of listMarkdownFiles(docs.dir)) {
    docs.invalidateFile(file);
  }
}

const invalidators = globalThis.__zerodeckDocsInvalidators ?? new Set<() => void>();
globalThis.__zerodeckDocsInvalidators = invalidators;
invalidators.add(invalidateLocalDocs);

export function invalidateDocs() {
  for (const invalidate of globalThis.__zerodeckDocsInvalidators ?? []) invalidate();
}

export async function getSource() {
  return docsLoader.get();
}
