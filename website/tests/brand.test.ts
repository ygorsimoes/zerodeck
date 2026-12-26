import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { renderBloodBadge, updateBadge } from '../scripts/generate-badge.mjs';
import { parseBloodToolchain, readBloodToolchain } from '../src/lib/blood-version.ts';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const readAsset = (name: string) => readFileSync(path.join(repoRoot, 'docs/assets', name), 'utf8');

const HEX_PATH =
  'M76.00,6.00 L134.00,39.00 L134.00,113.00 L76.00,146.00 L18.00,113.00 L18.00,39.00 L76.00,6.00 Z';
const Z_PATH =
  'M122.00,34.00 L51.00,34.00 L30.00,57.00 L81.99,57.00 L44.04,85.84 L51.00,95.00 L30.00,118.00 L101.00,118.00 L122.00,95.00 L70.01,95.00 L107.96,66.16 L101.00,57.00 L122.00,34.00 Z';
const BANNER_TEXT =
  'ZeroDeck — Native. Fast. Built in Blood. The next-generation plugin loader for Steam Deck.';

test('logo uses the emblem hexagon and Z without gradients or masks', () => {
  const logo = readAsset('logo.svg');
  assert.match(logo, /<title>ZeroDeck<\/title>/);
  assert.match(logo, /role="img" aria-label="ZeroDeck"/);
  assert.ok(logo.includes('<rect width="152" height="152" rx="32" fill="#0a0507"/>'));
  assert.ok(logo.includes(`<path d="${HEX_PATH}" fill="#f4e9ea"`));
  assert.ok(logo.includes(`<path d="${Z_PATH}" fill="#c1121f"`));
  assert.equal(/<(?:linear|radial)Gradient\b|<mask\b|url\(#/.test(logo), false);
});

test('dark banner embeds the bone-on-ink emblem and keeps its accessible text', () => {
  const banner = readAsset('banner-dark.svg');
  assert.equal(banner.includes('zd-dark-logo'), false);
  assert.ok(banner.includes(`<path d="${HEX_PATH}" fill="#f4e9ea"/>`));
  assert.ok(banner.includes(`<path d="${Z_PATH}" fill="#c1121f"/>`));
  assert.match(
    banner,
    new RegExp(`aria-label="${BANNER_TEXT.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}"`),
  );
  assert.ok(banner.includes(`<title>${BANNER_TEXT}</title>`));
});

test('light banner embeds the inverted emblem and keeps its accessible text', () => {
  const banner = readAsset('banner-light.svg');
  assert.equal(banner.includes('zd-light-logo'), false);
  assert.ok(banner.includes(`<path d="${HEX_PATH}" fill="#c1121f"/>`));
  assert.ok(banner.includes(`<path d="${Z_PATH}" fill="#0a0507"/>`));
  assert.match(
    banner,
    new RegExp(`aria-label="${BANNER_TEXT.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}"`),
  );
  assert.ok(banner.includes(`<title>${BANNER_TEXT}</title>`));
});

test('badge-blood.svg matches the Blood toolchain and emblem palette', () => {
  const version = readBloodToolchain();
  const badge = readAsset('badge-blood.svg');
  assert.equal(badge, renderBloodBadge(version));
  assert.ok(badge.includes(`aria-label="blood ${version}"`));
  assert.ok(badge.includes(`<title>blood ${version}</title>`));
  assert.ok(badge.includes(`>${version}</text>`));
  assert.ok(badge.includes('fill="#c1121f"'));
  assert.ok(badge.includes('fill="#1a0a0d"'));
  assert.ok(badge.includes('fill="#f4e9ea"'));
  assert.equal(badge.includes('#9f1239'), false);
  assert.equal(badge.includes('#fff1f2'), false);
});

test('badge generator check fails when workspace.blood drifts from the committed badge', (t) => {
  const root = mkdtempSync(path.join(os.tmpdir(), 'zerodeck-badge-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(path.join(root, 'docs/assets'), { recursive: true });
  writeFileSync(
    path.join(root, 'workspace.blood'),
    'Workspace {\n    toolchain: "1.2.3"\n    members: []\n}\n',
    'utf8',
  );
  const badgePath = path.join(root, 'docs/assets/badge-blood.svg');
  writeFileSync(badgePath, '<svg>stale</svg>\n', 'utf8');

  assert.equal(updateBadge({ repoRoot: root, check: true }).upToDate, false);
  assert.equal(readFileSync(badgePath, 'utf8'), '<svg>stale</svg>\n');

  writeFileSync(badgePath, renderBloodBadge('1.2.3'), 'utf8');
  assert.equal(updateBadge({ repoRoot: root, check: true }).upToDate, true);
});

test('landing derives the Blood version from workspace.blood instead of hardcoding it', (t) => {
  const root = mkdtempSync(path.join(os.tmpdir(), 'zerodeck-blood-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  writeFileSync(
    path.join(root, 'workspace.blood'),
    'Workspace {\n    toolchain: "9.8.7"\n    members: []\n}\n',
    'utf8',
  );
  assert.equal(readBloodToolchain(root), '9.8.7');
  assert.throws(() => parseBloodToolchain('Workspace {}\n'));

  const source = readFileSync(path.join(repoRoot, 'website/src/pages/index.astro'), 'utf8');
  assert.match(source, /Blood \$\{readBloodToolchain\(\)\}/);
  assert.equal(/Blood\s+\d+\.\d+\.\d+/.test(source), false);
});
