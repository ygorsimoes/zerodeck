import { cp, mkdir, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

/** Canonical documents are copied only when explicitly listed here. */
export const defaultSources = [
  ['docs/README.md', 'index.md'],
  ['docs/meta.json', 'meta.json'],
  ['docs/guides/quickstart.md', 'guides/quickstart.md'],
  ['docs/guides/development.md', 'guides/development.md'],
  ['docs/guides/troubleshooting.md', 'guides/troubleshooting.md'],
  ['docs/guides/steamdeck.md', 'guides/steamdeck.md'],
  ['docs/guides/meta.json', 'guides/meta.json'],
  ['docs/architecture', 'architecture'],
  ['SECURITY.md', 'security.md'],
  ['CONTRIBUTING.md', 'contributing.md'],
  ['deploy/update/RELEASE.md', 'release.md'],
];

function toPosix(value) {
  return value.split(path.sep).join('/');
}

function slugOf(generated) {
  return generated
    .replace(/\.md$/, '')
    .replace(/(^|\/)index$/, '')
    .replace(/^\/+|\/+$/g, '');
}

function destinationFor(source, target, file) {
  if (target.endsWith('.md') || source.endsWith('.json')) return target;
  const relative = path.posix.relative(toPosix(source), file);
  const mapped = relative
    .replace(/(^|\/)README\.md$/, '$1index.md')
    .replace(/^README\.md$/, 'index.md');
  return path.posix.join(toPosix(target), mapped);
}

async function walk(repoRoot, relativePath) {
  const absolute = path.join(repoRoot, relativePath);
  const info = await stat(absolute);
  if (info.isFile()) return [toPosix(relativePath)];
  const entries = (await readdir(absolute, { withFileTypes: true })).sort((a, b) =>
    a.name.localeCompare(b.name),
  );
  const files = [];
  for (const entry of entries) {
    if (entry.name.startsWith('.')) continue;
    const child = path.posix.join(toPosix(relativePath), entry.name);
    if (entry.isDirectory()) files.push(...(await walk(repoRoot, child)));
    else if (entry.name.endsWith('.md') || entry.name === 'meta.json') files.push(child);
  }
  return files.sort();
}

function titleOf(content, fallback) {
  const heading = content.match(/^#\s+(.+?)\s*$/m);
  return heading?.[1]?.replace(/[*_`]/g, '').trim() || fallback;
}

function stripMarkdown(value) {
  return value
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/[*_~]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
}

function descriptionOf(body) {
  const lines = body.split(/\r?\n/);
  let index = 0;
  while (index < lines.length) {
    const line = (lines[index] ?? '').trim();
    if (!line) {
      index += 1;
      continue;
    }
    if (
      /^<\/?[a-zA-Z]/.test(line) ||
      /^<!--/.test(line) ||
      /^#{1,6}\s/.test(line) ||
      /^```/.test(line) ||
      /^\|/.test(line) ||
      /^>/.test(line) ||
      /^\s*(?:[-*+]|\d+\.)\s/.test(line) ||
      /^(?:-{3,}|\*{3,}|_{3,})$/.test(line)
    ) {
      index += 1;
      continue;
    }
    const collected = [];
    while (index < lines.length) {
      const current = (lines[index] ?? '').trim();
      if (!current) break;
      if (
        collected.length > 0 &&
        (/^<\/?[a-zA-Z]/.test(current) ||
          /^#{1,6}\s/.test(current) ||
          /^```/.test(current) ||
          /^\|/.test(current) ||
          /^>/.test(current) ||
          /^\s*(?:[-*+]|\d+\.)\s/.test(current))
      ) {
        break;
      }
      collected.push(current);
      index += 1;
    }
    const text = stripMarkdown(collected.join(' '));
    if (!text) continue;
    if (text.length <= 160) return text;
    const truncated = text.slice(0, 157);
    const lastSpace = truncated.lastIndexOf(' ');
    return `${(lastSpace > 100 ? truncated.slice(0, lastSpace) : truncated).replace(/[.,;:]$/, '')}…`;
  }
  return '';
}

function withoutLeadingHeading(content) {
  const lines = content.split(/\r?\n/);
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index] ?? '';
    const trimmed = line.trim();
    if (!trimmed) continue;
    if (/^#\s+/.test(line)) {
      lines.splice(index, 1);
      return lines.join('\n').trimStart();
    }
    if (/^<\/?[a-zA-Z][^>]*>$/.test(trimmed) || /^<!--.*-->$/.test(trimmed)) continue;
    break;
  }
  return content.trimStart();
}

export async function syncDocs(options = {}) {
  const repoRoot = path.resolve(options.repoRoot ?? scriptRoot);
  const websiteRoot = path.join(repoRoot, 'website');
  const outDir = options.outDir ?? path.join(websiteRoot, '.generated/content/docs');
  const manifestPath =
    options.manifestPath ?? path.join(websiteRoot, '.generated/docs-manifest.json');
  const publicAssetsDir = options.publicAssetsDir ?? path.join(websiteRoot, 'public/docs/assets');
  const assetsSourceDir = options.assetsSourceDir ?? path.join(repoRoot, 'docs/assets');
  const sources = options.sources ?? defaultSources;

  const collected = [];
  for (const [source, target] of sources) {
    const files = await walk(repoRoot, source);
    for (const file of files) {
      const generated = destinationFor(source, target, file);
      const sourceKey = toPosix(file);
      collected.push({ source: sourceKey, generated });
    }
  }
  collected.sort((a, b) => a.source.localeCompare(b.source));

  const seenDestinations = new Map();
  for (const { source, generated } of collected) {
    const previous = seenDestinations.get(generated);
    if (previous) {
      throw new Error(
        `Documentation output collision: ${previous} and ${source} both map to ${generated}`,
      );
    }
    seenDestinations.set(generated, source);
  }

  await rm(outDir, { recursive: true, force: true });
  await mkdir(outDir, { recursive: true });

  const manifestEntries = [];
  for (const { source, generated } of collected) {
    const content = await readFile(path.join(repoRoot, source), 'utf8');
    const destination = path.join(outDir, generated);
    await mkdir(path.dirname(destination), { recursive: true });
    if (path.posix.basename(generated) === 'meta.json') {
      await writeFile(destination, content, 'utf8');
      continue;
    }
    const fallback = path.basename(source, '.md').replace(/[-_]/g, ' ');
    const title = titleOf(content, fallback);
    const body = withoutLeadingHeading(content);
    const description = descriptionOf(body);
    const frontmatter = `---\ntitle: ${JSON.stringify(title)}\n${
      description ? `description: ${JSON.stringify(description)}\n` : ''
    }---\n\n`;
    await writeFile(destination, `${frontmatter}${body}`, 'utf8');
    manifestEntries.push([
      source,
      {
        generated,
        slug: slugOf(generated),
      },
    ]);
  }

  const manifest = Object.fromEntries(manifestEntries);
  await mkdir(path.dirname(manifestPath), { recursive: true });
  await writeFile(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8');

  await rm(publicAssetsDir, { recursive: true, force: true });
  await mkdir(publicAssetsDir, { recursive: true });
  try {
    const assetInfo = await stat(assetsSourceDir);
    if (assetInfo.isDirectory()) {
      const names = (await readdir(assetsSourceDir)).sort();
      for (const name of names) {
        if (name.startsWith('.')) continue;
        await cp(path.join(assetsSourceDir, name), path.join(publicAssetsDir, name), {
          recursive: true,
          force: true,
        });
      }
    }
  } catch (error) {
    if (error?.code !== 'ENOENT') throw error;
  }

  if (!options.quiet) {
    console.log(`[website] synced canonical documentation to ${path.relative(repoRoot, outDir)}`);
  }

  return { manifest, manifestPath, outDir, publicAssetsDir };
}

const invokedPath = process.argv[1] ? path.resolve(process.argv[1]) : '';
if (invokedPath === fileURLToPath(import.meta.url)) {
  await syncDocs();
}
