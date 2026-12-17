import { cp, mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const out = path.join(root, 'website/.generated/content/docs');

/** Canonical documents are copied only when explicitly listed here. */
const sources = [
  ['docs/README.md', 'index.md'],
  ['docs/guides/steamdeck.md', 'guides/steamdeck.md'],
  ['docs/guides/lifecycle-stabilization.md', 'guides/lifecycle-stabilization.md'],
  ['docs/architecture', 'architecture'],
  ['SECURITY.md', 'security.md'],
  ['CONTRIBUTING.md', 'contributing.md'],
  ['deploy/update/RELEASE.md', 'release.md'],
];

async function walk(relativePath) {
  const absolute = path.join(root, relativePath);
  const stat = await import('node:fs/promises').then((fs) => fs.stat(absolute));
  if (stat.isFile()) return [relativePath];
  const entries = await readdir(absolute, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    if (entry.name.startsWith('.')) continue;
    const child = path.join(relativePath, entry.name);
    if (entry.isDirectory()) files.push(...(await walk(child)));
    else if (entry.name.endsWith('.md') && !entry.name.endsWith('README.md')) files.push(child);
  }
  return files.sort();
}

function titleOf(content, fallback) {
  const heading = content.match(/^#\s+(.+?)\s*$/m);
  return heading?.[1]?.replace(/[*_`]/g, '').trim() || fallback;
}

function withoutLeadingHeading(content) {
  return content.replace(/^\s*#\s+.*(?:\r?\n)+/, '').trimStart();
}

for (const [source, target] of sources) {
  const files = await walk(source);
  for (const file of files) {
    const relative = path.relative(
      path.join(root, source.endsWith('.md') ? path.dirname(source) : source),
      path.join(root, file),
    );
    const destination = target.endsWith('.md')
      ? target
      : path.posix.join(target, relative.split(path.sep).join('/'));
    const content = await readFile(path.join(root, file), 'utf8');
    const fallback = path.basename(file, '.md').replace(/[-_]/g, ' ');
    const title = titleOf(content, fallback);
    const body = withoutLeadingHeading(content);
    await mkdir(path.dirname(path.join(out, destination)), { recursive: true });
    await writeFile(
      path.join(out, destination),
      `---\ntitle: ${JSON.stringify(title)}\n---\n\n${body}`,
      'utf8',
    );
  }
}

const publicAssets = path.join(root, 'website/public/docs/assets');
await rm(publicAssets, { recursive: true, force: true });
await mkdir(publicAssets, { recursive: true });
for (const name of await readdir(path.join(root, 'docs/assets'))) {
  await cp(path.join(root, 'docs/assets', name), path.join(publicAssets, name), { force: true });
}

console.log(`[website] synced canonical documentation to ${path.relative(root, out)}`);
