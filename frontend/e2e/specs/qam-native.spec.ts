import { expect, test } from '@playwright/test';

/**
 * Packaged QAM contract. The first test keeps the overlay fallback honest; the second installs a
 * fake Webpack QAM renderer in the harness and exercises the real native tab lifecycle.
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

test('the packaged native tab mounts, closes to a landing and reopens', async ({ page }) => {
  await page.goto('/frontend/e2e.html?native=1');
  await expect
    .poll(() =>
      page.evaluate(() => {
        const mount = (window as unknown as { __zerodeckE2eMountNative?: () => boolean })
          .__zerodeckE2eMountNative;
        return mount?.() ?? false;
      }),
    )
    .toBe(true);
  const panel = page.getByTestId('zerodeck-qam-panel');
  await expect(panel).toBeVisible();
  await expect(page.locator('#zerodeck-qam-host')).toHaveCount(0);
  await expect(page.getByTestId('zerodeck-qam-toggle')).toHaveCount(0);

  // Steam owns tab visibility: hiding the tab closes the panel to the landing, showing it again
  // reopens the panel without remounting the host.
  await page.evaluate(() => {
    const setVisible = (
      window as unknown as { __zerodeckE2eSetNativeVisible?: (visible: boolean) => void }
    ).__zerodeckE2eSetNativeVisible;
    setVisible?.(false);
  });
  await expect(page.getByTestId('zerodeck-qam-native-landing')).toBeVisible();
  await expect(panel).toHaveCount(0);
  await page.evaluate(() => {
    const setVisible = (
      window as unknown as { __zerodeckE2eSetNativeVisible?: (visible: boolean) => void }
    ).__zerodeckE2eSetNativeVisible;
    setVisible?.(true);
  });
  await expect(panel).toBeVisible();

  await panel.getByRole('button', { name: /Close/ }).click();
  await expect(page.getByTestId('zerodeck-qam-native-landing')).toBeVisible();
  await expect(panel).toHaveCount(0);

  await page.getByRole('button', { name: 'Open ZeroDeck' }).click();
  await expect(panel).toBeVisible();
  await expect(page.getByTestId('zerodeck-qam-native-landing')).toHaveCount(0);
});
