import { expect, test, type Page } from '@playwright/test';

/**
 * Packaged gamepad and responsive layout coverage.
 *
 * Runs against the packaged daemon harness with the `ci-echo-ui` fixture. It proves DOM focus
 * lifecycle, keyboard activation, key-repeat suppression, dialog layering and responsive geometry;
 * Steam Input mapping and native QAM stacking remain physical-deck-only rows in qam-qa.md.
 */

const PLUGIN_NAME = 'CI Echo UI';

const VIEWPORTS = [
  { width: 1280, height: 800 },
  { width: 960, height: 600 },
  { width: 320, height: 600 },
] as const;

function pluginRow(page: Page) {
  return page.locator(`[data-plugin-name="${PLUGIN_NAME}"] button`);
}

async function openOverlayWithKeyboard(page: Page): Promise<void> {
  await page.goto('/frontend/e2e.html');
  const toggle = page.getByTestId('zerodeck-qam-toggle');
  await expect(toggle).toBeVisible();
  await toggle.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('zerodeck-qam-panel')).toBeVisible();
}

async function mountNative(page: Page): Promise<void> {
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
  await expect(page.getByTestId('zerodeck-qam-panel')).toBeVisible();
}

async function expectPanelFits(page: Page): Promise<void> {
  const metrics = await page.evaluate(() => {
    const panel = document.querySelector<HTMLElement>('[data-testid="zerodeck-qam-panel"]');
    if (!panel) return null;
    const rect = panel.getBoundingClientRect();
    return {
      left: rect.left,
      right: rect.right,
      innerWidth: window.innerWidth,
      scrollWidth: document.documentElement.scrollWidth,
    };
  });
  expect(metrics, 'the QAM panel is rendered').not.toBeNull();
  if (!metrics) return;
  expect(metrics.left).toBeGreaterThanOrEqual(0);
  expect(metrics.right).toBeLessThanOrEqual(metrics.innerWidth + 0.5);
  expect(metrics.scrollWidth).toBeLessThanOrEqual(metrics.innerWidth);
}

async function keyboardDetailCycle(page: Page): Promise<void> {
  const row = pluginRow(page);
  await expect(row).toBeVisible();
  await row.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('zerodeck-qam-plugin')).toBeVisible();
  await expect
    .poll(() => page.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? null))
    .toBe('Back to plugins');

  await page.keyboard.press('Space');
  await expect(page.getByTestId('zerodeck-plugin-list')).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          document.activeElement?.closest('[data-plugin-name]')?.getAttribute('data-plugin-name') ??
          null,
      ),
    )
    .toBe(PLUGIN_NAME);
}

for (const viewport of VIEWPORTS) {
  test(`overlay panel fits ${viewport.width}x${viewport.height} and keeps keyboard focus`, async ({
    page,
  }) => {
    await page.setViewportSize(viewport);
    await openOverlayWithKeyboard(page);
    await expectPanelFits(page);
    await keyboardDetailCycle(page);
  });

  test(`native panel fits ${viewport.width}x${viewport.height} and reopens with Enter`, async ({
    page,
  }) => {
    await page.setViewportSize(viewport);
    await mountNative(page);
    await expectPanelFits(page);
    await keyboardDetailCycle(page);

    await page.getByRole('button', { name: 'Close ZeroDeck menu' }).click();
    await expect(page.getByTestId('zerodeck-qam-native-landing')).toBeVisible();
    const open = page.getByRole('button', { name: 'Open ZeroDeck' });
    await open.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('zerodeck-qam-panel')).toBeVisible();
    await expectPanelFits(page);
  });
}

test('uninstall dialog is a role dialog, Escape closes it before the panel, and key repeat is ignored', async ({
  page,
}) => {
  await page.setViewportSize({ width: 960, height: 600 });
  let browserDialogs = 0;
  page.on('dialog', async (dialog) => {
    browserDialogs += 1;
    await dialog.dismiss();
  });
  await openOverlayWithKeyboard(page);

  // A repeated activation keydown must not invoke the focused control twice.
  await page.evaluate(() => {
    const tab = document.querySelector<HTMLElement>('#zerodeck-tab-plugins');
    if (!tab) throw new Error('missing Plugins tab');
    const scope = window as unknown as { __zdTabClicks?: number };
    scope.__zdTabClicks = 0;
    tab.addEventListener('click', () => {
      scope.__zdTabClicks = (scope.__zdTabClicks ?? 0) + 1;
    });
    tab.focus();
  });
  await page.keyboard.press('Enter');
  await expect
    .poll(() =>
      page.evaluate(() => (window as unknown as { __zdTabClicks?: number }).__zdTabClicks),
    )
    .toBe(1);
  await page.evaluate(() => {
    const target = document.activeElement as HTMLElement;
    for (let index = 0; index < 4; index += 1) {
      target.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'Enter',
          repeat: true,
          bubbles: true,
          cancelable: true,
        }),
      );
    }
  });
  await expect
    .poll(() =>
      page.evaluate(() => (window as unknown as { __zdTabClicks?: number }).__zdTabClicks),
    )
    .toBe(1);

  const row = pluginRow(page);
  await row.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByTestId('zerodeck-qam-plugin')).toBeVisible();
  await expect(page.getByTestId('ci-echo-result')).toContainText('hello');

  const manage = page.locator('[data-testid="zerodeck-qam-plugin"] summary');
  await manage.focus();
  await page.keyboard.press('Space');
  const uninstall = page.getByTestId('zerodeck-uninstall-plugin');
  await expect(uninstall).toBeVisible();
  await uninstall.focus();
  await page.keyboard.press('Enter');

  const dialog = page.getByRole('dialog', { name: `Remove plugin ${PLUGIN_NAME}?` });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Cancel');
  await expect(dialog).toContainText('Confirm');
  expect(browserDialogs, 'the browser confirm dialog is never used').toBe(0);
  await expect
    .poll(() => page.evaluate(() => document.activeElement?.closest('[role="dialog"]') !== null))
    .toBe(true);

  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(page.getByTestId('zerodeck-qam-panel')).toBeVisible();
  await expect
    .poll(() => page.evaluate(() => document.activeElement?.getAttribute('data-testid') ?? null))
    .toBe('zerodeck-uninstall-plugin');

  await page.keyboard.press('Escape');
  await expect(page.getByTestId('zerodeck-qam-panel')).toHaveCount(0);
  await expect(page.getByTestId('zerodeck-qam-toggle')).toBeVisible();
});

test('focus stays on a plugin row across loader state updates and inventory refresh', async ({
  page,
}) => {
  await page.setViewportSize({ width: 960, height: 600 });
  await openOverlayWithKeyboard(page);
  const row = pluginRow(page);
  await expect(row).toBeVisible();
  await page.evaluate((name) => {
    const button = document.querySelector<HTMLElement>(`[data-plugin-name="${name}"] button`);
    if (!button) throw new Error('missing plugin row');
    button.focus();
    (window as unknown as { __zdFocusedRow?: HTMLElement }).__zdFocusedRow = button;
  }, PLUGIN_NAME);
  try {
    // Simulate a poll/state update through the loader store while the row stays focused.
    await page.evaluate(async () => {
      const loader = (
        window as unknown as {
          DeckyPluginLoader: {
            pluginSummaries: () => Array<Record<string, unknown>>;
            applyInventory: (summaries: Array<Record<string, unknown>>) => Promise<void>;
          };
        }
      ).DeckyPluginLoader;
      const original = loader.pluginSummaries();
      (
        window as unknown as { __zdOriginalSummaries?: Array<Record<string, unknown>> }
      ).__zdOriginalSummaries = original;
      await loader.applyInventory(original.map((summary) => ({ ...summary, state: 'Checking' })));
    });
    await expect(row).toHaveAttribute('aria-label', `Open ${PLUGIN_NAME}, Checking`);
    await expect
      .poll(() =>
        page.evaluate(() => {
          const scope = window as unknown as { __zdFocusedRow?: HTMLElement };
          return document.activeElement === scope.__zdFocusedRow;
        }),
      )
      .toBe(true);

    await page.evaluate(async () => {
      const scope = window as unknown as {
        DeckyPluginLoader: {
          applyInventory: (summaries: Array<Record<string, unknown>>) => Promise<void>;
        };
        __zdOriginalSummaries?: Array<Record<string, unknown>>;
      };
      await scope.DeckyPluginLoader.applyInventory(scope.__zdOriginalSummaries ?? []);
    });
    await expect(row).toHaveAttribute('aria-label', `Open ${PLUGIN_NAME}, Running`);

    await page.evaluate(() => {
      const scope = window as unknown as {
        DeckyBackend?: { call: (route: string, ...args: unknown[]) => Promise<unknown> };
        __zdGetPluginsCalls?: number;
        __zdGetPluginsReplies?: number;
      };
      const router = scope.DeckyBackend;
      if (!router) throw new Error('missing DeckyBackend router');
      const originalCall = router.call.bind(router);
      scope.__zdGetPluginsCalls = 0;
      scope.__zdGetPluginsReplies = 0;
      router.call = async (route: string, ...args: unknown[]) => {
        if (route === 'loader/get_plugins') {
          scope.__zdGetPluginsCalls = (scope.__zdGetPluginsCalls ?? 0) + 1;
        }
        const result = await originalCall(route, ...args);
        if (route === 'loader/get_plugins') {
          scope.__zdGetPluginsReplies = (scope.__zdGetPluginsReplies ?? 0) + 1;
        }
        return result;
      };
    });
    await page.evaluate(() => {
      const loader = (
        window as unknown as { DeckyPluginLoader?: { markInventoryStale?: () => void } }
      ).DeckyPluginLoader;
      loader?.markInventoryStale?.();
    });
    // Prove the stale flag triggered an actual loader/get_plugins round trip before checking focus.
    await expect
      .poll(() =>
        page.evaluate(() => {
          const scope = window as unknown as {
            __zdGetPluginsCalls?: number;
            __zdGetPluginsReplies?: number;
          };
          return {
            calls: scope.__zdGetPluginsCalls ?? 0,
            replies: scope.__zdGetPluginsReplies ?? 0,
          };
        }),
      )
      .toEqual({ calls: 1, replies: 1 });
    await expect
      .poll(() =>
        page.evaluate(() => {
          const scope = window as unknown as { __zdFocusedRow?: HTMLElement };
          const active = document.activeElement as HTMLElement | null;
          return {
            sameNode: active === scope.__zdFocusedRow,
            plugin: active?.closest('[data-plugin-name]')?.getAttribute('data-plugin-name') ?? null,
            connected: scope.__zdFocusedRow?.isConnected ?? false,
          };
        }),
      )
      .toEqual({ sameNode: true, plugin: PLUGIN_NAME, connected: true });
  } finally {
    await page.evaluate(async () => {
      const scope = window as unknown as {
        DeckyPluginLoader?: {
          applyInventory: (summaries: Array<Record<string, unknown>>) => Promise<void>;
        };
        __zdOriginalSummaries?: Array<Record<string, unknown>>;
      };
      if (scope.DeckyPluginLoader && scope.__zdOriginalSummaries) {
        await scope.DeckyPluginLoader.applyInventory(scope.__zdOriginalSummaries);
      }
    });
  }
});

test('file picker fits 320px and focuses a row', async ({ page }) => {
  await page.addInitScript(() => {
    const NativeWebSocket = window.WebSocket;
    const listing = {
      path: '/home/deck',
      realpath: '/home/deck',
      truncated: false,
      files: [
        {
          name: 'plugins',
          path: '/home/deck/plugins',
          realpath: '/home/deck/plugins',
          isdir: true,
          size: 0,
          modified: 1_700_000_000,
        },
        {
          name: 'demo-plugin.zip',
          path: '/home/deck/demo-plugin.zip',
          realpath: '/home/deck/demo-plugin.zip',
          isdir: false,
          size: 1234,
          modified: 1_700_000_000,
        },
      ],
    };
    class FixtureFilePickerWebSocket extends NativeWebSocket {
      override send(data: string | Blob | BufferSource): void {
        if (typeof data === 'string') {
          try {
            const frame = JSON.parse(data) as { type?: number; route?: string; id?: number };
            if (
              frame.type === 0 &&
              frame.route === 'utilities/filepicker' &&
              typeof frame.id === 'number'
            ) {
              const reply = JSON.stringify({ type: 1, id: frame.id, result: listing });
              const socket = this;
              queueMicrotask(() => {
                socket.dispatchEvent(new MessageEvent('message', { data: reply }));
              });
              return;
            }
          } catch {
            // Non-JSON frames keep using the real daemon socket.
          }
        }
        super.send(data);
      }
    }
    Object.defineProperty(window, 'WebSocket', {
      configurable: true,
      writable: true,
      value: FixtureFilePickerWebSocket,
    });
  });

  await page.setViewportSize({ width: 320, height: 600 });
  await openOverlayWithKeyboard(page);
  const install = page.getByTestId('zerodeck-install-local');
  await install.focus();
  await page.keyboard.press('Space');

  const picker = page.locator('[role="dialog"][aria-label="Select a file"]');
  await expect(picker).toBeVisible();
  await expect(picker.locator('button[data-entry-name]').first()).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() =>
        Boolean(
          document.activeElement?.hasAttribute('data-entry-name') &&
          document.activeElement.closest('[role="dialog"][aria-label="Select a file"]'),
        ),
      ),
    )
    .toBe(true);

  const metrics = await page.evaluate(() => {
    const overlay = document.querySelector<HTMLElement>(
      '[role="dialog"][aria-label="Select a file"]',
    );
    const panel = overlay?.firstElementChild as HTMLElement | null;
    if (!panel) return null;
    const rect = panel.getBoundingClientRect();
    return {
      left: rect.left,
      right: rect.right,
      innerWidth: window.innerWidth,
      scrollWidth: document.documentElement.scrollWidth,
    };
  });
  expect(metrics, 'the file picker panel is rendered').not.toBeNull();
  if (!metrics) return;
  expect(metrics.left).toBeGreaterThanOrEqual(0);
  expect(metrics.right).toBeLessThanOrEqual(metrics.innerWidth + 0.5);
  expect(metrics.scrollWidth).toBeLessThanOrEqual(metrics.innerWidth);

  await page.keyboard.press('Escape');
  await expect(picker).toHaveCount(0);
  await expect(page.getByTestId('zerodeck-qam-panel')).toBeVisible();
  await expect
    .poll(() => page.evaluate(() => document.activeElement?.getAttribute('data-testid') ?? null))
    .toBe('zerodeck-install-local');
});
