import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { type TestContext, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { collectDistIssues, defaultDistDir, SITE_BASE } from '../scripts/check-dist.mjs';
import { readBloodToolchain } from '../src/lib/blood-version.ts';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

function makeDist(t: TestContext, files: Record<string, string>) {
  const dist = mkdtempSync(path.join(tmpdir(), 'zerodeck-dist-'));
  t.after(() => rmSync(dist, { recursive: true, force: true }));
  for (const [relative, content] of Object.entries(files)) {
    const file = path.join(dist, relative);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, content, 'utf8');
  }
  return dist;
}

test('exported HTML internal links and assets resolve under /zerodeck', () => {
  const issues = collectDistIssues();
  assert.deepEqual(issues, []);
});

test('exported landing shows the Blood toolchain version from workspace.blood', () => {
  const html = readFileSync(path.join(defaultDistDir, 'index.html'), 'utf8');
  assert.ok(html.includes(`Blood ${readBloodToolchain()}`));
});

test('exported HTML has no published-release or changelog links', () => {
  const htmlFiles: string[] = [];
  const walk = (directory: string): void => {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const absolute = path.join(directory, entry.name);
      if (entry.isDirectory()) walk(absolute);
      else if (entry.name.endsWith('.html')) htmlFiles.push(absolute);
    }
  };
  walk(defaultDistDir);
  assert.ok(htmlFiles.length > 0, 'the build must contain HTML pages');
  for (const file of htmlFiles) {
    const relative = path.relative(defaultDistDir, file);
    const html = readFileSync(file, 'utf8');
    assert.equal(html.includes('releases/latest'), false, `${relative} links to releases/latest`);
    assert.equal(html.includes('/changelog/'), false, `${relative} links to /changelog/`);
  }
  assert.equal(existsSync(path.join(defaultDistDir, 'changelog')), false);
  const sitemap = readFileSync(path.join(defaultDistDir, 'sitemap-0.xml'), 'utf8');
  assert.equal(sitemap.includes('/changelog/'), false, 'sitemap must not include /changelog/');
});

test('exported docs sidebar groups pages in order and keeps Download reachable', () => {
  const html = readFileSync(path.join(defaultDistDir, 'docs/index.html'), 'utf8');
  const start = html.indexOf('id="nd-sidebar"');
  assert.notEqual(start, -1, 'docs sidebar must be server-rendered');
  const end = html.indexOf('</aside>', start);
  const sidebar = html.slice(start, end);

  assert.match(sidebar, />Documentation</);
  assert.ok(sidebar.includes(`href="${SITE_BASE}/download/"`), 'docs sidebar must link Download');
  assert.match(sidebar, />Download</);

  const orderedMarkers = [
    'fd-page-tree-item-name">Guides',
    `href="${SITE_BASE}/docs/guides/steamdeck"`,
    `href="${SITE_BASE}/docs/guides/lifecycle-stabilization"`,
    'fd-page-tree-item-name">Architecture',
    `href="${SITE_BASE}/docs/contributing"`,
    `href="${SITE_BASE}/docs/security"`,
    `href="${SITE_BASE}/docs/release"`,
  ];
  let previous = -1;
  for (const marker of orderedMarkers) {
    const position = sidebar.indexOf(marker);
    assert.notEqual(position, -1, `sidebar is missing ${marker}`);
    assert.ok(position > previous, `${marker} is out of order in the sidebar`);
    previous = position;
  }

  // The overview entry is the docs index itself: a single active link, never a duplicate.
  assert.equal(sidebar.includes('fd-page-tree-item-name">Overview'), false);
  assert.equal(
    sidebar.split(`href="${SITE_BASE}/docs/"`).length - 1,
    1,
    'the docs root must appear exactly once in the sidebar',
  );
});

test('docs overview title does not repeat the ZeroDeck brand', () => {
  const html = readFileSync(path.join(defaultDistDir, 'docs/index.html'), 'utf8');
  assert.match(html, /<title>ZeroDeck documentation<\/title>/);
  assert.equal(html.includes('<title>ZeroDeck documentation — ZeroDeck</title>'), false);
});

test('same-page fragments match ids and external or self fragments are ignored', (t) => {
  const dist = makeDist(t, {
    'index.html': [
      '<a href="#start">Start</a>',
      '<a href="#caf%C3%A9">Cafe</a>',
      '<a href="#">Top</a>',
      '<a href="https://example.com/#missing">External</a>',
      '<a href="//example.com/#missing">Protocol relative</a>',
      '<section id="start"></section>',
      '<section id="café"></section>',
    ].join(''),
  });
  assert.deepEqual(collectDistIssues(dist), []);
});

test('missing same-page fragments are reported', (t) => {
  const dist = makeDist(t, {
    'index.html': '<a href="#missing">Missing</a><section id="present"></section>',
  });
  const issues = collectDistIssues(dist);
  assert.equal(issues.length, 1);
  const [issue] = issues;
  assert.ok(issue);
  assert.match(issue, /same-page fragment "#missing"/);
});

test('cross-page fragments match ids and decode entities', (t) => {
  const dist = makeDist(t, {
    'index.html': [
      '<a href="/zerodeck/docs/#start-here">Start</a>',
      '<a href="/zerodeck/docs/#a&amp;b">Entities</a>',
    ].join(''),
    'docs/index.html': '<h2 id="start-here"></h2><h2 id="a&amp;b"></h2>',
  });
  assert.deepEqual(collectDistIssues(dist), []);
});

test('missing cross-page fragments are reported', (t) => {
  const dist = makeDist(t, {
    'index.html': '<a href="/zerodeck/docs/#missing-anchor">Missing</a>',
    'docs/index.html': '<h2 id="present"></h2>',
  });
  const issues = collectDistIssues(dist);
  assert.equal(issues.length, 1);
  const [issue] = issues;
  assert.ok(issue);
  assert.match(issue, /cross-page fragment "\/zerodeck\/docs\/#missing-anchor"/);
  assert.match(issue, /docs\/index\.html/);
});

test('docs pages have unique, non-empty meta descriptions', () => {
  const docsDir = path.join(defaultDistDir, 'docs');
  const htmlFiles: string[] = [];
  const walk = (directory: string): void => {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const absolute = path.join(directory, entry.name);
      if (entry.isDirectory()) walk(absolute);
      else if (entry.name.endsWith('.html')) htmlFiles.push(absolute);
    }
  };
  walk(docsDir);
  assert.ok(htmlFiles.length > 0, 'the docs build must contain HTML pages');

  const descriptions = new Map<string, string[]>();
  for (const file of htmlFiles) {
    const html = readFileSync(file, 'utf8');
    const match = /<meta name="description" content="([^"]*)"/.exec(html);
    const description = match?.[1]?.trim() ?? '';
    assert.ok(description.length > 0, `${path.relative(defaultDistDir, file)} has no description`);
    const relative = path.relative(defaultDistDir, file);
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

test('every exported page cache-busts icon and social image URLs by content hash', () => {
  const assetsDir = path.join(repoRoot, 'website/public/docs/assets');
  const assetHash = (name: string) =>
    createHash('sha256')
      .update(readFileSync(path.join(assetsDir, name)))
      .digest('hex')
      .slice(0, 8);
  const expected = {
    'logo.svg': assetHash('logo.svg'),
    'favicon-32x32.png': assetHash('favicon-32x32.png'),
    'apple-touch-icon.png': assetHash('apple-touch-icon.png'),
    'og-image.png': assetHash('og-image.png'),
  };
  const attrsOf = (tag: string): Record<string, string> =>
    Object.fromEntries(
      [...tag.matchAll(/([a-zA-Z_:][\w:.-]*)="([^"]*)"/g)].map((match) => [match[1], match[2]]),
    );

  const htmlFiles: string[] = [];
  const walk = (directory: string): void => {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const absolute = path.join(directory, entry.name);
      if (entry.isDirectory()) walk(absolute);
      else if (entry.name.endsWith('.html')) htmlFiles.push(absolute);
    }
  };
  walk(defaultDistDir);
  assert.ok(htmlFiles.length > 0, 'the exported site must contain HTML pages');

  for (const file of htmlFiles) {
    const html = readFileSync(file, 'utf8');
    const relative = path.relative(defaultDistDir, file).split(path.sep).join('/');
    const links = [...html.matchAll(/<link\b[^>]*>/gi)].map((match) => attrsOf(match[0]));
    const metas = [...html.matchAll(/<meta\b[^>]*>/gi)].map((match) => attrsOf(match[0]));

    const iconLinks = links.filter((link) => link.rel === 'icon');
    const svgIcons = iconLinks.filter((link) => link.type === 'image/svg+xml');
    const pngIcons = iconLinks.filter((link) => link.type === 'image/png');
    const appleIcons = links.filter((link) => link.rel === 'apple-touch-icon');
    assert.equal(svgIcons.length, 1, `${relative} must have one SVG icon link`);
    assert.equal(pngIcons.length, 1, `${relative} must have one PNG icon link`);
    assert.equal(appleIcons.length, 1, `${relative} must have one apple-touch-icon link`);

    const checks: [string, string | undefined][] = [
      ['logo.svg', svgIcons[0]?.href],
      ['favicon-32x32.png', pngIcons[0]?.href],
      ['apple-touch-icon.png', appleIcons[0]?.href],
    ];
    for (const [name, href] of checks) {
      assert.ok(href, `${relative} is missing the ${name} href`);
      const url = new URL(href, `https://example.invalid${SITE_BASE}/`);
      assert.equal(url.pathname, `${SITE_BASE}/docs/assets/${name}`, `${relative} ${name} path`);
      assert.equal(
        url.searchParams.get('v'),
        expected[name as keyof typeof expected],
        `${relative} ${name} cache-busting hash`,
      );
    }

    const ogImage = metas.find((meta) => meta.property === 'og:image')?.content;
    const twitterImage = metas.find((meta) => meta.name === 'twitter:image')?.content;
    assert.ok(ogImage, `${relative} is missing og:image`);
    assert.equal(twitterImage, ogImage, `${relative} twitter:image must match og:image`);
    const imageUrl = new URL(ogImage);
    assert.equal(imageUrl.pathname, `${SITE_BASE}/docs/assets/og-image.png`);
    assert.equal(imageUrl.searchParams.get('v'), expected['og-image.png']);
  }
});
