import { expect, test } from '@playwright/test';

/**
 * Initial packaged QAM contract. The native fake-Steam surface is exercised by the unit adapter
 * tests; this gate keeps the packaged bundle from regressing the single-host and fallback path.
 */
test('the packaged QAM keeps one host and opens exactly one panel', async ({ page }) => {
  await page.goto('/frontend/e2e.html');
  const toggle = page.getByTestId('zerodeck-qam-toggle');
  await expect(toggle).toBeVisible();
  await toggle.click();
  await expect(page.getByTestId('zerodeck-qam-panel')).toBeVisible();
  await expect(page.locator('#zerodeck-qam-host')).toHaveCount(1);
  await expect(page.getByTestId('zerodeck-qam-panel')).toHaveCount(1);
  await page.getByTestId('zerodeck-qam-panel').getByRole('button', { name: /Close/ }).click();
  await expect(page.getByTestId('zerodeck-qam-panel')).toHaveCount(0);
  await toggle.click();
  await expect(page.getByTestId('zerodeck-qam-panel')).toHaveCount(1);
});
