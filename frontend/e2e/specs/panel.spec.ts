import { expect, test } from '@playwright/test';

/**
 * Runs against the packaged daemon's `/frontend/e2e.html` harness. The harness supplies only the
 * test environment (React globals and the frontend base); `bootstrap.js`, `index.js` and
 * `fallback.js` must be the packaged production files.
 */
test('the packaged panel mounts, calls the fixture backend and keeps one host', async ({
  page,
}) => {
  await page.goto('/frontend/e2e.html');

  const toggle = page.getByTestId('zerodeck-qam-toggle');
  await expect(toggle).toBeVisible();
  await toggle.click();

  const panel = page.getByTestId('zerodeck-qam-panel');
  await expect(panel).toBeVisible();

  await page.getByRole('button', { name: /CI Echo UI/ }).click();
  await expect(page.getByTestId('ci-echo-result')).toContainText('hello');

  // The panel's close control must remove the mount without leaving an orphan host behind.
  await panel.getByRole('button').first().click();
  await expect(panel).toBeHidden();
  await toggle.click();
  await expect(panel).toBeVisible();

  await expect(page.locator('#zerodeck-qam-host')).toHaveCount(1);
  await expect(page.getByTestId('zerodeck-qam-panel')).toHaveCount(1);
});

test('the packaged bootstrap mounts the panel', async ({ page }) => {
  await page.goto('/frontend/e2e.html');
  await expect(page.getByTestId('zerodeck-qam-toggle')).toBeVisible();
});

test('the packaged bootstrap is what mounts the panel', async ({ page }) => {
  // If the harness bundled its own copy of the bootstrap, replacing the served module would not
  // prevent the mount. This keeps the browser gate honest about the archive's bytes.
  await page.route('**/frontend/bootstrap.js*', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'text/javascript',
      body: '/* packaged bootstrap intentionally replaced */',
    }),
  );
  await page.goto('/frontend/e2e.html');
  // Prove the harness itself ran, so this is testing the served bootstrap rather than a page that
  // failed to load entirely.
  expect(await page.evaluate('Boolean(window.__zerodeckFrontendBase)')).toBe(true);
  await expect(page.getByTestId('zerodeck-qam-toggle')).toHaveCount(0);
});

test('the daemon serves the packaged production bundle', async ({ request }) => {
  for (const file of ['index.js', 'bootstrap.js', 'fallback.js']) {
    const response = await request.get(`/frontend/${file}`);
    expect(response.status(), file).toBe(200);
    expect(response.headers()['content-type'], file).toContain('text/javascript');
    expect((await response.body()).length, file).toBeGreaterThan(0);
  }
});
