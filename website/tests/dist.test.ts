import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const distDir = path.join(repoRoot, 'website/dist-blood');
const SITE_BASE = '/zerodeck';

function htmlFiles(directory: string): string[] {
  const out: string[] = [];
  const walk = (current: string): void => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const absolute = path.join(current, entry.name);
      if (entry.isDirectory()) walk(absolute);
      else if (entry.name.endsWith('.html')) out.push(absolute);
    }
  };
  walk(directory);
  return out;
}

test('exported HTML internal links and assets resolve under /zerodeck', () => {
  const binary = path.join(repoRoot, '.blood/bin/zerodeck-release');
  assert.ok(existsSync(binary), 'build zerodeck-release before running website dist tests');
  const output = execFileSync(
    binary,
    ['website', 'check-dist', '--dist', distDir, '--repo-root', repoRoot],
    { encoding: 'utf8' },
  );
  assert.match(output, /checked exported HTML links and assets/i);
});

test('exported landing shows the build-from-main command and Blood claims', () => {
  const html = readFileSync(path.join(distDir, 'index.html'), 'utf8');
  assert.ok(html.includes('git clone https://github.com/ygorsimoes/zerodeck.git'));
  assert.ok(html.includes('./scripts/dev'));
  assert.ok(html.includes('no Blood-era ZeroDeck release has been published yet'));
  assert.ok(html.includes('native blood'));
  assert.ok(html.includes('data-testid="install-command"'));
  assert.ok(html.includes('data-testid="search-trigger"'));
  assert.ok(html.includes('data-zd-search-dialog'));
});

test('exported HTML has no published-release or changelog links', () => {
  const files = htmlFiles(distDir);
  assert.ok(files.length > 0, 'the build must contain HTML pages');
  for (const file of files) {
    const relative = path.relative(distDir, file);
    const html = readFileSync(file, 'utf8');
    assert.equal(html.includes('releases/latest'), false, `${relative} links to releases/latest`);
    assert.equal(html.includes('/changelog/'), false, `${relative} links to /changelog/`);
  }
  assert.equal(existsSync(path.join(distDir, 'changelog')), false);
  const sitemap = readFileSync(path.join(distDir, 'sitemap.xml'), 'utf8');
  assert.equal(sitemap.includes('/changelog/'), false, 'sitemap must not include /changelog/');
  assert.equal(sitemap.includes('/404'), false, 'sitemap must not include the 404 page');
  assert.equal(/\.md</.test(sitemap), false, 'sitemap must not include raw markdown routes');
});

test('exported docs sidebar groups pages in order', () => {
  const html = readFileSync(path.join(distDir, 'docs/index.html'), 'utf8');
  const start = html.indexOf('<div class="zd-sidebar-desktop">');
  assert.notEqual(start, -1, 'docs sidebar must be server-rendered');
  const end = html.indexOf('</div>', html.indexOf('</nav>', start));
  const sidebar = html.slice(start, end);

  assert.match(sidebar, />Documentation</);
  assert.equal(sidebar.includes('>Overview<'), false);

  const orderedMarkers = [
    '>Guides<',
    `href="${SITE_BASE}/docs/guides/steamdeck/"`,
    '>Architecture<',
    `href="${SITE_BASE}/docs/contributing/"`,
    `href="${SITE_BASE}/docs/security/"`,
    `href="${SITE_BASE}/docs/release/"`,
  ];
  let previous = -1;
  for (const marker of orderedMarkers) {
    const position = sidebar.indexOf(marker);
    assert.notEqual(position, -1, `sidebar is missing ${marker}`);
    assert.ok(position > previous, `${marker} is out of order in the sidebar`);
    previous = position;
  }

  // The overview entry is the docs index itself: a single active link, never a duplicate.
  assert.equal(
    sidebar.split(`href="${SITE_BASE}/docs/"`).length - 1,
    1,
    'the docs root must appear exactly once in the sidebar',
  );
});

test('landing teaser and benchmarks page render the measured comparison snapshot', () => {
  const landing = readFileSync(path.join(distDir, 'index.html'), 'utf8');
  const teaser = landing.match(/<section id="benchmarks"[\s\S]*?<\/section>/)?.[0] ?? '';
  assert.ok(teaser.includes('zd-bench-teaser-line'));
  assert.match(teaser, /× smaller binary/);
  assert.match(teaser, /× faster startup/);
  assert.ok(teaser.includes('Decky Loader v4.0.0'));
  assert.ok(teaser.includes('href="/zerodeck/benchmarks/"'));

  const benchmarks = readFileSync(path.join(distDir, 'benchmarks/index.html'), 'utf8');
  assert.ok(benchmarks.includes('ZeroDeck vs <span class="zd-nowrap">Decky Loader v4.0.0</span>'));
  assert.match(
    benchmarks,
    /Decky Loader is <strong>\d+\.\d{2}×<\/strong> faster on raw throughput/,
  );
  assert.ok(benchmarks.includes('data-stat="startup"'));
  assert.ok(benchmarks.includes('data-stat="size"'));
  assert.ok(benchmarks.includes('data-stat="memory"'));
  assert.ok(benchmarks.includes('data-stat="throughput"'));
  assert.ok(benchmarks.includes('data-player="zerodeck"'));
  assert.ok(benchmarks.includes('data-player="decky"'));
  assert.ok(benchmarks.includes('zd-bench-stat-block--loss'));
  assert.ok(benchmarks.includes('zd-bench-stat-head'));
  assert.ok(benchmarks.includes('DECKY FASTER'));
  assert.ok(benchmarks.includes('2,778.39&nbsp;req/s'));
  assert.ok(benchmarks.includes('5,906.65&nbsp;req/s'));
  assert.ok(benchmarks.includes('zd-bench-cred'));
  assert.ok(existsSync(path.join(distDir, 'benchmarks/latest.json')));
});

test('docs overview title does not repeat the ZeroDeck brand', () => {
  const html = readFileSync(path.join(distDir, 'docs/index.html'), 'utf8');
  assert.match(html, /<title>ZeroDeck documentation<\/title>/);
  assert.equal(html.includes('<title>ZeroDeck documentation — ZeroDeck</title>'), false);
});

test('docs pages have unique, non-empty meta descriptions', () => {
  const files = htmlFiles(path.join(distDir, 'docs'));
  assert.ok(files.length > 0, 'the docs build must contain HTML pages');

  const descriptions = new Map<string, string[]>();
  for (const file of files) {
    const html = readFileSync(file, 'utf8');
    const match = /<meta name="description" content="([^"]*)"/.exec(html);
    const description = match?.[1]?.trim() ?? '';
    assert.ok(description.length > 0, `${path.relative(distDir, file)} has no description`);
    const relative = path.relative(distDir, file);
    descriptions.set(description, [...(descriptions.get(description) ?? []), relative]);
  }
  const duplicates = [...descriptions.entries()].filter(([, pages]) => pages.length > 1);
  assert.deepEqual(
    duplicates.map(([description, pages]) => ({ description, pages })),
    [],
    'docs meta descriptions must be unique per page',
  );
});

test('social and touch icons are real PNGs with expected dimensions', () => {
  const pngSize = (name: string) => {
    const bytes = readFileSync(path.join(repoRoot, 'docs/assets', name));
    assert.equal(bytes.subarray(1, 4).toString('ascii'), 'PNG');
    return { width: bytes.readUInt32BE(16), height: bytes.readUInt32BE(20) };
  };
  assert.deepEqual(pngSize('og-image.png'), { width: 1200, height: 630 });
  assert.deepEqual(pngSize('apple-touch-icon.png'), { width: 180, height: 180 });
  assert.deepEqual(pngSize('favicon-32x32.png'), { width: 32, height: 32 });
});

test('every exported page references hashed icon and social image assets that exist', () => {
  const assetsDir = path.join(distDir, 'assets');
  const attrsOf = (tag: string): Record<string, string> =>
    Object.fromEntries(
      [...tag.matchAll(/([a-zA-Z_:][\w:.-]*)="([^"]*)"/g)].map((match) => [match[1], match[2]]),
    );
  const expectHashedAsset = (relative: string, kind: string, href: string | undefined) => {
    assert.ok(href, `${relative} is missing the ${kind} href`);
    const url = new URL(href, `https://example.invalid${SITE_BASE}/`);
    const [stem, ext] = kind.split('.');
    const match = new RegExp(`^${SITE_BASE}/assets/${stem}\\.[0-9a-f]{12}\\.${ext}$`).exec(
      url.pathname,
    );
    assert.ok(
      match,
      `${relative} ${kind} must use a content-hashed asset URL, got ${url.pathname}`,
    );
    const assetFile = path.join(assetsDir, path.basename(url.pathname));
    assert.ok(existsSync(assetFile), `${relative} references missing asset ${url.pathname}`);
  };

  const files = htmlFiles(distDir);
  assert.ok(files.length > 0, 'the exported site must contain HTML pages');
  for (const file of files) {
    const html = readFileSync(file, 'utf8');
    const relative = path.relative(distDir, file).split(path.sep).join('/');
    const links = [...html.matchAll(/<link\b[^>]*>/gi)].map((match) => attrsOf(match[0]));
    const metas = [...html.matchAll(/<meta\b[^>]*>/gi)].map((match) => attrsOf(match[0]));

    const iconLinks = links.filter((link) => link.rel === 'icon');
    const svgIcons = iconLinks.filter((link) => link.type === 'image/svg+xml');
    const pngIcons = iconLinks.filter((link) => link.type === 'image/png');
    const appleIcons = links.filter((link) => link.rel === 'apple-touch-icon');
    assert.equal(svgIcons.length, 1, `${relative} must have one SVG icon link`);
    assert.equal(pngIcons.length, 1, `${relative} must have one PNG icon link`);
    assert.equal(appleIcons.length, 1, `${relative} must have one apple-touch-icon link`);

    expectHashedAsset(relative, 'logo.svg', svgIcons[0]?.href);
    expectHashedAsset(relative, 'favicon-32x32.png', pngIcons[0]?.href);
    expectHashedAsset(relative, 'apple-touch-icon.png', appleIcons[0]?.href);

    const ogImage = metas.find((meta) => meta.property === 'og:image')?.content;
    const twitterImage = metas.find((meta) => meta.name === 'twitter:image')?.content;
    assert.ok(ogImage, `${relative} is missing og:image`);
    assert.equal(twitterImage, ogImage, `${relative} twitter:image must match og:image`);
    const imagePath = new URL(ogImage).pathname;
    assert.match(imagePath, /^\/zerodeck\/assets\/og-image\.[0-9a-f]{12}\.png$/);
    assert.ok(existsSync(path.join(assetsDir, path.basename(imagePath))));
  }
});
