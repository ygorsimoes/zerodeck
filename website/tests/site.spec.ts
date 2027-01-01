import { expect, test } from '@playwright/test';

test('landing page loads', async ({ page }) => {
  await page.goto('/zerodeck/');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('ZeroDeck');
  await expect(page.locator('body')).toContainText('plugin loader for Steam Deck');
});

test('landing page shows the build-from-main command, copy control and feature grid', async ({
  page,
}) => {
  await page.goto('/zerodeck/');
  const command = page.getByTestId('install-command');
  await expect(command).toContainText('git clone https://github.com/ygorsimoes/zerodeck.git');
  await expect(command).toContainText('./scripts/dev');
  await expect(page.locator('body')).toContainText(
    /no Blood-era ZeroDeck release has been published yet/i,
  );
  await expect(page.locator('a[href*="releases/latest"]')).toHaveCount(0);
  await expect(page.getByRole('link', { name: 'get started' })).toHaveAttribute(
    'href',
    '/zerodeck/docs/guides/steamdeck/',
  );
  await expect(page.getByRole('link', { name: 'documentation', exact: true })).toHaveAttribute(
    'href',
    '/zerodeck/docs/',
  );
  for (const claim of [
    'Native core',
    'Decky compatibility',
    'Hardened by default',
    'Fast and small',
    'MIT, clean-room',
    'Signed updates',
  ]) {
    await expect(page.getByRole('heading', { name: claim })).toBeVisible();
  }
  await expect(page.getByRole('heading', { name: 'Build from main' })).toBeVisible();
  await expect(page.getByRole('heading', { name: /A smaller core/ })).toBeVisible();
});

test('landing copy button copies the install command', async ({ page, context }) => {
  await page.goto('/zerodeck/');
  const origin = new URL(page.url()).origin;
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin });
  const command = (await page.getByTestId('install-command').innerText()).trim();
  const copy = page.locator('.zd-copy-button');
  await expect(copy).toBeVisible();
  await copy.click();
  await expect(copy).toHaveText('Copied');
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(command);
});

test('landing page fits a phone viewport without horizontal overflow', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await page.goto('/zerodeck/');
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);
});

test('docs page renders canonical content and direct route', async ({ page }) => {
  await page.goto('/zerodeck/docs/architecture/wire-protocol/');
  await expect(page.getByRole('heading', { level: 1 })).toContainText(
    'wire and plugin compatibility protocol',
  );
  await expect(page.locator('body')).toContainText('HTTP and WebSocket');
});

test('docs overview renders its title once', async ({ page }) => {
  await page.goto('/zerodeck/docs/');
  await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('ZeroDeck documentation');
});

test('docs pages expose the markdown route and previous/next navigation', async ({ page }) => {
  await page.goto('/zerodeck/docs/architecture/wire-protocol/');
  const article = page.locator('article.zd-docs-article').first();
  await expect(article.getByRole('link', { name: 'view as markdown' })).toHaveAttribute(
    'href',
    '/zerodeck/docs/architecture/wire-protocol.md',
  );
  const pagination = article.locator('.zd-pagination');
  await expect(pagination.locator('.zd-pagination-prev')).toHaveAttribute(
    'href',
    '/zerodeck/docs/architecture/threat-model/',
  );
  await expect(pagination.locator('.zd-pagination-next')).toHaveAttribute(
    'href',
    '/zerodeck/docs/contributing/',
  );
});

test('sidebar navigation uses the site base and navigates between pages', async ({ page }) => {
  await page.goto('/zerodeck/docs/');
  const sidebar = page.locator('.zd-sidebar-desktop');
  await expect(sidebar).toBeVisible();
  const link = sidebar.locator('a[href="/zerodeck/docs/architecture/wire-protocol/"]').first();
  await expect(link).toBeVisible();
  await link.click();
  await expect(page).toHaveURL(/\/zerodeck\/docs\/architecture\/wire-protocol\/?$/);
  await expect(
    page
      .getByRole('heading', { level: 1 })
      .filter({ hasText: 'wire and plugin compatibility protocol' })
      .first(),
  ).toBeVisible();
});

test('mobile viewport menu opens the docs navigation and navigates', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/zerodeck/docs/');
  const menu = page.locator('.zd-sidebar-mobile');
  const summary = menu.locator('.zd-sidebar-mobile-summary');
  await expect(summary).toBeVisible();
  await summary.click();
  await expect(menu).toHaveAttribute('open', '');
  const link = menu.locator('a[href="/zerodeck/docs/architecture/wire-protocol/"]').first();
  await expect(link).toBeVisible();
  await link.click();
  await expect(page).toHaveURL(/\/zerodeck\/docs\/architecture\/wire-protocol\/?$/);
  await expect(
    page
      .getByRole('heading', { level: 1 })
      .filter({ hasText: 'wire and plugin compatibility protocol' })
      .first(),
  ).toBeVisible();
});

test('keyboard users can tab to the skip link and primary navigation', async ({ page }) => {
  await page.goto('/zerodeck/docs/');
  await page.keyboard.press('Tab');
  const skip = page.getByRole('link', { name: 'Skip to content' });
  await expect(skip).toBeFocused();
  await expect(skip).toBeVisible();
  await page.keyboard.press('Tab');
  const home = page.locator('header a[aria-label="ZeroDeck home"]');
  await expect(home).toBeFocused();
  await expect(home).toBeVisible();
  await page.keyboard.press('Tab');
  const docs = page.locator(
    'header nav[aria-label="Main navigation"] a.zd-nav-link:not(.zd-search-trigger)[href="/zerodeck/docs/"]',
  );
  await expect(docs).toBeFocused();
  await expect(docs).toBeVisible();
});

test('search dialog finds a docs page, navigates, closes on Escape and restores focus', async ({
  page,
}) => {
  const failed: string[] = [];
  page.on('response', (response) => {
    if (response.status() >= 400) failed.push(`${response.status()} ${response.url()}`);
  });
  await page.goto('/zerodeck/docs/');
  const trigger = page.locator('[data-testid="search-trigger"]');
  await trigger.click();
  await expect(page.locator('#zd-search-dialog[open]')).toBeVisible();
  const input = page.locator('[data-zd-search-input]');
  await expect(input).toBeFocused();
  await input.fill('wire protocol');
  await expect(page.locator('#zd-search-dialog[data-zd-search-state="results"]')).toBeVisible();
  const first = page.locator('[data-zd-search-result-link]').first();
  await expect(first).toBeVisible();
  const href = await first.getAttribute('href');
  expect(href).toMatch(/^\/zerodeck\/docs\//);
  await first.click();
  await expect(page).toHaveURL(new RegExp(`${href?.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}/?$`));
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

  const nextTrigger = page.locator('[data-testid="search-trigger"]');
  await nextTrigger.click();
  await expect(page.locator('#zd-search-dialog[open]')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#zd-search-dialog[open]')).toHaveCount(0);
  await expect(nextTrigger).toBeFocused();
  expect(failed).toEqual([]);
});

test('theme toggle is available and changes the document theme', async ({ page }) => {
  await page.goto('/zerodeck/docs/');
  const toggle = page.locator('[data-zd-theme-toggle]').first();
  await expect(toggle).toBeVisible();
  const before = await page.locator('html').getAttribute('data-theme');
  await toggle.click();
  await expect.poll(async () => page.locator('html').getAttribute('data-theme')).not.toBe(before);
});

test('download section shows the build-from-main command and pre-release notice', async ({
  page,
}) => {
  await page.goto('/zerodeck/#download');
  await expect(page.getByRole('heading', { name: /Build from source/ })).toBeVisible();
  await expect(page.locator('body')).toContainText(
    /No Blood-era ZeroDeck release archive has been published yet/i,
  );
  await expect(page.locator('body')).toContainText('Stop Decky Loader first');
  await expect(page.locator('a[href*="releases/latest"]')).toHaveCount(0);
  await expect(page.locator('a[href*="/changelog/"]')).toHaveCount(0);
});

test('Pagefind search assets and sitemap are published', async ({ request }) => {
  const entry = await request.get('/zerodeck/pagefind/pagefind-entry.json');
  expect(entry.ok()).toBeTruthy();
  const metadata = await entry.json();
  expect(metadata.languages.en.page_count).toBeGreaterThanOrEqual(40);

  const pagefind = await request.get('/zerodeck/pagefind/pagefind.js');
  expect(pagefind.ok()).toBeTruthy();
  expect((await pagefind.text()).length).toBeGreaterThan(1000);

  const sitemap = await request.get('/zerodeck/sitemap.xml');
  expect(sitemap.ok()).toBeTruthy();
  const text = await sitemap.text();
  expect(text).toContain('https://ygorsimoes.github.io/zerodeck/docs/');
  expect(text).not.toContain('404.html');
});

test('llms.txt links resolve to exported non-empty markdown and include revision', async ({
  request,
}) => {
  const llms = await request.get('/zerodeck/llms.txt');
  expect(llms.ok()).toBeTruthy();
  const text = await llms.text();
  expect(text).toContain('ZeroDeck documentation');
  expect(text).toContain('not the official documentation');
  expect(text).toMatch(/Revision: `[0-9a-f]{7,40}|unknown/);

  const links = [...text.matchAll(/^- \[[^\]]+\]\(([^)]+)\)$/gm)].map((match) => match[1]);
  expect(links.length).toBeGreaterThan(10);
  expect(links).toContain('/zerodeck/docs.md');
  for (const link of links) {
    expect(link?.startsWith('/zerodeck/')).toBeTruthy();
    const response = await request.get(link ?? '');
    expect(response.status(), link).toBe(200);
    expect((await response.text()).trim().length, link).toBeGreaterThan(0);
  }

  const revision = /Revision: `([^`]+)`/.exec(text)?.[1];
  expect(revision).toBeTruthy();
  const docs = await request.get('/zerodeck/docs/');
  expect(await docs.text()).toContain(revision ?? '');
});

test('llms-full.txt includes published documentation and development notice', async ({
  request,
}) => {
  const response = await request.get('/zerodeck/llms-full.txt');
  expect(response.ok()).toBeTruthy();
  const text = await response.text();
  expect(text).toContain('Development documentation from the `main` branch');
  expect(text).toContain('not the official documentation');
  expect(text).toMatch(/Revision: `[0-9a-f]{7,40}|unknown/);
  expect(text).toContain('URL: /zerodeck/docs');
  expect(text).toContain('Architecture decision records');
  expect(text).toContain('Security policy');
});

test.describe('without JavaScript', () => {
  test.use({ javaScriptEnabled: false });

  test('docs pages retain readable server-rendered content', async ({ page }) => {
    await page.goto('/zerodeck/docs/architecture/wire-protocol/');
    await expect(page.getByRole('heading', { level: 1 })).toContainText(
      'wire and plugin compatibility protocol',
    );
    await expect(page.locator('body')).toContainText('HTTP and WebSocket');
  });

  test('landing page keeps the command visible and selectable', async ({ page }) => {
    await page.goto('/zerodeck/');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('ZeroDeck');
    await expect(page.getByTestId('install-command')).toContainText('./scripts/dev');
    await expect(page.locator('.zd-copy-button')).toBeVisible();
  });
});

test('unknown route returns 404 without SPA fallback', async ({ request }) => {
  const response = await request.get('/zerodeck/does-not-exist/');
  expect(response.status()).toBe(404);
});
