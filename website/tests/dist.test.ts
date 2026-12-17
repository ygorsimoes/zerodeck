import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { type TestContext, test } from 'node:test';
import { collectDistIssues } from '../scripts/check-dist.mjs';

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
