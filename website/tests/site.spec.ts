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

test('install selector validates input and generates commands', async ({ page }) => {
  await page.goto('/zerodeck/download/');
  await expect(page.getByTestId('install-command')).toContainText('| bash');
  await page.getByText('PR Preview', { exact: true }).click();
  await page.getByLabel('Pull request number').fill('0');
  await expect(page.getByRole('alert')).toContainText('valid');
  await page.getByLabel('Pull request number').fill('123');
  await expect(page.getByTestId('install-command')).toContainText('--pr 123');
});

test('static search endpoint and llm markdown exist', async ({ request }) => {
  const search = await request.get('/zerodeck/api/search');
  expect(search.ok()).toBeTruthy();
  const llms = await request.get('/zerodeck/llms.txt');
  expect(llms.ok()).toBeTruthy();
  expect(await llms.text()).toContain('ZeroDeck documentation');
});

test('unknown route returns 404 without SPA fallback', async ({ request }) => {
  const response = await request.get('/zerodeck/does-not-exist/');
  expect(response.status()).toBe(404);
});
