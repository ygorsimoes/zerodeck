import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, rename, rm, stat, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { syncDocs } from '../scripts/sync-docs.mjs';

async function write(root: string, relativePath: string, content: string) {
  const absolute = path.join(root, relativePath);
  await mkdir(path.dirname(absolute), { recursive: true });
  await writeFile(absolute, content, 'utf8');
}

async function createFixtureRepo() {
  const root = await mkdtemp(path.join(os.tmpdir(), 'zerodeck-sync-'));
  await write(root, 'docs/README.md', '# Docs\n\n[Guide](guides/steamdeck.md)\n');
  await write(root, 'docs/guides/steamdeck.md', '# Steam Deck\n\nOriginal body.\n');
  await write(root, 'docs/guides/lifecycle-stabilization.md', '# Lifecycle\n\nBody.\n');
  await write(root, 'docs/architecture/wire-protocol.md', '# Wire protocol\n\nBody.\n');
  await write(
    root,
    'docs/architecture/adr/README.md',
    '# Architecture decision records\n\nIndex.\n',
  );
  await write(root, 'docs/architecture/adr/0001-one.md', '# ADR one\n\nBody.\n');
  await write(root, 'docs/assets/logo.svg', '<svg>logo</svg>');
  await write(root, 'SECURITY.md', '# Security\n\nBody.\n');
  await write(root, 'CONTRIBUTING.md', '# Contributing\n\nBody.\n');
  await write(root, 'deploy/update/RELEASE.md', '# Release\n\nBody.\n');
  return root;
}

async function exists(file: string) {
  try {
    await stat(file);
    return true;
  } catch {
    return false;
  }
}

test('sync-docs cleans output, maps the ADR index and copies assets deterministically', async () => {
  const root = await createFixtureRepo();
  try {
    const outDir = path.join(root, 'website/.generated/content/docs');
    const manifestPath = path.join(root, 'website/.generated/docs-manifest.json');
    const publicAssetsDir = path.join(root, 'website/public/docs/assets');

    const stale = path.join(outDir, 'stale.md');
    await mkdir(path.dirname(stale), { recursive: true });
    await writeFile(stale, 'stale content');

    const first = await syncDocs({ repoRoot: root, quiet: true });
    assert.equal(await exists(stale), false, 'stale generated docs must be removed');
    assert.equal(await exists(path.join(outDir, 'architecture/adr/index.md')), true);
    assert.equal(await exists(path.join(outDir, 'architecture/adr/README.md')), false);
    assert.deepEqual(first.manifest['docs/architecture/adr/README.md'], {
      generated: 'architecture/adr/index.md',
      slug: 'architecture/adr',
    });
    assert.deepEqual(first.manifest['docs/README.md'], { generated: 'index.md', slug: '' });
    assert.deepEqual(first.manifest['deploy/update/RELEASE.md'], {
      generated: 'release.md',
      slug: 'release',
    });
    assert.equal(await exists(manifestPath), true);
    assert.equal(await readFile(path.join(publicAssetsDir, 'logo.svg'), 'utf8'), '<svg>logo</svg>');

    const manifestText = await readFile(manifestPath, 'utf8');
    const generatedText = await readFile(path.join(outDir, 'index.md'), 'utf8');
    await syncDocs({ repoRoot: root, quiet: true });
    assert.equal(await readFile(manifestPath, 'utf8'), manifestText);
    assert.equal(await readFile(path.join(outDir, 'index.md'), 'utf8'), generatedText);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('sync-docs handles create, edit, remove and rename without stale files', async () => {
  const root = await createFixtureRepo();
  try {
    const outDir = path.join(root, 'website/.generated/content/docs');
    const manifestPath = path.join(root, 'website/.generated/docs-manifest.json');
    const publicAssetsDir = path.join(root, 'website/public/docs/assets');
    const run = () => syncDocs({ repoRoot: root, quiet: true });

    await run();

    // create
    await write(root, 'docs/architecture/new-page.md', '# New page\n\nFresh.\n');
    let result = await run();
    assert.equal(await exists(path.join(outDir, 'architecture/new-page.md')), true);
    assert.equal(result.manifest['docs/architecture/new-page.md']?.slug, 'architecture/new-page');

    // edit
    await write(root, 'docs/guides/steamdeck.md', '# Steam Deck\n\nEdited body.\n');
    await write(root, 'docs/assets/logo.svg', '<svg>updated</svg>');
    result = await run();
    assert.match(await readFile(path.join(outDir, 'guides/steamdeck.md'), 'utf8'), /Edited body/);
    assert.equal(
      await readFile(path.join(publicAssetsDir, 'logo.svg'), 'utf8'),
      '<svg>updated</svg>',
    );

    // rename
    await rename(
      path.join(root, 'docs/architecture/new-page.md'),
      path.join(root, 'docs/architecture/renamed-page.md'),
    );
    result = await run();
    assert.equal(await exists(path.join(outDir, 'architecture/new-page.md')), false);
    assert.equal(await exists(path.join(outDir, 'architecture/renamed-page.md')), true);
    assert.equal(result.manifest['docs/architecture/new-page.md'], undefined);
    assert.equal(
      result.manifest['docs/architecture/renamed-page.md']?.slug,
      'architecture/renamed-page',
    );

    // remove
    await rm(path.join(root, 'docs/architecture/renamed-page.md'));
    await rm(path.join(root, 'docs/assets/logo.svg'));
    result = await run();
    assert.equal(await exists(path.join(outDir, 'architecture/renamed-page.md')), false);
    assert.equal(result.manifest['docs/architecture/renamed-page.md'], undefined);
    assert.equal(await exists(path.join(publicAssetsDir, 'logo.svg')), false);
    assert.equal(await exists(manifestPath), true);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
