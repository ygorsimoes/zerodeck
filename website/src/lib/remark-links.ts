import { existsSync, readFileSync, type Stats, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { BASE_PATH, docsRoute } from './urls.ts';

const GITHUB_BASE = 'https://github.com/ygorsimoes/zerodeck';
const GENERATED_MARKER = '/.generated/content/docs/';

export interface DocsManifestEntry {
  generated: string;
  slug: string;
}

export type DocsManifest = Record<string, DocsManifestEntry>;

export interface ResolveLinkOptions {
  manifest: DocsManifest;
  repoRoot: string;
  basePath?: string;
}

export interface RewriteLinksOptions {
  manifest?: DocsManifest;
  repoRoot?: string;
  basePath?: string;
  sourcePath?: string;
}

interface MarkdownNode {
  type?: string;
  url?: string;
  value?: string;
  children?: MarkdownNode[];
}

interface ManifestContext {
  manifest: DocsManifest;
  repoRoot: string;
}

const websiteRootCandidates = [
  path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..'),
  process.cwd(),
  path.resolve(process.cwd(), 'website'),
];

export function loadManifestContext(): ManifestContext {
  for (const websiteRoot of websiteRootCandidates) {
    const manifestPath = path.join(websiteRoot, '.generated/docs-manifest.json');
    if (!existsSync(manifestPath)) continue;
    const manifest = JSON.parse(readFileSync(manifestPath, 'utf8')) as DocsManifest;
    return { manifest, repoRoot: path.resolve(websiteRoot, '..') };
  }
  throw new Error(
    'Documentation manifest not found. Run `node scripts/sync-docs.mjs` before building the site.',
  );
}

function sourcePathForGenerated(relativeFile: string, manifest: DocsManifest): string {
  for (const [source, entry] of Object.entries(manifest)) {
    if (entry.generated === relativeFile) return source;
  }
  throw new Error(
    `No canonical source is mapped to generated documentation file "${relativeFile}"`,
  );
}

function splitUrl(rawUrl: string): { pathname: string; query: string; anchor: string } {
  const hashIndex = rawUrl.indexOf('#');
  const anchor = hashIndex >= 0 ? rawUrl.slice(hashIndex) : '';
  const beforeHash = hashIndex >= 0 ? rawUrl.slice(0, hashIndex) : rawUrl;
  const queryIndex = beforeHash.indexOf('?');
  const query = queryIndex >= 0 ? beforeHash.slice(queryIndex) : '';
  const pathname = queryIndex >= 0 ? beforeHash.slice(0, queryIndex) : beforeHash;
  return { pathname, query, anchor };
}

function isNonRelativeUrl(value: string): boolean {
  return /^(?:[a-z][a-z0-9+.-]*:|\/\/|\/|#)/i.test(value);
}

export function resolveRelativeLink(
  rawUrl: string,
  sourcePath: string,
  options: ResolveLinkOptions,
): string {
  if (!rawUrl || isNonRelativeUrl(rawUrl) || rawUrl.startsWith('?')) return rawUrl;

  const { pathname, query, anchor } = splitUrl(rawUrl);
  if (!pathname) return rawUrl;

  const sourceDir = path.posix.dirname(sourcePath);
  const resolved = path.posix.normalize(
    path.posix.join(sourceDir === '.' ? '' : sourceDir, pathname),
  );
  if (resolved === '..' || resolved.startsWith('../') || path.posix.isAbsolute(resolved)) {
    throw new Error(`Relative link "${rawUrl}" from "${sourcePath}" escapes the repository root`);
  }
  const repoPath = resolved.replace(/^\.\//, '');
  const base = options.basePath ?? BASE_PATH;

  const published = options.manifest[repoPath];
  if (published) {
    return `${docsRoute(published.slug, base)}${query}${anchor}`;
  }

  const absolute = path.join(options.repoRoot, repoPath);
  let target: Stats | undefined;
  try {
    target = statSync(absolute);
  } catch {
    target = undefined;
  }

  if (!target) {
    const kind = repoPath.endsWith('.md') ? 'markdown' : 'internal';
    throw new Error(
      `Unknown ${kind} link "${rawUrl}" referenced from "${sourcePath}" (resolved to "${repoPath}")`,
    );
  }

  if (repoPath === 'docs/assets' || repoPath.startsWith('docs/assets/')) {
    const assetPath = repoPath.slice('docs/assets'.length).replace(/^\/+/, '');
    if (!assetPath || target.isDirectory()) {
      throw new Error(`Unsupported documentation asset link "${rawUrl}" in "${sourcePath}"`);
    }
    return `${base}/docs/assets/${assetPath}${query}${anchor}`;
  }

  const kind = target.isDirectory() ? 'tree' : 'blob';
  return `${GITHUB_BASE}/${kind}/main/${repoPath}${query}${anchor}`;
}

function resolveRawHtml(value: string, resolve: (rawUrl: string) => string): string {
  return value.replace(
    /\b(src|href)=(["'])([^"']*)\2/gi,
    (match, attr: string, quote: string, url: string) => {
      if (!url || isNonRelativeUrl(url)) return match;
      return `${attr}=${quote}${resolve(url)}${quote}`;
    },
  );
}

function rewriteTree(node: MarkdownNode, resolve: (rawUrl: string) => string): void {
  if (!node || typeof node !== 'object') return;
  if ((node.type === 'link' || node.type === 'image') && typeof node.url === 'string') {
    node.url = resolve(node.url);
  }
  if (node.type === 'html' && typeof node.value === 'string') {
    node.value = resolveRawHtml(node.value, resolve);
  }
  if (Array.isArray(node.children)) {
    for (const child of node.children) rewriteTree(child, resolve);
  }
}

export function rewriteLinks(options: RewriteLinksOptions = {}) {
  return (tree: MarkdownNode, file: { path?: string; history?: string[] }): void => {
    const filePath = String(file.path ?? file.history?.[0] ?? '').replaceAll('\\', '/');
    const relativeFile = filePath.includes(GENERATED_MARKER)
      ? filePath.slice(filePath.indexOf(GENERATED_MARKER) + GENERATED_MARKER.length)
      : '';
    const context = options.manifest
      ? { manifest: options.manifest, repoRoot: options.repoRoot ?? process.cwd() }
      : loadManifestContext();
    const sourcePath = options.sourcePath ?? sourcePathForGenerated(relativeFile, context.manifest);
    const basePath = options.basePath ?? BASE_PATH;
    const resolve = (rawUrl: string) =>
      resolveRelativeLink(rawUrl, sourcePath, {
        manifest: context.manifest,
        repoRoot: context.repoRoot,
        basePath,
      });
    rewriteTree(tree, resolve);
  };
}
