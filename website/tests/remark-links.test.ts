import assert from 'node:assert/strict';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { resolveRelativeLink, rewriteLinks } from '../src/lib/remark-links.ts';

async function createFixtureRepo() {
  const root = await mkdtemp(path.join(os.tmpdir(), 'zerodeck-links-'));
  await mkdir(path.join(root, 'docs/architecture/adr'), { recursive: true });
  await mkdir(path.join(root, 'docs/assets'), { recursive: true });
  await mkdir(path.join(root, 'deploy/update'), { recursive: true });
  await writeFile(path.join(root, 'CONTRIBUTING.md'), '# Contributing\n');
  await writeFile(path.join(root, 'SECURITY.md'), '# Security\n');
  await writeFile(path.join(root, 'AGENTS.md'), '# Agents\n');
  await writeFile(path.join(root, 'LICENSE'), 'MIT\n');
  await writeFile(path.join(root, 'deploy/update/RELEASE.md'), '# Release\n');
  await writeFile(path.join(root, 'deploy/update/README.md'), '# Manual\n');
  await writeFile(path.join(root, 'docs/README.md'), '# Docs\n');
  await writeFile(path.join(root, 'docs/architecture/adr/README.md'), '# ADR index\n');
  await writeFile(path.join(root, 'docs/assets/logo.svg'), '<svg/>');
  return root;
}

const manifest = {
  'docs/README.md': { generated: 'index.md', slug: '' },
  'CONTRIBUTING.md': { generated: 'contributing.md', slug: 'contributing' },
  'SECURITY.md': { generated: 'security.md', slug: 'security' },
  'deploy/update/RELEASE.md': { generated: 'release.md', slug: 'release' },
  'docs/architecture/adr/README.md': {
    generated: 'architecture/adr/index.md',
    slug: 'architecture/adr',
  },
};

test('remark links resolve published docs relative to canonical source with base and anchors', async () => {
  const root = await createFixtureRepo();
  try {
    const resolve = (url: string, source = 'docs/README.md') =>
      resolveRelativeLink(url, source, { manifest, repoRoot: root });

    assert.equal(resolve('../CONTRIBUTING.md'), '/zerodeck/docs/contributing/');
    assert.equal(
      resolve('../SECURITY.md#report-a-vulnerability'),
      '/zerodeck/docs/security/#report-a-vulnerability',
    );
    assert.equal(resolve('../deploy/update/RELEASE.md'), '/zerodeck/docs/release/');
    assert.equal(resolve('architecture/adr/README.md'), '/zerodeck/docs/architecture/adr/');
    assert.equal(
      resolve('../../../deploy/update/RELEASE.md', 'docs/architecture/adr/README.md'),
      '/zerodeck/docs/release/',
    );
    assert.equal(resolve('../../README.md', 'docs/architecture/adr/README.md'), '/zerodeck/docs/');
    assert.equal(resolve('assets/logo.svg'), '/zerodeck/docs/assets/logo.svg');
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('remark links send non-published repo files to GitHub blob and tree URLs', async () => {
  const root = await createFixtureRepo();
  try {
    const resolve = (url: string, source = 'docs/README.md') =>
      resolveRelativeLink(url, source, { manifest, repoRoot: root });

    assert.equal(
      resolve('../AGENTS.md'),
      'https://github.com/ygorsimoes/zerodeck/blob/main/AGENTS.md',
    );
    assert.equal(
      resolve('../deploy/update/README.md'),
      'https://github.com/ygorsimoes/zerodeck/blob/main/deploy/update/README.md',
    );
    assert.equal(
      resolve('../docs/architecture'),
      'https://github.com/ygorsimoes/zerodeck/tree/main/docs/architecture',
    );
    assert.equal(resolve('../CONTRIBUTING.md'), '/zerodeck/docs/contributing/');
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('remark links fail on unknown internal markdown links and preserve external URLs', async () => {
  const root = await createFixtureRepo();
  try {
    const resolve = (url: string, source = 'docs/README.md') =>
      resolveRelativeLink(url, source, { manifest, repoRoot: root });

    assert.throws(() => resolve('missing.md'), /Unknown markdown link "missing\.md"/);
    assert.throws(() => resolve('../NOPE.md'), /Unknown markdown link/);
    assert.equal(resolve('https://example.com/docs.md'), 'https://example.com/docs.md');
    assert.equal(resolve('#section'), '#section');
    assert.equal(resolve('/zerodeck/docs/'), '/zerodeck/docs/');
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('rewriteLinks walks link, image and raw HTML nodes', async () => {
  const root = await createFixtureRepo();
  try {
    const plugin = rewriteLinks({
      manifest,
      repoRoot: root,
      sourcePath: 'docs/README.md',
      basePath: '/zerodeck',
    });
    const tree = {
      type: 'root',
      children: [
        { type: 'link', url: '../CONTRIBUTING.md#start' },
        { type: 'image', url: 'assets/logo.svg' },
        { type: 'html', value: '<img src="assets/logo.svg"><a href="../AGENTS.md">Agents</a>' },
      ],
    };
    plugin(tree, { path: '/repo/website/.generated/content/docs/index.md' });
    assert.equal(tree.children[0]?.url, '/zerodeck/docs/contributing/#start');
    assert.equal(tree.children[1]?.url, '/zerodeck/docs/assets/logo.svg');
    assert.equal(
      tree.children[2]?.value,
      '<img src="/zerodeck/docs/assets/logo.svg"><a href="https://github.com/ygorsimoes/zerodeck/blob/main/AGENTS.md">Agents</a>',
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
