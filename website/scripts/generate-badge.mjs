import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { readBloodToolchain } from '../src/lib/blood-version.ts';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

function escapeXml(value) {
  return value
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&apos;');
}

export function renderBloodBadge(version) {
  const label = escapeXml(version);
  const leftWidth = 42;
  const rightWidth = Math.max(56, version.length * 7 + 14);
  const width = leftWidth + rightWidth;
  const rightTextX = leftWidth + rightWidth / 2;
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="20" viewBox="0 0 ${width} 20" role="img" aria-label="blood ${label}">`,
    `  <title>blood ${label}</title>`,
    '  <g shape-rendering="crispEdges">',
    `    <rect width="${leftWidth}" height="20" fill="#c1121f"/>`,
    `    <rect x="${leftWidth}" width="${rightWidth}" height="20" fill="#1a0a0d"/>`,
    '  </g>',
    '  <g fill="#f4e9ea" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" font-size="11" font-weight="600">',
    `    <text x="${leftWidth / 2}" y="14">blood</text>`,
    `    <text x="${rightTextX}" y="14">${label}</text>`,
    '  </g>',
    '</svg>',
    '',
  ].join('\n');
}

export function updateBadge(options = {}) {
  const root = path.resolve(options.repoRoot ?? repoRoot);
  const check = options.check ?? false;
  const version = readBloodToolchain(root);
  const target = path.join(root, 'docs/assets/badge-blood.svg');
  const expected = renderBloodBadge(version);
  let current = null;
  try {
    current = readFileSync(target, 'utf8');
  } catch (error) {
    if (error?.code !== 'ENOENT') throw error;
  }
  if (current === expected) {
    return { version, file: target, upToDate: true, wrote: false };
  }
  if (check) {
    return { version, file: target, upToDate: false, wrote: false };
  }
  writeFileSync(target, expected, 'utf8');
  return { version, file: target, upToDate: false, wrote: true };
}

const invokedPath = process.argv[1] ? path.resolve(process.argv[1]) : '';
if (invokedPath === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const unknown = args.filter((arg) => arg !== '--check');
  if (unknown.length > 0) {
    console.error(`[website] generate-badge: unknown argument(s): ${unknown.join(' ')}`);
    process.exitCode = 2;
  } else {
    const check = args.includes('--check');
    const result = updateBadge({ check });
    const relative = path.relative(repoRoot, result.file);
    if (check && !result.upToDate) {
      console.error(
        `[website] ${relative} is stale for Blood ${result.version}; run \`pnpm --dir website exec node scripts/generate-badge.mjs\``,
      );
      process.exitCode = 1;
    } else if (result.wrote) {
      console.log(`[website] wrote ${relative} for Blood ${result.version}`);
    } else {
      console.log(`[website] ${relative} matches Blood ${result.version}`);
    }
  }
}
