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
  await write(
    root,
    'docs/meta.json',
    `${JSON.stringify({ title: 'Documentation', pages: ['index', 'guides'] }, null, 2)}\n`,
  );
  await write(root, 'docs/guides/quickstart.md', '# Quickstart\n\nStart here.\n');
  await write(root, 'docs/guides/development.md', '# Development\n\nContributor guide.\n');
  await write(root, 'docs/guides/troubleshooting.md', '# Troubleshooting\n\nCommon fixes.\n');
  await write(root, 'docs/guides/steamdeck.md', '# Steam Deck\n\nOriginal body.\n');
  await write(
    root,
    'docs/guides/meta.json',
    `${JSON.stringify({ title: 'Guides', pages: ['quickstart', 'development', 'troubleshooting', 'steamdeck', '...'] }, null, 2)}\n`,
  );
  await write(root, 'docs/architecture/wire-protocol.md', '# Wire protocol\n\nBody.\n');
  await write(
    root,
    'docs/architecture/meta.json',
    `${JSON.stringify({ title: 'Architecture', pages: ['wire-protocol', 'adr'] }, null, 2)}\n`,
  );
  await write(
    root,
    'docs/architecture/adr/README.md',
    '# Architecture decision records\n\nIndex.\n',
  );
  await write(root, 'docs/architecture/adr/0001-one.md', '# ADR one\n\nBody.\n');
  await write(
    root,
    'docs/architecture/adr/meta.json',
    `${JSON.stringify({ title: 'Architecture decision records', pages: ['...'] }, null, 2)}\n`,
  );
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
    assert.deepEqual(first.manifest['docs/guides/quickstart.md'], {
      generated: 'guides/quickstart.md',
      slug: 'guides/quickstart',
    });
    assert.deepEqual(first.manifest['docs/guides/development.md'], {
      generated: 'guides/development.md',
      slug: 'guides/development',
    });
    assert.deepEqual(first.manifest['docs/guides/troubleshooting.md'], {
      generated: 'guides/troubleshooting.md',
      slug: 'guides/troubleshooting',
    });
    assert.equal(first.manifest['docs/meta.json'], undefined);
    assert.equal(
      await readFile(path.join(outDir, 'meta.json'), 'utf8'),
      await readFile(path.join(root, 'docs/meta.json'), 'utf8'),
    );
    assert.equal(
      await readFile(path.join(outDir, 'guides/meta.json'), 'utf8'),
      await readFile(path.join(root, 'docs/guides/meta.json'), 'utf8'),
    );
    assert.equal(
      await readFile(path.join(outDir, 'architecture/meta.json'), 'utf8'),
      await readFile(path.join(root, 'docs/architecture/meta.json'), 'utf8'),
    );
    assert.equal(
      await readFile(path.join(outDir, 'architecture/adr/meta.json'), 'utf8'),
      await readFile(path.join(root, 'docs/architecture/adr/meta.json'), 'utf8'),
    );
    assert.equal(await exists(manifestPath), true);
    assert.equal(await readFile(path.join(publicAssetsDir, 'logo.svg'), 'utf8'), '<svg>logo</svg>');

    const manifestText = await readFile(manifestPath, 'utf8');
    const generatedText = await readFile(path.join(outDir, 'index.md'), 'utf8');
    const metaText = await readFile(path.join(outDir, 'meta.json'), 'utf8');
    await syncDocs({ repoRoot: root, quiet: true });
    assert.equal(await readFile(manifestPath, 'utf8'), manifestText);
    assert.equal(await readFile(path.join(outDir, 'index.md'), 'utf8'), generatedText);
    assert.equal(await readFile(path.join(outDir, 'meta.json'), 'utf8'), metaText);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('sync-docs strips a leading H1 inside a centered HTML wrapper', async () => {
  const root = await createFixtureRepo();
  try {
    await write(
      root,
      'docs/architecture/wrapped.md',
      [
        '<div align="center">',
        '',
        '<img src="assets/logo.svg" alt="ZeroDeck" width="88" />',
        '',
        '# Wrapped title',
        '',
        '**Pick a path.**',
        '',
        '</div>',
        '',
        '## Start here',
        '',
        'Body.',
        '',
      ].join('\n'),
    );
    const outDir = path.join(root, 'website/.generated/content/docs');

    await syncDocs({ repoRoot: root, quiet: true });
    const generated = await readFile(path.join(outDir, 'architecture/wrapped.md'), 'utf8');
    assert.match(generated, /^---\ntitle: "Wrapped title"\ndescription: "Pick a path\."\n---\n/);
    assert.equal(generated.includes('# Wrapped title'), false);
    assert.match(generated, /<div align="center">/);
    assert.match(generated, /## Start here/);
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
    await write(
      root,
      'docs/guides/meta.json',
      '{\n  "title": "Updated guides",\n  "pages": ["steamdeck"]\n}\n',
    );
    await write(root, 'docs/assets/logo.svg', '<svg>updated</svg>');
    result = await run();
    assert.match(await readFile(path.join(outDir, 'guides/steamdeck.md'), 'utf8'), /Edited body/);
    assert.match(await readFile(path.join(outDir, 'guides/meta.json'), 'utf8'), /Updated guides/);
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
    await rm(path.join(root, 'docs/architecture/adr/meta.json'));
    await rm(path.join(root, 'docs/assets/logo.svg'));
    result = await run();
    assert.equal(await exists(path.join(outDir, 'architecture/renamed-page.md')), false);
    assert.equal(await exists(path.join(outDir, 'architecture/adr/meta.json')), false);
    assert.equal(result.manifest['docs/architecture/renamed-page.md'], undefined);
    assert.equal(await exists(path.join(publicAssetsDir, 'logo.svg')), false);
    assert.equal(await exists(manifestPath), true);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('sync-docs skips leading blockquotes for descriptions', async () => {
  const root = await createFixtureRepo();
  try {
    await write(
      root,
      'docs/architecture/adr/0002-note.md',
      [
        '# ADR with a note',
        '',
        '> **Note:** leading notes are not part of the page description.',
        '',
        '## Context',
        '',
        'The real summary belongs to the first prose paragraph.',
        '',
        '## Decision',
        '',
        'Details.',
        '',
      ].join('\n'),
    );
    const outDir = path.join(root, 'website/.generated/content/docs');

    await syncDocs({ repoRoot: root, quiet: true });
    const generated = await readFile(path.join(outDir, 'architecture/adr/0002-note.md'), 'utf8');
    assert.match(
      generated,
      /^---\ntitle: "ADR with a note"\ndescription: "The real summary belongs to the first prose paragraph\."\n---\n/,
    );
    assert.equal(generated.includes('description: "Note:'), false);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
