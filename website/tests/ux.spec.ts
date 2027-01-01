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
  const routes = ['/', '/benchmarks/', '/docs/', '/docs/architecture/wire-protocol/', '/404.html'];

  for (const route of routes) {
    test(`${route} exposes a skip link, one main landmark and top-level navigation`, async ({
      page,
    }) => {
      await page.goto(`${BASE}${route}`);
      await page.keyboard.press('Tab');
      const skip = page.getByRole('link', { name: /^Skip to content$/i });
      await expect(skip).toBeFocused();
      await expect(skip).toBeVisible();
      await expect(skip).toHaveAttribute('href', '#zd-main');
      await expect(page.locator('main#zd-main')).toHaveCount(1);

      const landmarks = await page.evaluate(() => {
        const header = document.querySelector('body > header');
        const nav = header?.querySelector('nav[aria-label="Main navigation"]');
        return {
          topHeaders: document.querySelectorAll('body > header').length,
          headersInsideMain: document.querySelectorAll('main header').length,
          navsInsideMain: document.querySelectorAll('main nav[aria-label="Main navigation"]')
            .length,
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
        expect.arrayContaining(['docs', 'download', 'github', 'search']),
      );
      expect(landmarks.navLinks).not.toContain('changelog');
    });
  }
});

test('control border and surface tokens meet WCAG AA contrast in both themes', async ({ page }) => {
  for (const scheme of ['dark', 'light'] as const) {
    await page.addInitScript((target) => {
      if (target === 'light') localStorage.setItem('zd-theme', 'light');
      else localStorage.removeItem('zd-theme');
    }, scheme);
    await page.goto(`${BASE}/`);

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
        bg: token('--zd-bg'),
        elevated: token('--zd-bg-elevated'),
        fg: token('--zd-fg'),
        body: token('--zd-body'),
        muted: token('--zd-muted'),
        accent: token('--zd-accent'),
        border: token('--zd-control-border'),
        codeBg: token('--zd-code-bg'),
        codeFg: token('--zd-code-fg'),
        stampBg: token('--zd-stamp-bg'),
        stampFg: token('--zd-stamp-fg'),
      };
      const ratios = {
        borderOnBg: ratio(tokens.border, tokens.bg),
        borderOnElevated: ratio(tokens.border, tokens.elevated),
        borderOnCodeBg: ratio(tokens.border, tokens.codeBg),
        fgOnBg: ratio(tokens.fg, tokens.bg),
        bodyOnBg: ratio(tokens.body, tokens.bg),
        mutedOnBg: ratio(tokens.muted, tokens.bg),
        accentOnBg: ratio(tokens.accent, tokens.bg),
        stampOnStamp: ratio(tokens.stampFg, tokens.stampBg),
        codeFgOnCodeBg: ratio(tokens.codeFg, tokens.codeBg),
      };
      return {
        theme: document.documentElement.getAttribute('data-theme'),
        ratios,
      };
    });

    expect(result.theme).toBe(scheme);
    expect(result.ratios.borderOnBg).toBeGreaterThanOrEqual(3);
    expect(result.ratios.borderOnElevated).toBeGreaterThanOrEqual(3);
    expect(result.ratios.borderOnCodeBg).toBeGreaterThanOrEqual(3);
    expect(result.ratios.fgOnBg).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.bodyOnBg).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.mutedOnBg).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.accentOnBg).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.stampOnStamp).toBeGreaterThanOrEqual(4.5);
    expect(result.ratios.codeFgOnCodeBg).toBeGreaterThanOrEqual(4.5);

    await page.goto(`${BASE}/`);
    const landingBorders = await page.evaluate(() => {
      const root = getComputedStyle(document.documentElement);
      const token = (name: string) => root.getPropertyValue(name).trim();
      const secondary = document.querySelector<HTMLElement>(
        '.zd-hero-actions .zd-button:not(.zd-button--primary)',
      );
      const copy = document.querySelector<HTMLElement>('.zd-copy-button');
      return {
        bg: token('--zd-bg'),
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
    const docsBorders = await page.evaluate(() => {
      const root = getComputedStyle(document.documentElement);
      const input = document.querySelector<HTMLElement>('.zd-search-input');
      return {
        elevated: root.getPropertyValue('--zd-bg-elevated').trim(),
        inputBorder: input ? getComputedStyle(input).borderTopColor : '',
      };
    });
    expect(docsBorders.inputBorder).not.toBe('');
    expect(contrastRatio(docsBorders.inputBorder, docsBorders.elevated)).toBeGreaterThanOrEqual(3);

    await page.goto(`${BASE}/benchmarks/`);
    const benchBorders = await page.evaluate(() => {
      const root = getComputedStyle(document.documentElement);
      const secondary = document.querySelector<HTMLElement>(
        '.zd-bench-hero-actions .zd-button:not(.zd-button--primary)',
      );
      return {
        bg: root.getPropertyValue('--zd-bg').trim(),
        border: secondary ? getComputedStyle(secondary).borderTopColor : '',
      };
    });
    expect(benchBorders.border).not.toBe('');
    expect(contrastRatio(benchBorders.border, benchBorders.bg)).toBeGreaterThanOrEqual(3);
  }
});

test('mobile header navigation keeps 44px tap height at 390 and 320', async ({ page }) => {
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    await page.goto(`${BASE}/`);
    const targets = await page
      .locator('body > header .zd-site-nav a, body > header [data-zd-theme-toggle]')
      .evaluateAll((elements) =>
        elements.map((element) => {
          const rect = element.getBoundingClientRect();
          return {
            label: (element.textContent ?? '').trim(),
            height: rect.height,
            width: rect.width,
          };
        }),
      );
    expect(targets.length).toBeGreaterThanOrEqual(5);
    for (const target of targets) {
      expect(target.height, `${width}px ${target.label} height`).toBeGreaterThanOrEqual(44);
      expect(target.width, `${width}px ${target.label} width`).toBeGreaterThanOrEqual(24);
    }
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow, `${width}px header overflow`).toBeLessThanOrEqual(0);
  }
});

test('desktop header omits the pipe before a compact theme toggle', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`${BASE}/`);
  const header = await page.evaluate(() => {
    const toggle = document.querySelector<HTMLElement>('body > header [data-zd-theme-toggle]');
    const previous = toggle?.previousElementSibling;
    const box = toggle?.getBoundingClientRect();
    return {
      previousText: previous?.textContent?.trim() ?? '',
      previousIsSeparator: previous?.classList.contains('zd-sep') ?? false,
      toggleWidth: box?.width ?? 0,
    };
  });
  expect(header.previousIsSeparator).toBe(false);
  expect(header.previousText).not.toBe('|');
  expect(header.toggleWidth).toBeLessThan(48);
});

test('landing sub-nav looks interactive and inline code chips keep AA contrast', async ({
  page,
}) => {
  await page.goto(`${BASE}/`);
  const nav = await page.evaluate(() => {
    const links = Array.from(document.querySelectorAll<HTMLElement>('.zd-section-nav a'));
    const first = links[0];
    const second = links[1];
    const container = document.querySelector<HTMLElement>('.zd-section-nav');
    return {
      count: links.length,
      decoration: first ? getComputedStyle(first).textDecorationLine : '',
      separator: second ? getComputedStyle(second).borderLeftWidth : '',
      topRule: container ? getComputedStyle(container).borderTopColor : '',
    };
  });
  expect(nav.count).toBeGreaterThanOrEqual(3);
  expect(nav.decoration).toBe('underline');
  expect(nav.separator).not.toBe('0px');
  expect(nav.topRule).not.toBe('rgba(0, 0, 0, 0)');
  await page.locator('.zd-section-nav a').first().hover();
  const hoverDecoration = await page
    .locator('.zd-section-nav a')
    .first()
    .evaluate((element) => getComputedStyle(element).textDecorationColor);
  expect(hoverDecoration).toBe('rgb(255, 66, 88)');

  for (const scheme of ['dark', 'light'] as const) {
    await page.evaluate((target) => localStorage.setItem('zd-theme', target), scheme);
    await page.reload();
    const chip = await page
      .locator('.zd-status-line code')
      .first()
      .evaluate((element) => ({
        fg: getComputedStyle(element).color,
        bg: getComputedStyle(element).backgroundColor,
      }));
    expect(contrastRatio(chip.fg, chip.bg), `${scheme} inline code`).toBeGreaterThanOrEqual(4.5);
  }
});

test('install command shows keyboard focus and 44px touch targets', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(`${BASE}/`);
  const command = page.getByTestId('install-command');
  await expect(command).toContainText('./scripts/dev');
  await expect(command).toHaveAttribute('tabindex', '0');

  await tabTo(page, '.zd-copy-button');
  await expectVisibleFocus(page.locator('.zd-copy-button'));
  await tabTo(page, '.zd-hero-actions .zd-button--primary');
  await expectVisibleFocus(page.locator('.zd-hero-actions .zd-button--primary'));

  const mainTargets = await page.evaluate(() => {
    const selectors = [
      'body > header nav[aria-label="Main navigation"] a',
      '[data-zd-theme-toggle]',
      '.zd-brand',
      '.zd-button',
      '.zd-section-nav a',
      '.zd-inline-links a',
      '.zd-copy-button',
      '.zd-code-head a',
      'body > footer a',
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

test('prefers-reduced-motion disables smooth scrolling and hover transforms', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto(`${BASE}/`);
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).scrollBehavior)).toBe(
    'auto',
  );
  const button = page.locator('.zd-hero-actions .zd-button--primary');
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
  const routes = ['/', '/benchmarks/', '/docs/', '/docs/architecture/wire-protocol/', '/404.html'];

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
            if (!wrapsTable && !wrapsPre) return false;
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
    });
  }
});

test('theme defaults to dark, toggles to light, persists across pages and exposes theme-color', async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto(`${BASE}/`);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  const background = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  expect(background).toBe('rgb(10, 10, 10)');
  const themeColors = await page.locator('meta[name="theme-color"]').evaluateAll((metas) =>
    metas.map((meta) => ({
      media: meta.getAttribute('media'),
      content: meta.getAttribute('content'),
    })),
  );
  expect(themeColors).toEqual(
    expect.arrayContaining([
      { media: '(prefers-color-scheme: light)', content: '#f6f1ea' },
      { media: '(prefers-color-scheme: dark)', content: '#0a0a0a' },
    ]),
  );

  await page.goto(`${BASE}/docs/`);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  const toggle = page.locator('[data-zd-theme-toggle]').first();
  await toggle.click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  expect(await page.evaluate(() => localStorage.getItem('zd-theme'))).toBe('light');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.locator('.zd-brand').click();
  await expect(page).toHaveURL(`${BASE}/`);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');

  const landingToggle = page.locator('[data-zd-theme-toggle]');
  await landingToggle.click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
});

test('brutalist identity enforces sharp corners, flat surfaces and crimson navigation', async ({
  page,
}) => {
  await page.goto(`${BASE}/`);
  const landing = await page.evaluate(() => {
    const radii = [
      '.zd-button',
      '.zd-copy-button',
      '.zd-code-block',
      '.zd-feature',
      '.zd-theme-toggle',
      '.zd-stamp',
    ].map((sel) => {
      const el = document.querySelector(sel);
      return [sel, el ? getComputedStyle(el).borderRadius : 'missing'] as const;
    });
    return {
      radii,
      bodyBgImage: getComputedStyle(document.body).backgroundImage,
      grain: getComputedStyle(document.body, '::before').backgroundImage,
      wordmark: Boolean(document.querySelector('.zd-wordmark-text')),
      mark: Boolean(document.querySelector('.zd-mark')),
    };
  });
  for (const [sel, radius] of landing.radii) {
    expect(radius, sel).toBe('0px');
  }
  expect(landing.bodyBgImage).toContain('radial-gradient');
  expect(landing.grain).toContain('data:image/svg+xml');
  expect(landing.wordmark).toBe(true);
  expect(landing.mark).toBe(true);

  await page.goto(`${BASE}/docs/`);
  const docs = await page.evaluate(() => {
    const active = document.querySelector<HTMLElement>('.zd-nav-link[aria-current="page"]');
    const code = document.querySelector<HTMLElement>('.zd-search-dialog');
    return {
      activeUnderline: active ? getComputedStyle(active).textDecorationLine : 'missing',
      dialogRadius: code ? getComputedStyle(code).borderRadius : 'missing',
    };
  });
  expect(docs.activeUnderline).toContain('underline');
  expect(docs.dialogRadius).toBe('0px');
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
  expect(landingMeta.ogImage).toMatch(/\/zerodeck\/assets\/og-image\.[0-9a-f]{12}\.png$/);
  expect(landingMeta.ogWidth).toBe('1200');
  expect(landingMeta.ogHeight).toBe('630');
  expect(landingMeta.ogAlt.length).toBeGreaterThan(10);
  expect(landingMeta.twitterTitle.length).toBeGreaterThan(0);
  expect(landingMeta.twitterDescription.length).toBeGreaterThan(10);
  expect(landingMeta.twitterImage).toBe(landingMeta.ogImage);
  expect(landingMeta.appleTouch).toMatch(
    /\/zerodeck\/assets\/apple-touch-icon\.[0-9a-f]{12}\.png$/,
  );
  expect(landingMeta.pngIcon).toMatch(/\/zerodeck\/assets\/favicon-32x32\.[0-9a-f]{12}\.png$/);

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

  const robots = await request.get(`${BASE}/robots.txt`);
  expect(robots.ok()).toBeTruthy();
  expect(await robots.text()).toContain(
    'Sitemap: https://ygorsimoes.github.io/zerodeck/sitemap.xml',
  );
  const sitemap = await request.get(`${BASE}/sitemap.xml`);
  expect(sitemap.ok()).toBeTruthy();
  const sitemapText = await sitemap.text();
  expect(sitemapText).not.toContain('/404');
  expect(sitemapText).not.toMatch(/\.md</);
});

test('landing clarifies Blood, qualifies Decky compatibility and links claims to evidence', async ({
  page,
}) => {
  await page.goto(`${BASE}/`);
  await expect(page.locator('body')).toContainText(/native blood/i);
  const compatibilityLink = page.getByRole('link', { name: /compatibility matrix/i }).first();
  await expect(compatibilityLink).toHaveAttribute(
    'href',
    '/zerodeck/docs/architecture/compatibility-matrix/',
  );
  const deckyCard = page
    .locator('.zd-feature')
    .filter({ has: page.getByRole('heading', { name: 'Decky compatibility' }) });
  await expect(deckyCard).toContainText('tested subset');
  await expect(deckyCard.getByRole('link', { name: /Compatibility matrix/i })).toHaveAttribute(
    'href',
    '/zerodeck/docs/architecture/compatibility-matrix/',
  );
  const performanceCard = page
    .locator('.zd-feature')
    .filter({ has: page.getByRole('heading', { name: 'Fast and small' }) });
  await expect(performanceCard.getByRole('link', { name: /Performance budgets/i })).toHaveAttribute(
    'href',
    '/zerodeck/docs/architecture/performance-budget/',
  );
  await expect(page.getByRole('link', { name: /copy the command/i })).toHaveAttribute(
    'href',
    '#quickstart',
  );

  const nativeCard = page
    .locator('.zd-feature')
    .filter({ has: page.getByRole('heading', { name: 'Native core' }) });
  await expect(nativeCard.locator('code')).toHaveText(['std', 'pkg/http']);
  await expect(nativeCard).not.toContainText('`');
});

test('all routes keep visible interactive targets at least 24px', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  for (const route of [
    '/',
    '/benchmarks/',
    '/docs/',
    '/docs/architecture/wire-protocol/',
    '/404.html',
  ]) {
    await page.goto(`${BASE}${route}`);
    const small = await page.evaluate(() => {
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
    expect(small, route).toEqual([]);
  }
});

test('fonts are preloaded and the shell logo reserves intrinsic dimensions', async ({ page }) => {
  await page.goto(`${BASE}/`);
  const preloads = await page
    .locator('link[rel="preload"][as="font"]')
    .evaluateAll((links) => links.map((link) => link.getAttribute('href') ?? ''));
  expect(preloads.length).toBe(2);
  expect(preloads.every((href) => /^\/zerodeck\/assets\/.*\.woff2$/.test(href))).toBe(true);
  const logo = page.locator('header .zd-brand svg.zd-mark');
  await expect(logo).toHaveAttribute('width', '28');
  await expect(logo).toHaveAttribute('height', '28');
  await expect(logo).toHaveAttribute('aria-hidden', 'true');
});

test('search dialog traps focus while open and restores focus to its trigger on close', async ({
  page,
}) => {
  let releaseModule!: () => void;
  const moduleGate = new Promise<void>((resolve) => {
    releaseModule = resolve;
  });
  const searchModulePattern = '**/assets/search.*.js';
  await page.route(searchModulePattern, async (route) => {
    await moduleGate;
    await route.continue();
  });
  await page.goto(`${BASE}/docs/`);
  const trigger = page.locator('[data-testid="search-trigger"]');
  await trigger.click();
  const dialog = page.locator('#zd-search-dialog[open]');
  await expect(dialog).toBeVisible();
  await expect(page.locator('[data-zd-search-input]')).toBeFocused();
  await expect(dialog).not.toHaveAttribute('data-zd-search-ready', '');

  // The inline bootstrap must trap focus synchronously, before search.js executes.
  await page.keyboard.press('Tab');
  expect(
    await page.evaluate(() => Boolean(document.activeElement?.closest('#zd-search-dialog'))),
    'Tab escaped the open search dialog before search.js loaded',
  ).toBe(true);
  await page.keyboard.press('Shift+Tab');
  expect(
    await page.evaluate(() => Boolean(document.activeElement?.closest('#zd-search-dialog'))),
    'Shift+Tab escaped the open search dialog before search.js loaded',
  ).toBe(true);

  releaseModule();
  await expect(dialog).toHaveAttribute('data-zd-search-ready', '');
  await page.unroute(searchModulePattern);

  for (let index = 0; index < 8; index += 1) {
    await page.keyboard.press('Tab');
    const inside = await page.evaluate(() =>
      Boolean(document.activeElement?.closest('#zd-search-dialog')),
    );
    expect(inside, `Tab ${index + 1} escaped the open search dialog`).toBe(true);
  }
  for (let index = 0; index < 4; index += 1) {
    await page.keyboard.press('Shift+Tab');
    const inside = await page.evaluate(() =>
      Boolean(document.activeElement?.closest('#zd-search-dialog')),
    );
    expect(inside, `Shift+Tab ${index + 1} escaped the open search dialog`).toBe(true);
  }

  await page.keyboard.press('Escape');
  await expect(page.locator('#zd-search-dialog[open]')).toHaveCount(0);
  await expect(trigger).toBeFocused();
});

test('search ignores stale results from a previous query during the debounce window', async ({
  page,
}) => {
  const searchModule = `
    export async function options() {}
    export async function search(query) {
      window.__zdSearchQueries = window.__zdSearchQueries || [];
      window.__zdSearchQueries.push(query);
      if (query === 'wire') {
        await new Promise((resolve) => {
          window.__zdReleaseWire = resolve;
        });
        return {
          results: [
            {
              data: async () => {
                window.__zdWireDataServed = true;
                return {
                  url: '/zerodeck/docs/architecture/wire-protocol/',
                  meta: { title: 'Wire protocol' },
                  excerpt: 'wire',
                };
              },
            },
          ],
        };
      }
      return { results: [] };
    }
  `;
  await page.route('**/zerodeck/pagefind/pagefind.js', (route) =>
    route.fulfill({ contentType: 'text/javascript', body: searchModule }),
  );
  await page.goto(`${BASE}/docs/`);
  await page.locator('[data-testid="search-trigger"]').click();
  const dialog = page.locator('#zd-search-dialog[open]');
  const input = page.locator('[data-zd-search-input]');
  await expect(dialog).toHaveAttribute('data-zd-search-ready', '');

  await input.fill('wire');
  await page.waitForFunction(
    () =>
      typeof (window as unknown as { __zdReleaseWire?: unknown }).__zdReleaseWire === 'function',
  );
  // Change the query before the in-flight search for "wire" resolves.
  await input.fill('xyz');
  await page.evaluate(() => {
    (window as unknown as { __zdReleaseWire?: () => void }).__zdReleaseWire?.();
  });
  await page.waitForFunction(
    () => (window as unknown as { __zdWireDataServed?: boolean }).__zdWireDataServed === true,
  );
  await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 0)));

  await expect(page.locator('[data-zd-search-result-link]')).toHaveCount(0);
  await expect(dialog).not.toHaveAttribute('data-zd-search-state', 'results');
  await input.press('Enter');
  await expect(page).toHaveURL(`${BASE}/docs/`);
  await expect(dialog).toHaveAttribute('data-zd-search-state', 'empty');
});

test('search trigger keeps plain clicks for the dialog and lets modified or middle clicks follow the docs link', async ({
  context,
  page,
}) => {
  await page.goto(`${BASE}/`);
  const trigger = page.getByTestId('search-trigger');

  await page.keyboard.press('Control+k');
  await expect(page.locator('#zd-search-dialog[open]')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#zd-search-dialog[open]')).toHaveCount(0);

  for (const options of [{ modifiers: ['Control'] }, { button: 'middle' as const }]) {
    const popupPromise = context.waitForEvent('page');
    await trigger.click(options);
    const popup = await popupPromise;
    await popup.waitForURL(`**${BASE}/docs/`);
    expect(new URL(popup.url()).pathname).toBe(`${BASE}/docs/`);
    await popup.close();
    await expect(page.locator('#zd-search-dialog[open]')).toHaveCount(0);
  }
});

test('search dialog reports loading and results states', async ({ page }) => {
  await page.route('**/zerodeck/pagefind/pagefind.js', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 500));
    await route.continue();
  });
  await page.goto(`${BASE}/docs/`);
  await page.locator('[data-testid="search-trigger"]').click();
  const dialog = page.locator('#zd-search-dialog[open]');
  const input = page.locator('[data-zd-search-input]');
  await expect(input).toBeVisible();
  await input.fill('wire protocol');
  await expect(dialog).toHaveAttribute('data-zd-search-state', 'loading');
  await expect(dialog).toHaveAttribute('data-zd-search-state', 'results', { timeout: 15_000 });
  await expect(page.locator('[data-zd-search-result-link]').first()).toBeVisible();
});

test('search dialog reports error and empty states', async ({ page }) => {
  const pagefindPattern = '**/zerodeck/pagefind/pagefind.js';
  await page.route(pagefindPattern, (route) => route.abort());
  await page.goto(`${BASE}/docs/`);
  await page.locator('[data-testid="search-trigger"]').click();
  const dialog = page.locator('#zd-search-dialog[open]');
  const input = page.locator('[data-zd-search-input]');
  await expect(dialog).toHaveAttribute('data-zd-search-ready', '');
  await expect(input).toBeVisible();
  await input.fill('wire protocol');
  await expect(dialog).toHaveAttribute('data-zd-search-state', 'error');
  await expect(dialog.locator('[data-zd-search-status]')).toContainText(/Search is unavailable/i);

  await page.unroute(pagefindPattern);
  // A fresh document discards the failed dynamic import cached in the previous module map.
  await page.goto(`${BASE}/docs/`);
  await page.locator('[data-testid="search-trigger"]').click();
  const emptyDialog = page.locator('#zd-search-dialog[open]');
  const emptyInput = page.locator('[data-zd-search-input]');
  await expect(emptyDialog).toHaveAttribute('data-zd-search-ready', '');
  await expect(emptyInput).toBeVisible();
  await emptyInput.fill('flibbertigibbet');
  await expect(emptyDialog).toHaveAttribute('data-zd-search-state', 'empty', { timeout: 15_000 });
  await expect(emptyDialog.locator('[data-zd-search-status]')).toContainText(/No results/i);
});

test('search dialog reports an error when the search module fails to load', async ({ page }) => {
  await page.route('**/assets/search.*.js', (route) => route.abort());
  await page.goto(`${BASE}/docs/`);
  await page.locator('[data-testid="search-trigger"]').click();
  const dialog = page.locator('#zd-search-dialog[open]');
  await expect(dialog).toBeVisible();
  await expect(dialog).toHaveAttribute('data-zd-search-state', 'error');
  await expect(dialog.locator('[data-zd-search-status]')).toContainText(/Search is unavailable/i);
  await expect(dialog).not.toHaveAttribute('data-zd-search-ready', '');
});
