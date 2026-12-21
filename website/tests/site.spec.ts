import { expect, test } from '@playwright/test';

test('landing page loads', async ({ page }) => {
  await page.goto('/zerodeck/');
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Your Steam Deck');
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
  await expect(page.locator('article .zd-breadcrumb')).toContainText('Documentation');
});

test('docs pages expose section breadcrumb, source link and previous/next navigation', async ({
  page,
}) => {
  await page.goto('/zerodeck/docs/architecture/wire-protocol/');
  const article = page.locator('article').first();
  await expect(article.locator('.zd-breadcrumb')).toContainText('Architecture');
  const sourceLink = article.getByRole('link', { name: 'Edit on GitHub' });
  await expect(sourceLink).toHaveAttribute(
    'href',
    'https://github.com/ygorsimoes/zerodeck/blob/main/docs/architecture/wire-protocol.md',
  );
  await expect(sourceLink).toHaveAttribute('target', '_blank');
  const pagination = article.locator('.zd-pagination');
  await expect(pagination.getByRole('link', { name: /Performance budgets/ })).toBeVisible();
  await expect(pagination.getByRole('link', { name: /Steam UI bridge/ })).toBeVisible();
});

test('sidebar navigation uses the site base and navigates between pages', async ({ page }) => {
  await page.goto('/zerodeck/docs/');
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  const sidebar = page.locator('#nd-sidebar');
  await expect(sidebar).toBeVisible();
  await sidebar.getByRole('button', { name: 'Architecture' }).click();
  const link = sidebar.locator('a[href="/zerodeck/docs/architecture/wire-protocol"]').first();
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
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  const trigger = page.getByRole('button', { name: 'Open Sidebar' });
  await expect(trigger).toBeVisible();
  await trigger.click();
  const drawer = page.locator('#nd-sidebar-mobile');
  await expect(drawer).toBeVisible();
  await drawer.getByRole('button', { name: 'Architecture' }).click();
  const link = drawer.locator('a[href="/zerodeck/docs/architecture/wire-protocol"]').first();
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
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  await page.keyboard.press('Tab');
  const skip = page.getByRole('link', { name: 'Skip to Content' });
  await expect(skip).toBeFocused();
  await expect(skip).toBeVisible();
  await page.keyboard.press('Tab');
  const home = page.locator('#nd-sidebar a[href="/zerodeck/"]');
  await expect(home).toBeFocused();
  await expect(home).toBeVisible();
});

test('search UI selects a result and lands on the page', async ({ page }) => {
  await page.goto('/zerodeck/docs/');
  await expect(page.locator('html[data-zd-hydrated="true"]')).toBeAttached();
  await page.locator('#nd-sidebar button[data-search-full]').click();
  const input = page.getByRole('combobox', { name: 'Search' });
  await expect(input).toBeVisible();
  await input.fill('wire protocol');
  const result = page
    .getByRole('option', { name: /wire and plugin compatibility protocol/i })
    .first();
  await expect(result).toBeVisible();
  await result.click();
  await expect(page).toHaveURL(/\/zerodeck\/docs\/architecture\/wire-protocol\/?$/);
  await expect(
    page
      .getByRole('heading', { level: 1 })
      .filter({ hasText: 'wire and plugin compatibility protocol' })
      .first(),
  ).toBeVisible();
});

test('theme toggle is available and changes the document theme', async ({ page }) => {
  await page.goto('/zerodeck/docs/');
  const toggle = page.locator('[data-theme-toggle]').first();
  await expect(toggle).toBeVisible();
  const before = await page.locator('html').getAttribute('class');
  await toggle.click();
  await expect.poll(async () => page.locator('html').getAttribute('class')).not.toBe(before);
});

test('install selector validates input and generates commands', async ({ page }) => {
  await page.goto('/zerodeck/download/');
  await expect(page.getByTestId('install-command')).toContainText('| bash');
  await expect(page.locator('body')).toContainText('cannot operate simultaneously');
  await page.getByText('PR Preview', { exact: true }).click();
  await page.getByLabel('Pull request number').fill('0');
  await expect(page.getByRole('alert')).toContainText('valid');
  await page.getByLabel('Pull request number').fill('123');
  await expect(page.getByTestId('install-command')).toContainText('--pr 123');
});

test('static search endpoint exists', async ({ request }) => {
  const search = await request.get('/zerodeck/api/search');
  expect(search.ok()).toBeTruthy();
  const payload = await search.json();
  expect(payload.type).toBeTruthy();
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
});

test('unknown route returns 404 without SPA fallback', async ({ request }) => {
  const response = await request.get('/zerodeck/does-not-exist/');
  expect(response.status()).toBe(404);
});
