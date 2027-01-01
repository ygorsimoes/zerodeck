import assert from 'node:assert/strict';
import { test } from 'vite-plus/test';

import { UI_CSS } from '../../src/ui/styles.ts';

/**
 * WCAG 2.1 contrast ratios for the semantic token pairs, rounded to two decimals:
 * - text #c6d4df on bg #1b2838: 9.87
 * - text #c6d4df on surface #2a475e: 6.42
 * - text #c6d4df on surface-hover #32516a: 5.51
 * - muted #b0c2d2 on bg #1b2838: 8.17
 * - muted #b0c2d2 on surface #2a475e: 5.32
 * - muted #b0c2d2 on surface-hover #32516a: 4.56
 * - on-accent #ffffff on accent #1b6fa8: 5.40 (old #ffffff on #1a9fff was 2.82)
 * - on-accent #ffffff on accent-hover #2574a9: 5.06
 * - on-danger #ffffff on danger #b33a3a: 5.86
 * - danger-text #ffb3b3 on bg #1b2838: 8.78
 * - focus #66c0f4 on bg #1b2838: 7.40
 */
function token(name: string): string {
  const match = UI_CSS.match(new RegExp(`--zd-${name}:\\s*(#[0-9a-fA-F]{6});`));
  assert.ok(match?.[1], `missing token --zd-${name}`);
  return match[1];
}

function channel(value: string, offset: number): number {
  const raw = Number.parseInt(value.slice(offset, offset + 2), 16) / 255;
  return raw <= 0.03928 ? raw / 12.92 : ((raw + 0.055) / 1.055) ** 2.4;
}

function luminance(hex: string): number {
  const value = hex.replace('#', '');
  return 0.2126 * channel(value, 0) + 0.7152 * channel(value, 2) + 0.0722 * channel(value, 4);
}

function contrast(foreground: string, background: string): number {
  const foregroundLuminance = luminance(foreground);
  const backgroundLuminance = luminance(background);
  const light = Math.max(foregroundLuminance, backgroundLuminance);
  const dark = Math.min(foregroundLuminance, backgroundLuminance);
  return Math.round(((light + 0.05) / (dark + 0.05)) * 100) / 100;
}

test('semantic color tokens keep WCAG AA contrast for text and controls', () => {
  const pairs: Array<[string, string, number]> = [
    ['color-text', 'color-bg', 9.87],
    ['color-text', 'color-surface', 6.42],
    ['color-text', 'color-surface-hover', 5.51],
    ['color-text-muted', 'color-bg', 8.17],
    ['color-text-muted', 'color-surface', 5.32],
    ['color-text-muted', 'color-surface-hover', 4.56],
    ['color-on-accent', 'color-accent', 5.4],
    ['color-on-accent', 'color-accent-hover', 5.06],
    ['color-on-danger', 'color-danger', 5.86],
    ['color-danger-text', 'color-bg', 8.78],
  ];
  for (const [foreground, background, expected] of pairs) {
    const ratio = contrast(token(foreground), token(background));
    assert.equal(ratio, expected, `${foreground} on ${background}`);
    assert.ok(ratio >= 4.5, `${foreground} on ${background} must pass AA normal text`);
  }
  assert.ok(contrast(token('color-focus'), token('color-bg')) >= 3);
  assert.notEqual(token('color-accent').toLowerCase(), '#1a9fff');
});

test('tokens cover the documented design system surface', () => {
  for (const tokenName of [
    'color-bg',
    'color-surface',
    'color-surface-hover',
    'color-text',
    'color-text-muted',
    'color-accent',
    'color-focus',
    'color-danger',
    'color-ok',
    'color-warn',
    'radius-sm',
    'radius-md',
    'motion-fast',
    'font-family',
  ]) {
    assert.ok(UI_CSS.includes(`--zd-${tokenName}:`), `missing --zd-${tokenName}`);
  }
  for (let step = 1; step <= 6; step += 1) {
    assert.ok(UI_CSS.includes(`--zd-space-${step}:`), `missing --zd-space-${step}`);
  }
  assert.match(UI_CSS, /--zd-control-min-height:\s*44px/);
  assert.match(UI_CSS, /--zd-focus-width:\s*2px/);
  assert.match(UI_CSS, /--zd-focus-offset:\s*2px/);
});

test('stylesheet is scoped, motion-safe and forced-colors aware', () => {
  assert.doesNotMatch(UI_CSS, /:root/);
  assert.doesNotMatch(UI_CSS, /@import/);
  assert.doesNotMatch(UI_CSS, /#1a9fff/i);
  for (const line of UI_CSS.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed.endsWith('{')) continue;
    assert.ok(
      trimmed.startsWith('.zd-ui') || trimmed.startsWith('@media'),
      `unscoped selector: ${trimmed}`,
    );
  }
  assert.match(UI_CSS, /:focus-visible/);
  assert.match(UI_CSS, /@media \(prefers-reduced-motion: reduce\)/);
  assert.match(UI_CSS, /transition: none !important/);
  assert.match(UI_CSS, /@media \(forced-colors: active\)/);
});
