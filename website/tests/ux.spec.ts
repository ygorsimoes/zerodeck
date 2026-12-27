import { expect, type Locator, type Page, test } from '@playwright/test';

const BASE = '/zerodeck';

async function tabTo(page: Page, selector: string, max = 45): Promise<void> {
  for (let index = 0; index < max; index += 1) {
    await page.keyboard.press('Tab');
    const matched = await page.evaluate((target) => {
      const active = document.activeElement;
      return Boolean(active && (active.matches(target) || active.closest(target)));
    }, selector);
    if (matched) return;
  }
  throw new Error(`Tab never reached ${selector}`);
}

async function expectVisibleFocus(locator: Locator): Promise<void> {
  const style = await locator.evaluate((element) => {
    const computed = getComputedStyle(element);
    return {
      outlineStyle: computed.outlineStyle,
      outlineWidth: Number.parseFloat(computed.outlineWidth || '0'),
      boxShadow: computed.boxShadow,
    };
  });
  expect(style.outlineStyle, 'focused element must have a visible outline').not.toBe('none');
  expect(style.outlineWidth).toBeGreaterThanOrEqual(2);
}

type Rgb = [number, number, number];

function parseColor(value: string): Rgb {
  const hex = value.trim().match(/^#([0-9a-f]{3}|[0-9a-f]{6})$/i);
  if (hex?.[1]) {
    const raw = hex[1];
    const full =
      raw.length === 3
        ? raw
            .split('')
            .map((char) => char + char)
            .join('')
        : raw;
    return [
      Number.parseInt(full.slice(0, 2), 16),
      Number.parseInt(full.slice(2, 4), 16),
      Number.parseInt(full.slice(4, 6), 16),
    ];
  }
  const rgb = value.match(/rgba?\(([^)]+)\)/);
  if (rgb?.[1]) {
    const parts = rgb[1]
      .split(/[,\s/]+/)
      .filter(Boolean)
      .map(Number);
    return [parts[0] ?? 0, parts[1] ?? 0, parts[2] ?? 0];
  }
  throw new Error(`unsupported color value: ${value}`);
}

function luminance(rgb: Rgb): number {
  const channels = rgb.map((channel) => {
    const normalized = channel / 255;
    return normalized <= 0.04045 ? normalized / 12.92 : ((normalized + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * (channels[0] ?? 0) + 0.7152 * (channels[1] ?? 0) + 0.0722 * (channels[2] ?? 0);
}

function contrastRatio(a: string, b: string): number {
  const la = luminance(parseColor(a));
  const lb = luminance(parseColor(b));
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

test.describe('skip link and landmarks', () => {
  const routes = ['/', '/download/', '/changelog/', '/404.html'];

  for (const route of routes) {
    test(`${route} exposes a skip link, one main landmark and top-level navigation`, async ({
      page,
    }) => {
      await page.goto(`${BASE}${route}`);
      await page.keyboard.press('Tab');
      const skip = page.getByRole('link', { name: /^Skip to content$/i });
      await expect(skip).toBeFocused();
      await expect(skip).toBeVisible();
      await expect(skip).toHaveAttribute('href', '#main-content');
      await expect(page.locator('main#main-content')).toHaveCount(1);

      const landmarks = await page.evaluate(() => {
        const header = document.querySelector('body > header');
        const nav = header?.querySelector('nav[aria-label="Main navigation"]');
        return {
          topHeaders: document.querySelectorAll('body > header').length,
          headersInsideMain: document.querySelectorAll('main header').length,
          navsInsideMain: document.querySelectorAll('main nav').length,
          navLinks: Array.from(nav?.querySelectorAll('a') ?? []).map((link) =>
            link.textContent?.trim(),
          ),
          footer: document.querySelectorAll('body > footer').length,
          themeToggle: document.querySelectorAll('body > header [data-zd-theme-toggle]').length,
        };
      });
      expect(landmarks.topHeaders).toBe(1);
      expect(landmarks.headersInsideMain).toBe(0);
      expect(landmarks.navsInsideMain).toBe(0);
      expect(landmarks.footer).toBe(1);
      expect(landmarks.themeToggle).toBe(1);
      expect(landmarks.navLinks).toEqual(
        expect.arrayContaining(['Docs', 'Download', 'Changelog', 'GitHub']),
      );
    });
  }

  test('/docs/ keeps the Fumadocs skip link and a single top-level main landmark', async ({
    page,
  }) => {
    await page.goto(`${BASE}/docs/`);
    await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
    await page.keyboard.press('Tab');
    const skip = page.getByRole('link', { name: /^Skip to Content$/i });
    await expect(skip).toBeFocused();
    await expect(skip).toBeVisible();
    const href = await skip.getAttribute('href');
    expect(href).toBeTruthy();
    expect(await page.locator(href ?? '').count()).toBeGreaterThan(0);
    await expect(page.locator('main')).toHaveCount(1);
    const landmarks = await page.evaluate(() => ({
      headersInsideMain: document.querySelectorAll('main header').length,
      globalNavInsideMain: document.querySelectorAll('main nav[aria-label="Main navigation"]')
        .length,
      changelogLink: document.querySelectorAll('#nd-sidebar a[href="/zerodeck/changelog/"]').length,
      githubLink: Array.from(document.querySelectorAll('#nd-sidebar a[href]')).some((link) =>
        (link.getAttribute('href') ?? '').includes('github.com/ygorsimoes/zerodeck'),
      ),
    }));
    expect(landmarks.headersInsideMain).toBe(0);
    expect(landmarks.globalNavInsideMain).toBe(0);
    expect(landmarks.changelogLink).toBeGreaterThan(0);
    expect(landmarks.githubLink).toBe(true);
  });
});

test('control border and placeholder tokens meet WCAG AA contrast in both themes', async ({
  page,
}) => {
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto(`${BASE}/download/`);
    await page.getByText('PR Preview', { exact: true }).click();

    const result = await page.evaluate(() => {
      const parse = (value: string): [number, number, number] => {
        const hex = value.trim().match(/^#([0-9a-f]{3}|[0-9a-f]{6})$/i);
        if (hex?.[1]) {
          const raw = hex[1];
          const full =
            raw.length === 3
              ? raw
                  .split('')
                  .map((char) => char + char)
                  .join('')
              : raw;
          return [
            Number.parseInt(full.slice(0, 2), 16),
            Number.parseInt(full.slice(2, 4), 16),
            Number.parseInt(full.slice(4, 6), 16),
          ];
        }
        const rgb = value.match(/rgba?\(([^)]+)\)/);
        if (rgb?.[1]) {
          const parts = rgb[1]
            .split(/[,\s/]+/)
            .filter(Boolean)
            .map(Number);
          return [parts[0] ?? 0, parts[1] ?? 0, parts[2] ?? 0];
        }
        return [0, 0, 0];
      };
      const luminance = (rgb: [number, number, number]): number => {
        const channels = rgb.map((channel) => {
          const normalized = channel / 255;
          return normalized <= 0.04045 ? normalized / 12.92 : ((normalized + 0.055) / 1.055) ** 2.4;
        });
        return (
          0.2126 * (channels[0] ?? 0) + 0.7152 * (channels[1] ?? 0) + 0.0722 * (channels[2] ?? 0)
        );
      };
      const ratio = (a: string, b: string): number => {
        const la = luminance(parse(a));
        const lb = luminance(parse(b));
        return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
      };

      const rootStyle = getComputedStyle(document.documentElement);
      const token = (name: string) => rootStyle.getPropertyValue(name).trim();
      const tokens = {
        bg: token('--color-fd-background'),
        card: token('--color-fd-card'),
        muted: token('--color-fd-muted'),
        fg: token('--color-fd-foreground'),
        mutefg: token('--color-fd-muted-foreground'),
        primary: token('--color-fd-primary'),
        accent: token('--color-fd-accent'),
        border: token('--color-fd-control-border'),
        ring: token('--color-fd-ring'),
      };
      const input = document.querySelector<HTMLInputElement>('input[data-install-input="pr"]');
      const checkbox = document.querySelector<HTMLInputElement>('input[data-install-input="full"]');
      const unselected = document.querySelector<HTMLElement>('.zd-choice[data-selected="false"]');
      const inputStyle = input ? getComputedStyle(input) : null;
      const checkboxStyle = checkbox ? getComputedStyle(checkbox) : null;
      const cardStyle = unselected ? getComputedStyle(unselected) : null;
      const placeholder = input ? getComputedStyle(input, '::placeholder').color : '';
      const inputBg = inputStyle?.backgroundColor ?? '';
      const ratios = {
        borderOnBg: ratio(tokens.border, tokens.bg),
        borderOnCard: ratio(tokens.border, tokens.card),
        borderOnMuted: ratio(tokens.border, tokens.muted),
        borderOnAccent: ratio(tokens.border, tokens.accent),
        inputBorderOnBg: inputStyle ? ratio(inputStyle.borderTopColor, tokens.bg) : 0,
        checkboxBorderOnBg: checkboxStyle ? ratio(checkboxStyle.borderTopColor, tokens.bg) : 0,
        cardBorderOnCard: cardStyle ? ratio(cardStyle.borderTopColor, tokens.card) : 0,
        placeholderOnInput: ratio(placeholder, inputBg),
        fgOnBg: ratio(tokens.fg, tokens.bg),
        fgOnCard: ratio(tokens.fg, tokens.card),
        mutedOnBg: ratio(tokens.mutefg, tokens.bg),
        mutedOnCard: ratio(tokens.mutefg, tokens.card),
        mutedOnMuted: ratio(tokens.mutefg, tokens.muted),
        primaryOnBg: ratio(tokens.primary, tokens.bg),
        ringOnBg: ratio(tokens.ring, tokens.bg),
      };
      return {
        dark: document.documentElement.classList.contains('dark'),
        tokenBorder: tokens.border,
        inputBorder: inputStyle?.borderTopColor ?? '',
        cardBorder: cardStyle?.borderTopColor ?? '',
        ratios,
      };
    });

    expect(result.dark).toBe(scheme === 'dark');
    expect(result.ratios.borderOnBg).toBeGreaterThanOrEqual(3);
    expect(result.ratios.borderOnCard).toBeGreaterThanOrEqual(3);
    expect(result.ratios.borderOnMuted).toBeGreaterThanOrEqual(3);
    expect(result.ratios.borderOnAccent).toBeGreaterThanOrEqual(3);
    expect(result.ratios.inputBorderOnBg).toBeGreaterThanOrEqual(3);
    expect(result.ratios.checkboxBorderOnBg).toBeGreaterThanOrEqual(3);
    expect(result.ratios.cardBorderOnCard).toBeGreaterThanOrEqual(3);
    expect(result.ratios.placeholderOnInput).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.fgOnBg).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.fgOnCard).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.mutedOnBg).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.mutedOnCard).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.mutedOnMuted).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.primaryOnBg).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.ringOnBg).toBeGreaterThanOrEqual(3);

    await page.goto(`${BASE}/`);
    const landingBorders = await page.evaluate(() => {
      const root = getComputedStyle(document.documentElement);
      const token = (name: string) => root.getPropertyValue(name).trim();
      const secondary = document.querySelector<HTMLElement>('.zd-button-secondary');
      const copy = document.querySelector<HTMLElement>('.zd-copy-button');
      return {
        bg: token('--color-fd-background'),
        codeBg: token('--zd-code-bg'),
        secondaryBorder: secondary ? getComputedStyle(secondary).borderTopColor : '',
        copyBorder: copy ? getComputedStyle(copy).borderTopColor : '',
      };
    });
    expect(landingBorders.secondaryBorder).not.toBe('');
    expect(landingBorders.copyBorder).not.toBe('');
    expect(contrastRatio(landingBorders.secondaryBorder, landingBorders.bg)).toBeGreaterThanOrEqual(
      3,
    );
    expect(contrastRatio(landingBorders.copyBorder, landingBorders.codeBg)).toBeGreaterThanOrEqual(
      3,
    );

    await page.goto(`${BASE}/docs/architecture/wire-protocol/`);
    await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
    const docsBorders = await page.evaluate(() => {
      const root = getComputedStyle(document.documentElement);
      const source = document.querySelector<HTMLElement>('.zd-docs-source');
      return {
        card: root.getPropertyValue('--color-fd-card').trim(),
        sourceBorder: source ? getComputedStyle(source).borderTopColor : '',
      };
    });
    expect(docsBorders.sourceBorder).not.toBe('');
    expect(contrastRatio(docsBorders.sourceBorder, docsBorders.card)).toBeGreaterThanOrEqual(3);
  }
});

test('download selector shows keyboard focus, non-color selection and 44px touch targets', async ({
  page,
}) => {
  await page.goto(`${BASE}/download/`);

  await tabTo(page, 'input[name="install-mode"]:checked');
  const selectedLabel = page.locator('[data-install-choice="stable"]');
  await expectVisibleFocus(selectedLabel);
  await expect(selectedLabel).toHaveAttribute('data-selected', 'true');
  const checkOpacities = await page.evaluate(() => ({
    selected: getComputedStyle(
      document.querySelector('[data-install-choice="stable"] .zd-choice-check svg') as Element,
    ).opacity,
    unselected: getComputedStyle(
      document.querySelector('[data-install-choice="version"] .zd-choice-check svg') as Element,
    ).opacity,
  }));
  expect(checkOpacities.selected).toBe('1');
  expect(checkOpacities.unselected).toBe('0');

  await page.keyboard.press('ArrowRight');
  await expect(page.locator('[data-install-choice="beta"]')).toHaveAttribute(
    'data-selected',
    'true',
  );
  await expect(page.locator('[data-install-choice="stable"]')).toHaveAttribute(
    'data-selected',
    'false',
  );
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('[data-install-choice="preview"]')).toHaveAttribute(
    'data-selected',
    'true',
  );
  await expect(page.locator('[data-install-fields="preview"]')).toBeVisible();

  await page.keyboard.press('Tab');
  const prInput = page.getByLabel('Pull request number');
  await expect(prInput).toBeFocused();
  await expectVisibleFocus(prInput);
  await prInput.fill('123');
  await page.keyboard.press('Tab');
  const checkbox = page.getByLabel('Full preview');
  await expect(checkbox).toBeFocused();
  await expectVisibleFocus(checkbox);
  await tabTo(page, '[data-install-copy]');
  await expectVisibleFocus(page.locator('[data-install-copy]'));
  await tabTo(page, '.zd-outline-action');
  await expectVisibleFocus(page.locator('.zd-outline-action'));

  const smallTargets = await page.evaluate(() => {
    const issues: string[] = [];
    for (const element of document.querySelectorAll<HTMLElement>(
      'a, button, input, select, textarea',
    )) {
      if (element.closest('.sr-only') || element.matches('input.sr-only')) continue;
      if (element.matches('.zd-skip-link:not(:focus)')) continue;
      const style = getComputedStyle(element);
      if (style.display === 'none' || style.visibility === 'hidden') continue;
      // WCAG 2.5.8 exempts links that flow inline inside a block of text.
      if (element.tagName === 'A' && style.display === 'inline') continue;
      const rect = element.getBoundingClientRect();
      if (rect.width === 0 || rect.height === 0) continue;
      if (rect.width < 24 || rect.height < 24) {
        issues.push(
          `${element.tagName} "${(element.textContent ?? '').trim().slice(0, 24)}" ${Math.round(rect.width)}x${Math.round(rect.height)}`,
        );
      }
    }
    return issues;
  });
  expect(smallTargets).toEqual([]);

  const mainTargets = await page.evaluate(() => {
    const selectors = [
      'header nav[aria-label="Main navigation"] a',
      '[data-zd-theme-toggle]',
      '[data-install-copy]',
      '.zd-outline-action',
      'body > footer a',
      '.zd-choice',
    ];
    const issues: string[] = [];
    for (const selector of selectors) {
      for (const element of document.querySelectorAll<HTMLElement>(selector)) {
        const rect = element.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) continue;
        if (rect.height < 44) {
          issues.push(`${selector} height ${Math.round(rect.height)}`);
        }
      }
    }
    return issues;
  });
  expect(mainTargets).toEqual([]);
});

test('copy failure on /download is announced and leaves the command selectable', async ({
  page,
}) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: () => Promise.reject(new Error('clipboard denied')) },
    });
    Document.prototype.execCommand = () => false;
  });
  const pageErrors: string[] = [];
  page.on('pageerror', (error) => pageErrors.push(error.message));
  await page.goto(`${BASE}/download/`);
  await page.getByRole('button', { name: /Copy installation command/i }).click();
  const status = page.locator('[data-install-status]');
  await expect(status).toHaveAttribute('role', 'status');
  await expect(status).toHaveAttribute('aria-live', 'polite');
  await expect(status).toContainText(/Copy failed/i);
  const command = page.getByTestId('install-command');
  await expect(command).toBeVisible();
  await expect(command).toHaveAttribute('tabindex', '0');
  const selected = await page.evaluate(() => (window.getSelection()?.toString() ?? '').trim());
  expect(selected.length).toBeGreaterThan(0);
  expect(pageErrors).toEqual([]);
});

test('copy success on /download reports status and resets after the timer', async ({
  page,
  context,
}) => {
  await page.goto(`${BASE}/download/`);
  const origin = new URL(page.url()).origin;
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin });
  const button = page.locator('[data-install-copy]');
  await button.click();
  await expect(button).toHaveText('Copied');
  await expect(page.locator('[data-install-status]')).toContainText(/copied to clipboard/i);
  const command = (await page.getByTestId('install-command').innerText()).trim();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(command);
  await expect(button).toHaveText('Copy installation command', { timeout: 4000 });
  await expect(page.locator('[data-install-status]')).toHaveText('');
});

test('prefers-reduced-motion disables smooth scrolling and hover transforms', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto(`${BASE}/`);
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).scrollBehavior)).toBe(
    'auto',
  );
  const button = page.getByRole('link', { name: 'Get started' });
  await button.hover();
  const buttonStyle = await button.evaluate((element) => {
    const style = getComputedStyle(element);
    return { transform: style.transform, transition: style.transitionDuration };
  });
  expect(buttonStyle.transform).toBe('none');
  expect(buttonStyle.transition).toBe('0s');

  await page.goto(`${BASE}/docs/architecture/wire-protocol/`);
  const pagination = page.locator('.zd-pagination a').first();
  await pagination.hover();
  const paginationStyle = await pagination.evaluate((element) => {
    const style = getComputedStyle(element);
    return { transform: style.transform, transition: style.transitionDuration };
  });
  expect(paginationStyle.transform).toBe('none');
  expect(paginationStyle.transition).toBe('0s');
});

test.describe('320px and 360px overflow', () => {
  const routes = ['/', '/download/', '/changelog/', '/docs/', '/docs/architecture/wire-protocol/'];

  for (const width of [320, 360]) {
    test(`no horizontal overflow at ${width}px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 740 });
      for (const route of routes) {
        await page.goto(`${BASE}${route}`);
        const overflow = await page.evaluate(
          () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
        );
        expect(overflow, `${route} at ${width}px`).toBeLessThanOrEqual(0);
      }
      await page.goto(`${BASE}/docs/architecture/wire-protocol/`);
      const scrollables = await page.evaluate(() => {
        const body = document.querySelector<HTMLElement>('.zd-docs-body');
        if (!body) throw new Error('missing .zd-docs-body');
        const wrappers = Array.from(body.querySelectorAll<HTMLElement>('div, figure, pre')).filter(
          (element) => {
            const wrapsTable = element.querySelector(':scope > table') !== null;
            const wrapsPre =
              element.querySelector(':scope > pre') !== null || element.matches('pre');
            const shikiViewport = element.matches('figure.shiki > div');
            if (!wrapsTable && !wrapsPre && !shikiViewport) return false;
            const style = getComputedStyle(element);
            return style.overflowX === 'auto' || style.overflowX === 'scroll';
          },
        );
        const overflowing = wrappers.filter((element) => element.scrollWidth > element.clientWidth);
        return {
          overflowing: overflowing.length,
          missingTabindex: overflowing
            .filter((element) => element.getAttribute('tabindex') !== '0')
            .map((element) => `${element.tagName}.${element.className}`),
        };
      });
      expect(
        scrollables.overflowing,
        `${width}px docs must contain an overflowing wrapper`,
      ).toBeGreaterThan(0);
      expect(
        scrollables.missingTabindex,
        `${width}px overflowing wrappers need tabindex="0"`,
      ).toEqual([]);
      await page.goto(`${BASE}/download/`);
      await expect(page.getByTestId('install-command')).toHaveAttribute('tabindex', '0');
    });
  }
});

test('theme applies from system preference, persists across pages and exposes theme-color', async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`${BASE}/`);
  await expect(page.locator('html')).toHaveClass(/dark/);
  const background = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  expect(background).toBe('rgb(10, 5, 7)');
  const themeColors = await page.locator('meta[name="theme-color"]').evaluateAll((metas) =>
    metas.map((meta) => ({
      media: meta.getAttribute('media'),
      content: meta.getAttribute('content'),
    })),
  );
  expect(themeColors).toEqual(
    expect.arrayContaining([
      { media: '(prefers-color-scheme: light)', content: '#fdf7f7' },
      { media: '(prefers-color-scheme: dark)', content: '#0a0507' },
    ]),
  );

  await page.goto(`${BASE}/docs/`);
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  await expect(page.locator('html')).toHaveClass(/dark/);
  const toggle = page.locator('[data-theme-toggle]').first();
  const before = await page.locator('html').getAttribute('class');
  await toggle.click();
  await expect.poll(() => page.locator('html').getAttribute('class')).not.toBe(before);
  const persistedClass = await page.locator('html').getAttribute('class');
  await page.reload();
  await expect(page.locator('html')).toHaveClass(
    new RegExp(persistedClass?.includes('dark') ? 'dark' : '^(?!.*dark).*$'),
  );
  await page.locator('#nd-sidebar a[href="/zerodeck/"]').first().click();
  await expect(page).toHaveURL(`${BASE}/`);
  await expect(page.locator('html')).toHaveClass(
    new RegExp(persistedClass?.includes('dark') ? 'dark' : '^(?!.*dark).*$'),
  );

  const landingToggle = page.locator('[data-zd-theme-toggle]');
  const beforeLanding = await page.locator('html').getAttribute('class');
  await landingToggle.click();
  await expect.poll(() => page.locator('html').getAttribute('class')).not.toBe(beforeLanding);
  const afterLanding = await page.locator('html').getAttribute('class');
  await page.reload();
  await expect(page.locator('html')).toHaveClass(
    new RegExp(afterLanding?.includes('dark') ? 'dark' : '^(?!.*dark).*$'),
  );
});

test('SEO metadata, social cards, robots.txt and 404 indexing are complete', async ({
  page,
  request,
}) => {
  await page.goto(`${BASE}/`);
  const landingMeta = await page.evaluate(() => {
    const get = (selector: string) =>
      document.querySelector(selector)?.getAttribute('content') ?? '';
    return {
      description: get('meta[name="description"]'),
      ogDescription: get('meta[property="og:description"]'),
      ogType: get('meta[property="og:type"]'),
      ogImage: get('meta[property="og:image"]'),
      ogWidth: get('meta[property="og:image:width"]'),
      ogHeight: get('meta[property="og:image:height"]'),
      ogAlt: get('meta[property="og:image:alt"]'),
      twitterTitle: get('meta[name="twitter:title"]'),
      twitterDescription: get('meta[name="twitter:description"]'),
      twitterImage: get('meta[name="twitter:image"]'),
      appleTouch:
        document.querySelector('link[rel="apple-touch-icon"]')?.getAttribute('href') ?? '',
      pngIcon:
        document.querySelector('link[rel="icon"][type="image/png"]')?.getAttribute('href') ?? '',
    };
  });
  expect(landingMeta.description.length).toBeGreaterThan(10);
  expect(landingMeta.ogDescription.length).toBeGreaterThan(10);
  expect(landingMeta.ogType).toBe('website');
  expect(landingMeta.ogImage).toMatch(/\.png\?v=[0-9a-f]{8}$/);
  expect(landingMeta.ogWidth).toBe('1200');
  expect(landingMeta.ogHeight).toBe('630');
  expect(landingMeta.ogAlt.length).toBeGreaterThan(10);
  expect(landingMeta.twitterTitle.length).toBeGreaterThan(0);
  expect(landingMeta.twitterDescription.length).toBeGreaterThan(10);
  expect(landingMeta.twitterImage).toBe(landingMeta.ogImage);
  expect(landingMeta.appleTouch).toMatch(/\.png\?v=[0-9a-f]{8}$/);
  expect(landingMeta.pngIcon).toMatch(/\.png\?v=[0-9a-f]{8}$/);

  const imagePath = new URL(landingMeta.ogImage);
  const imageResponse = await request.get(`${imagePath.pathname}${imagePath.search}`);
  expect(imageResponse.ok()).toBeTruthy();
  expect(imageResponse.headers()['content-type']).toBe('image/png');
  const imageBytes = await imageResponse.body();
  expect(imageBytes.subarray(1, 4).toString('ascii')).toBe('PNG');
  expect(imageBytes.readUInt32BE(16)).toBe(1200);
  expect(imageBytes.readUInt32BE(20)).toBe(630);
  const appleTouch = await request.get(landingMeta.appleTouch);
  expect(appleTouch.ok()).toBeTruthy();
  expect(appleTouch.headers()['content-type']).toBe('image/png');
  const pngIcon = await request.get(landingMeta.pngIcon);
  expect(pngIcon.ok()).toBeTruthy();
  expect(pngIcon.headers()['content-type']).toBe('image/png');

  await page.goto(`${BASE}/docs/`);
  const docsOverviewDescription = await page
    .locator('meta[name="description"]')
    .getAttribute('content');
  expect(docsOverviewDescription?.length ?? 0).toBeGreaterThan(20);
  await expect(page.locator('meta[property="og:type"]')).toHaveAttribute('content', 'article');
  await page.goto(`${BASE}/docs/architecture/compatibility-matrix/`);
  const matrixDescription = await page.locator('meta[name="description"]').getAttribute('content');
  expect(matrixDescription?.length ?? 0).toBeGreaterThan(20);
  expect(matrixDescription).not.toBe(docsOverviewDescription);
  await expect(page.locator('meta[property="og:description"]')).toHaveAttribute(
    'content',
    matrixDescription ?? '',
  );

  await page.goto(`${BASE}/404.html`);
  await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', /noindex/);
  await expect(page.locator('link[rel="canonical"]')).toHaveCount(0);

  const robots = await request.get(`${BASE}/robots.txt`);
  expect(robots.ok()).toBeTruthy();
  expect(await robots.text()).toContain(
    'Sitemap: https://ygorsimoes.github.io/zerodeck/sitemap-index.xml',
  );
  const sitemap = await request.get(`${BASE}/sitemap-0.xml`);
  expect(sitemap.ok()).toBeTruthy();
  const sitemapText = await sitemap.text();
  expect(sitemapText).not.toContain('/404');
  expect(sitemapText).not.toMatch(/\.md</);
});

test('landing clarifies Blood, qualifies Decky compatibility and links claims to evidence', async ({
  page,
}) => {
  await page.goto(`${BASE}/`);
  await expect(page.locator('body')).toContainText('Blood 0.0.22');
  const compatibilityLink = page.getByRole('link', { name: 'compatibility matrix', exact: true });
  await expect(compatibilityLink).toHaveAttribute(
    'href',
    '/zerodeck/docs/architecture/compatibility-matrix/',
  );
  const deckyCard = page
    .locator('.zd-feature-card')
    .filter({ has: page.getByRole('heading', { name: 'Decky compatibility' }) });
  await expect(deckyCard).toContainText('tested subset');
  await expect(deckyCard.getByRole('link', { name: /Compatibility matrix/ })).toHaveAttribute(
    'href',
    '/zerodeck/docs/architecture/compatibility-matrix/',
  );
  const performanceCard = page
    .locator('.zd-feature-card')
    .filter({ has: page.getByRole('heading', { name: 'Fast and small' }) });
  await expect(performanceCard.getByRole('link', { name: /Performance budgets/ })).toHaveAttribute(
    'href',
    '/zerodeck/docs/architecture/performance-budget/',
  );
  await expect(
    page.getByRole('link', { name: /Jump to the one-line install command/ }),
  ).toHaveAttribute('href', '#quickstart');

  const nativeCard = page
    .locator('.zd-feature-card')
    .filter({ has: page.getByRole('heading', { name: 'Native core' }) });
  await expect(nativeCard.locator('code')).toHaveText(['std', 'pkg/http']);
  await expect(nativeCard).not.toContainText('`');
});

test('changelog renders semantic markdown instead of a raw pre block', async ({ page }) => {
  await page.goto(`${BASE}/changelog/`);
  const article = page.locator('.zd-changelog');
  await expect(article.getByRole('heading', { level: 2, name: 'Unreleased' })).toBeVisible();
  await expect(article.locator('h3').first()).toBeVisible();
  await expect(article.locator('ul li').first()).toBeVisible();
  await expect(article.getByRole('link', { name: /ADR 0023/ }).first()).toHaveAttribute(
    'href',
    /github\.com\/ygorsimoes\/zerodeck\/blob\/main/,
  );
  await expect(article.locator('code').first()).toBeVisible();
  await expect(article).not.toContainText('## [Unreleased]');
});

test('docs keep heading anchor buttons out of heading names and lift targets', async ({ page }) => {
  await page.goto(`${BASE}/docs/architecture/wire-protocol/`);
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  const heading = page.getByRole('heading', { name: 'Authentication & CORS', exact: true });
  await expect(heading).toBeVisible();
  await expect(heading).toHaveText('Authentication & CORS');
  await expect(page.locator('h3#authentication--cors button')).toHaveCount(0);
  const wrapper = page.locator('[data-heading-anchor="authentication--cors"]');
  const anchorButton = wrapper.locator('button[aria-label="Copy anchor link"]');
  await expect(anchorButton).toHaveCount(1);
  const anchorBox = await anchorButton.boundingBox();
  expect(anchorBox?.width ?? 0).toBeGreaterThanOrEqual(44);
  expect(anchorBox?.height ?? 0).toBeGreaterThanOrEqual(44);
  const codeCopy = page.locator('.zd-docs-body figure.shiki button').first();
  const codeCopyBox = await codeCopy.boundingBox();
  expect(codeCopyBox?.width ?? 0).toBeGreaterThanOrEqual(44);
  expect(codeCopyBox?.height ?? 0).toBeGreaterThanOrEqual(44);
});

test('docs anchor copy uses one status region and reports clipboard failures', async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: () => Promise.reject(new Error('clipboard denied')) },
    });
  });
  await page.goto(`${BASE}/docs/architecture/wire-protocol/`);
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  await expect(page.locator('.zd-anchor-button[aria-live]')).toHaveCount(0);
  const status = page.locator('[data-heading-copy-status]');
  await expect(status).toHaveCount(1);
  await expect(status).toHaveAttribute('role', 'status');
  await expect(status).toHaveAttribute('aria-live', 'polite');
  const anchorButton = page.locator('[data-heading-anchor="authentication--cors"] button');
  await expect(anchorButton).toHaveAttribute('aria-label', 'Copy anchor link');
  await anchorButton.click();
  await expect(anchorButton).toHaveAttribute('aria-label', 'Copy failed');
  await expect(status).toContainText(/Copy failed/i);
});

test('all routes keep visible interactive targets at least 24px', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  for (const route of [
    '/',
    '/download/',
    '/changelog/',
    '/docs/',
    '/docs/architecture/wire-protocol/',
  ]) {
    await page.goto(`${BASE}${route}`);
    const small = await page.evaluate(() => {
      const issues: string[] = [];
      for (const element of document.querySelectorAll<HTMLElement>(
        'a, button, input, select, textarea',
      )) {
        if (element.closest('.sr-only') || element.matches('input.sr-only')) continue;
        if (element.matches('.zd-skip-link:not(:focus)')) continue;
        if (element.matches('a[href="#nd-page"]:not(:focus)')) continue;
        const style = getComputedStyle(element);
        if (style.display === 'none' || style.visibility === 'hidden') continue;
        // WCAG 2.5.8 exempts links that flow inline inside a block of text.
        if (element.tagName === 'A' && style.display === 'inline') continue;
        const rect = element.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) continue;
        if (rect.width < 24 || rect.height < 24) {
          issues.push(
            `${element.tagName} "${(element.textContent ?? '').trim().slice(0, 24)}" ${Math.round(rect.width)}x${Math.round(rect.height)}`,
          );
        }
      }
      return issues;
    });
    expect(small, route).toEqual([]);
  }
});

test('fonts are preloaded and the shell logo reserves intrinsic dimensions', async ({ page }) => {
  await page.goto(`${BASE}/`);
  const preloads = await page
    .locator('link[rel="preload"][as="font"]')
    .evaluateAll((links) => links.map((link) => link.getAttribute('href') ?? ''));
  expect(preloads.length).toBe(2);
  expect(preloads.every((href) => href.endsWith('.woff2'))).toBe(true);
  const logo = page.locator('header img');
  await expect(logo).toHaveAttribute('width', '32');
  await expect(logo).toHaveAttribute('height', '32');
  await expect(logo).toHaveAttribute('decoding', 'async');
});

test('search dialog traps focus while open and restores focus to its trigger on close', async ({
  page,
}) => {
  await page.goto(`${BASE}/docs/`);
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  const trigger = page.locator('#nd-sidebar button[data-search-full]');
  await trigger.click();
  const dialog = page.locator('[role="dialog"]');
  await expect(dialog).toBeVisible();
  await expect(page.getByRole('combobox', { name: 'Search' })).toBeFocused();

  for (let index = 0; index < 8; index += 1) {
    await page.keyboard.press('Tab');
    const inside = await page.evaluate(() =>
      Boolean(document.activeElement?.closest('[role="dialog"]')),
    );
    expect(inside, `Tab ${index + 1} escaped the open search dialog`).toBe(true);
  }
  for (let index = 0; index < 4; index += 1) {
    await page.keyboard.press('Shift+Tab');
    const inside = await page.evaluate(() =>
      Boolean(document.activeElement?.closest('[role="dialog"]')),
    );
    expect(inside, `Shift+Tab ${index + 1} escaped the open search dialog`).toBe(true);
  }

  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(trigger).toBeFocused();
});

test('search dialog reports loading, error and empty states', async ({ page }) => {
  await page.route('**/zerodeck/api/search', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 400));
    await route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":true}' });
  });
  await page.goto(`${BASE}/docs/`);
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  await page.locator('#nd-sidebar button[data-search-full]').click();
  const dialog = page.locator('[role="dialog"]');
  const input = page.getByRole('combobox', { name: 'Search' });
  await expect(input).toBeVisible();
  await input.fill('wire protocol');
  await expect(dialog.locator('svg.animate-pulse')).toBeVisible();
  await expect(dialog.locator('[role="status"]')).toContainText(/Search failed/i);

  await page.unroute('**/zerodeck/api/search');
  await page.reload();
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  await page.locator('#nd-sidebar button[data-search-full]').click();
  const emptyInput = page.getByRole('combobox', { name: 'Search' });
  await expect(emptyInput).toBeVisible();
  await emptyInput.fill('zzzz-no-such-zerodeck-page');
  await expect(page.locator('[role="dialog"]')).toContainText(/No results found/i);
});

test('landing standalone actions keep 44px touch targets', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(`${BASE}/`);
  const issues = await page.evaluate(() => {
    const selectors = [
      'body > header nav[aria-label="Main navigation"] a',
      '[data-zd-theme-toggle]',
      '.zd-button',
      '.zd-inline-link',
      '[data-copy-command]',
      'body > footer a',
    ];
    const problems: string[] = [];
    for (const selector of selectors) {
      for (const element of document.querySelectorAll<HTMLElement>(selector)) {
        const rect = element.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) continue;
        if (rect.height < 44) {
          problems.push(`${selector} height ${Math.round(rect.height)}`);
        }
      }
    }
    return problems;
  });
  expect(issues).toEqual([]);
});
