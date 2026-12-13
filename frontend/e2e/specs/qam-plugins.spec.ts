import { expect, test } from '@playwright/test';

/** Packaged plugin management path: open a plugin and call its backend through the real RPC. */
test('the packaged QAM opens a plugin and keeps the host after going back', async ({ page }) => {
  await page.goto('/frontend/e2e.html');
  await page.getByTestId('zerodeck-qam-toggle').click();
  await page.getByRole('button', { name: /CI Echo UI/ }).click();
  await expect(page.getByTestId('ci-echo-result')).toContainText('hello');
  await page.getByRole('button', { name: 'Back to plugins' }).click();
  await expect(page.getByTestId('zerodeck-plugin-list')).toBeVisible();
  await expect(page.locator('#zerodeck-qam-host')).toHaveCount(1);
});
