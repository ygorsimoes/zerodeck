import type { ReactNode } from 'react';
import { expect } from 'vite-plus/test';
import { render } from 'vitest-browser-react';

import { UiStyles } from '../../src/ui/index.ts';

type ElementLocator = Parameters<typeof expect.element>[0];

/**
 * Minimal assertion surface for browser tests.
 *
 * The repository keeps `assert`-named checks so the shared `vitest/expect-expect` lint rule
 * recognizes every test; element checks still go through `expect.element` for retryability.
 */
export const assert = {
  ok(value: unknown, message?: string): void {
    if (!value) throw new Error(message ?? 'expected value to be truthy');
  },
  equal<T>(actual: T, expected: T): void {
    expect(actual).toBe(expected);
  },
  deepEqual<T>(actual: T, expected: T): void {
    expect(actual).toEqual(expected);
  },
  async visible(locator: ElementLocator): Promise<void> {
    await expect.element(locator).toBeVisible();
  },
  async attribute(locator: ElementLocator, name: string, value: string): Promise<void> {
    await expect.element(locator).toHaveAttribute(name, value);
  },
};

/** Renders `ui` inside the scoped `.zd-ui` root with the production stylesheet injected. */
export function renderZd(ui: ReactNode) {
  return render(
    <div className="zd-ui">
      <UiStyles />
      {ui}
    </div>,
  );
}

/** Queries a required element inside a rendered container, failing loudly when absent. */
export function requireElement<T extends Element>(container: ParentNode, selector: string): T {
  const element = container.querySelector<T>(selector);
  if (!element) throw new Error(`missing element: ${selector}`);
  return element;
}

/** Reads a resolved CSS custom property from an element's computed style. */
export function cssToken(style: CSSStyleDeclaration, name: string): string {
  const value = style.getPropertyValue(name).trim();
  if (value.length === 0) throw new Error(`missing CSS custom property: ${name}`);
  return value;
}

export interface Rgb {
  r: number;
  g: number;
  b: number;
}

/** Parses hex or `rgb()`/`rgba()` colours returned by computed styles. */
export function parseColor(value: string): Rgb {
  const trimmed = value.trim();
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(trimmed);
  if (hex?.[1]) {
    const raw = hex[1];
    const expanded =
      raw.length === 3
        ? raw
            .split('')
            .map((digit) => `${digit}${digit}`)
            .join('')
        : raw;
    return {
      r: Number.parseInt(expanded.slice(0, 2), 16),
      g: Number.parseInt(expanded.slice(2, 4), 16),
      b: Number.parseInt(expanded.slice(4, 6), 16),
    };
  }
  const rgb = /^rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)/i.exec(trimmed);
  if (rgb?.[1] && rgb[2] && rgb[3]) {
    return { r: Number(rgb[1]), g: Number(rgb[2]), b: Number(rgb[3]) };
  }
  throw new Error(`unsupported computed colour: ${value}`);
}

function linearChannel(value: number): number {
  const channel = value / 255;
  return channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
}

/** WCAG 2.1 relative luminance. */
function relativeLuminance(color: Rgb): number {
  return (
    0.2126 * linearChannel(color.r) +
    0.7152 * linearChannel(color.g) +
    0.0722 * linearChannel(color.b)
  );
}

/** WCAG 2.1 contrast ratio between two opaque colours. */
export function contrastRatio(foreground: Rgb, background: Rgb): number {
  const first = relativeLuminance(foreground);
  const second = relativeLuminance(background);
  const lighter = Math.max(first, second);
  const darker = Math.min(first, second);
  return (lighter + 0.05) / (darker + 0.05);
}
