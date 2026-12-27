import assert from 'node:assert/strict';
import { test } from 'node:test';
import { renderMarkdown } from '../src/lib/markdown.ts';

test('renderMarkdown renders headings, lists, links, code and escapes HTML', () => {
  const html = renderMarkdown(
    [
      '# Title',
      '',
      '## Section `one`',
      '',
      'Intro with **bold**, `code` and [a link](docs/guide.md).',
      '',
      '- first item',
      '  continued',
      '  - nested item',
      '- second item',
      '',
      '```sh',
      'echo <hi>',
      '```',
    ].join('\n'),
    {
      skipFirstH1: true,
      resolveLink: (url) =>
        url.endsWith('.md') ? `https://github.com/example/repo/blob/main/${url}` : url,
    },
  );

  assert.equal(html.includes('<h1'), false);
  assert.match(html, /<h2 id="section-one">Section <code>one<\/code><\/h2>/);
  assert.match(html, /<strong>bold<\/strong>/);
  assert.match(html, /<code>code<\/code>/);
  assert.match(html, /href="https:\/\/github\.com\/example\/repo\/blob\/main\/docs\/guide\.md"/);
  assert.match(
    html,
    /<ul><li>first item continued<ul><li>nested item<\/li><\/ul><\/li><li>second item<\/li><\/ul>/,
  );
  assert.match(html, /<pre tabindex="0"><code>echo &lt;hi&gt;<\/code><\/pre>/);
  assert.equal(html.includes('<script>'), false);
});

test('renderMarkdown keeps inline HTML escaped and deduplicates heading ids', () => {
  const html = renderMarkdown('## Same\n\n## Same\n\n<script>alert(1)</script>');
  assert.match(html, /id="same"/);
  assert.match(html, /id="same-2"/);
  assert.equal(html.includes('<script>'), false);
  assert.match(html, /&lt;script&gt;alert\(1\)&lt;\/script&gt;/);
});

test('renderMarkdown drops links with unsafe URL schemes', () => {
  const html = renderMarkdown(
    [
      '[script](javascript:alert)',
      '[data](data:text/html;base64,PHNjcmlwdD4=)',
      '[safe](https://example.com/path)',
      '[mail](mailto:security@example.com)',
      '[anchor](#section)',
      '[local](/zerodeck/docs/)',
      '[relative](docs/guide.md)',
    ].join('\n\n'),
  );
  assert.equal(html.includes('javascript:'), false);
  assert.equal(html.includes('data:text/html'), false);
  assert.match(html, /<p>script<\/p>/);
  assert.match(html, /<p>data<\/p>/);
  assert.match(html, /href="https:\/\/example\.com\/path"/);
  assert.match(html, /href="mailto:security@example\.com"/);
  assert.match(html, /href="#section"/);
  assert.match(html, /href="\/zerodeck\/docs\/"/);
  assert.match(html, /href="docs\/guide\.md"/);
});

test('renderMarkdown drops the brackets around the Unreleased heading', () => {
  const html = renderMarkdown('## [Unreleased]\n\n- item');
  assert.match(html, /<h2 id="unreleased">Unreleased<\/h2>/);
  assert.equal(html.includes('[Unreleased]'), false);
});

test('renderMarkdown keeps linked release headings as links', () => {
  const html = renderMarkdown('## [0.1.7](https://example.com/compare/v0.1.6...v0.1.7)');
  assert.match(html, /<h2 id="017">/);
  assert.match(
    html,
    /<a href="https:\/\/example\.com\/compare\/v0\.1\.6\.\.\.v0\.1\.7" rel="noopener noreferrer">0\.1\.7<\/a>/,
  );
});
