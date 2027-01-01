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

const DROPLET_Z_PATH =
  'M60 4 C60 4 25 47 25 72 C25 93 40 110 60 110 C80 110 95 93 95 72 C95 47 60 4 60 4 Z M43,62 H77 V72.00 L53.00,85.00 H77 V95 H43 V85.00 L67.00,72.00 H43 Z';
const BANNER_TEXT = 'ZeroDeck — a stupidly fast plugin loader for Steam Deck.';

const escapeRegExp = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const pngInfo = (name: string) => {
  const bytes = readFileSync(path.join(repoRoot, 'docs/assets', name));
  assert.equal(
    bytes.subarray(0, 8).toString('hex'),
    '89504e470d0a1a0a',
    `${name} must have a valid PNG signature`,
  );
  return {
    width: bytes.readUInt32BE(16),
    height: bytes.readUInt32BE(20),
    bitDepth: bytes.readUInt8(24),
    colorType: bytes.readUInt8(25),
  };
};

test('README uses the generated local Blood badge instead of a hardcoded shields.io badge', () => {
  const readme = readFileSync(path.join(repoRoot, 'README.md'), 'utf8');
  assert.ok(readme.includes('[![Blood](docs/assets/badge-blood.svg)](workspace.blood)'));
  assert.equal(/shields\.io\/badge\/Blood-/i.test(readme), false);
});

test('logo uses the sharp «A Gota» droplet-Z mark without gradients, filters or masks', () => {
  const logo = readAsset('logo.svg');
  assert.match(logo, /viewBox="0 0 152 152" width="152" height="152"/);
  assert.match(logo, /role="img" aria-label="ZeroDeck"/);
  assert.ok(logo.includes('<title>ZeroDeck</title>'));
  assert.ok(logo.includes('<rect width="152" height="152" fill="#0a0a0a"/>'));
  assert.ok(logo.includes(`<path d="${DROPLET_Z_PATH}" fill="#ff4258" fill-rule="evenodd"/>`));
  assert.equal(/<(?:linear|radial)Gradient\b|<filter\b|<mask\b|url\(#/.test(logo), false);
});

test('dark banner embeds the «A Gota» droplet-Z mark and keeps its accessible text', () => {
  const banner = readAsset('banner-dark.svg');
  assert.match(banner, /viewBox="0 0 880 240" width="880" height="240"/);
  assert.ok(banner.includes(`<path d="${DROPLET_Z_PATH}" fill="#ff4258" fill-rule="evenodd"/>`));
  assert.match(banner, new RegExp(`role="img" aria-label="${escapeRegExp(BANNER_TEXT)}"`));
  assert.ok(banner.includes(`<title>${BANNER_TEXT}</title>`));
  assert.equal(/<filter\b|<linearGradient\b|<mask\b/.test(banner), false);
});

test('light banner embeds the «A Gota» droplet-Z mark and keeps its accessible text', () => {
  const banner = readAsset('banner-light.svg');
  assert.match(banner, /viewBox="0 0 880 240" width="880" height="240"/);
  assert.ok(banner.includes(`<path d="${DROPLET_Z_PATH}" fill="#c1121f" fill-rule="evenodd"/>`));
  assert.match(banner, new RegExp(`role="img" aria-label="${escapeRegExp(BANNER_TEXT)}"`));
  assert.ok(banner.includes(`<title>${BANNER_TEXT}</title>`));
  assert.equal(/<filter\b|<linearGradient\b|<mask\b/.test(banner), false);
});

test('raster brand assets have exact PNG dimensions and color types', () => {
  assert.deepEqual(pngInfo('og-image.png'), {
    width: 1200,
    height: 630,
    bitDepth: 8,
    colorType: 2,
  });
  assert.deepEqual(pngInfo('apple-touch-icon.png'), {
    width: 180,
    height: 180,
    bitDepth: 8,
    colorType: 2,
  });
  assert.deepEqual(pngInfo('favicon-32x32.png'), {
    width: 32,
    height: 32,
    bitDepth: 8,
    colorType: 6,
  });
});

test('badge-blood.svg is flat, matches the Blood toolchain, and uses the new palette', () => {
  const version = readBloodToolchain();
  const badge = readAsset('badge-blood.svg');
  assert.equal(badge, renderBloodBadge(version));
  assert.ok(badge.includes(`aria-label="blood ${version}"`));
  assert.ok(badge.includes(`<title>blood ${version}</title>`));
  assert.ok(badge.includes(`>${version}</text>`));
  assert.ok(badge.includes('rx="0"'));
  assert.ok(badge.includes('fill="#0a0a0a"'));
  assert.ok(badge.includes('fill="#dc1f3a"'));
  assert.ok(badge.includes('fill="#f2f2f2"'));
  assert.ok(badge.includes('fill="#ffffff"'));
  assert.ok(badge.includes('ui-monospace'));
  assert.equal(/<filter\b|<linearGradient\b|<clipPath\b|url\(#/.test(badge), false);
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

test('download page and install selector derive the Blood version from workspace.blood', () => {
  for (const relative of [
    'website/src/pages/download.astro',
    'website/src/components/InstallSelector.astro',
  ]) {
    const source = readFileSync(path.join(repoRoot, relative), 'utf8');
    assert.match(source, /import \{ readBloodToolchain \} from '@\/lib\/blood-version';/);
    assert.match(source, /readBloodToolchain\(\)/);
    assert.ok(source.includes('<code>{bloodVersion}</code>'));
    assert.equal(/(?<![\d.])0\.0\.\d+(?![\d.])/.test(source), false);
  }
});

const PALETTE = {
  logo: ['#0a0a0a', '#ff4258'],
  bannerDark: ['#0a0a0a', '#242424', '#b3b3b3', '#dc1f3a', '#f2f2f2', '#ff4258', '#ffffff'],
  bannerLight: ['#141013', '#1a1014', '#5a544f', '#c1121f', '#ddd5cb', '#f6f1ea'],
  badge: ['#0a0a0a', '#dc1f3a', '#f2f2f2', '#ffffff'],
};

const hexColors = (svg: string): string[] =>
  [...new Set((svg.match(/#[0-9a-f]{3,8}\b/gi) ?? []).map((hex) => hex.toLowerCase()))].sort();

test('brand SVGs stay strictly on the approved «A Gota» palette', () => {
  assert.deepEqual(hexColors(readAsset('logo.svg')), PALETTE.logo);
  assert.deepEqual(hexColors(readAsset('banner-dark.svg')), PALETTE.bannerDark);
  assert.deepEqual(hexColors(readAsset('banner-light.svg')), PALETTE.bannerLight);
  assert.deepEqual(hexColors(readAsset('badge-blood.svg')), PALETTE.badge);
});
