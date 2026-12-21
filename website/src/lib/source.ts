import { existsSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { localMd } from '@fumadocs/local-md';
import { dynamicLoader } from 'fumadocs-core/source';
import { createElement } from 'react';

import { rewriteLinks } from './remark-links';
import { DOCS_BASE_URL } from './urls';

declare global {
  var __zerodeckDocsInvalidators: Set<() => void> | undefined;
}

const iconPaths: Record<string, string[]> = {
  'book-open': [
    'M2 3h6a4 4 0 0 1 4 4v14a3 3 0 0 0-3-3H2z',
    'M22 3h-6a4 4 0 0 0-4 4v14a3 3 0 0 1 3-3h7z',
  ],
  layers: [
    'm12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z',
    'm22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65',
    'm22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65',
  ],
  'scroll-text': [
    'M15 12h-5',
    'M15 8h-5',
    'M19 17V5a2 2 0 0 0-2-2H4',
    'M8 21h12a2 2 0 0 0 2-2v-1a1 1 0 0 0-1-1H11a1 1 0 0 0-1 1v1a2 2 0 1 1-4 0V5a2 2 0 1 0-4 0v2a1 1 0 0 0 1 1h3',
  ],
};

function resolveIcon(name?: string) {
  if (!name) return undefined;
  const paths = iconPaths[name];
  if (!paths) return undefined;
  return createElement(
    'svg',
    {
      xmlns: 'http://www.w3.org/2000/svg',
      viewBox: '0 0 24 24',
      fill: 'none',
      stroke: 'currentColor',
      strokeWidth: 2,
      strokeLinecap: 'round',
      strokeLinejoin: 'round',
      'aria-hidden': 'true',
    },
    ...paths.map((d) => createElement('path', { key: d, d })),
  );
}

const docs = localMd({
  dir: '.generated/content/docs',
  include: ['**/*.md', '**/meta.json'],
  mdOptions: {
    remarkPlugins: [rewriteLinks],
  },
});

const docsLoader = dynamicLoader(docs.dynamicSource(), {
  baseUrl: DOCS_BASE_URL,
  // Fumadocs normalises page URLs to `/slug-1/slug-2` (no trailing slash) and that is what the
  // sidebar, breadcrumb and pagination links use; GitHub Pages answers those with a 301 to the
  // directory URL. Do not fight the normaliser — `check-dist.mjs` accepts both forms.
  icon: resolveIcon,
});

function isContentFile(name: string): boolean {
  return name.endsWith('.md') || name === 'meta.json';
}

function listContentFiles(directory: string): string[] {
  if (!existsSync(directory)) return [];
  const files: string[] = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const absolute = path.join(directory, entry.name);
    if (entry.isDirectory()) files.push(...listContentFiles(absolute));
    else if (isContentFile(entry.name)) files.push(absolute);
  }
  return files;
}

function invalidateLocalDocs() {
  for (const file of listContentFiles(docs.dir)) {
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
