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
  const leftWidth = 45;
  const rightWidth = Math.max(56, version.length * 7 + 14);
  const width = leftWidth + rightWidth;
  const leftTextX = leftWidth * 5;
  const rightTextX = (leftWidth + rightWidth / 2) * 10;
  const leftTextLength = (leftWidth - 10) * 10;
  const rightTextLength = (rightWidth - 10) * 10;
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="18" viewBox="0 0 ${width} 18" role="img" aria-label="blood ${label}">`,
    `  <title>blood ${label}</title>`,
    '  <filter id="blur"><feGaussianBlur stdDeviation="16"/></filter>',
    '  <linearGradient id="s" x2="0" y2="100%">',
    '    <stop offset="0" stop-color="#fff" stop-opacity=".7"/>',
    '    <stop offset=".1" stop-color="#aaa" stop-opacity=".1"/>',
    '    <stop offset=".9" stop-color="#000" stop-opacity=".3"/>',
    '    <stop offset="1" stop-color="#000" stop-opacity=".5"/>',
    '  </linearGradient>',
    `  <clipPath id="r"><rect width="${width}" height="18" rx="4"/></clipPath>`,
    '  <g clip-path="url(#r)">',
    `    <rect width="${leftWidth}" height="18" fill="#0a0507"/>`,
    `    <rect x="${leftWidth}" width="${rightWidth}" height="18" fill="#c1121f"/>`,
    `    <rect width="${width}" height="18" fill="url(#s)"/>`,
    '  </g>',
    '  <g fill="#f4e9ea" text-anchor="middle" font-family="Verdana,Geneva,DejaVu Sans,sans-serif" text-rendering="geometricPrecision" font-size="110">',
    '    <g transform="scale(.1)">',
    '      <g aria-hidden="true" fill="#010101">',
    `        <text x="${leftTextX}" y="140" fill-opacity=".8" filter="url(#blur)" textLength="${leftTextLength}">blood</text>`,
    `        <text x="${leftTextX}" y="140" fill-opacity=".3" textLength="${leftTextLength}">blood</text>`,
    '      </g>',
    `      <text x="${leftTextX}" y="130" textLength="${leftTextLength}">blood</text>`,
    '    </g>',
    '    <g transform="scale(.1)">',
    '      <g aria-hidden="true" fill="#010101">',
    `        <text x="${rightTextX}" y="140" fill-opacity=".8" filter="url(#blur)" textLength="${rightTextLength}">${label}</text>`,
    `        <text x="${rightTextX}" y="140" fill-opacity=".3" textLength="${rightTextLength}">${label}</text>`,
    '      </g>',
    `      <text x="${rightTextX}" y="130" textLength="${rightTextLength}">${label}</text>`,
    '    </g>',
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
