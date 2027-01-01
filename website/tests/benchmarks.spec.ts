import { expect, test } from '@playwright/test';

const BASE = '/zerodeck';

test.describe('benchmarks comparison page', () => {
  test('hero answers who is faster with computed stat blocks and an honest throughput loss', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(`${BASE}/benchmarks/`);
    await expect(page.getByRole('heading', { level: 1 })).toContainText(
      'ZeroDeck vs Decky Loader v4.0.0',
    );
    await expect(page.locator('.zd-bench-claim')).toContainText('×');
    const blocks = page.locator('.zd-bench-stat-block');
    await expect(blocks).toHaveCount(4);
    const keys = await blocks.evaluateAll((elements) =>
      elements.map((element) => element.getAttribute('data-stat')),
    );
    expect(keys).toEqual(['startup', 'size', 'memory', 'throughput']);
    const startupValue = await page
      .locator('[data-stat="startup"] .zd-bench-stat-value')
      .innerText();
    expect(startupValue).toMatch(/^\d+\.\d{2}×$/);
    const lossBlocks = page.locator('.zd-bench-stat-block--loss');
    await expect(lossBlocks).toHaveCount(1);
    await expect(lossBlocks.first()).toHaveAttribute('data-stat', 'throughput');
    await expect(lossBlocks.first()).toContainText('rival wins');
  });

  test('sections run summary, startup, size, memory, rpc and method in order', async ({ page }) => {
    await page.goto(`${BASE}/benchmarks/`);
    const ids = await page
      .locator('main section')
      .evaluateAll((sections) => sections.map((section) => section.id));
    const expectedOrder = ['summary', 'startup', 'size', 'memory', 'rpc', 'method'];
    let previous = -1;
    for (const id of expectedOrder) {
      const index = ids.indexOf(id);
      expect(index, `${id} section must exist`).toBeGreaterThan(previous);
      previous = index;
    }
    const navLinks = await page
      .locator('.zd-bench-tabs a')
      .evaluateAll((links) => links.map((link) => link.getAttribute('href')));
    expect(navLinks).toEqual(
      expect.arrayContaining([
        '#summary',
        '#startup',
        '#size',
        '#memory',
        '#rpc',
        '#not-measured',
        '#method',
      ]),
    );
  });

  test('metric rows lead with ZeroDeck, keep the rival hatch and label losses', async ({
    page,
  }) => {
    await page.goto(`${BASE}/benchmarks/`);
    const row = page.locator('[data-metric-id="binary_bytes"]');
    const players = await row
      .locator('[data-player]')
      .evaluateAll((elements) => elements.map((element) => element.getAttribute('data-player')));
    expect(players).toEqual(['zerodeck', 'decky']);
    await expect(row.locator('.zd-bench-bar--zero')).toHaveCount(1);
    await expect(row.locator('.zd-bench-bar--rival')).toHaveCount(1);
    const barStyle = await row.locator('.zd-bench-bar--zero').evaluate((element) => {
      const style = getComputedStyle(element);
      return {
        inlineWidth: element.getAttribute('style') ?? '',
        backgroundImage: style.backgroundImage,
      };
    });
    expect(barStyle.inlineWidth).toMatch(/width: \d+\.\d{2}%/);
    expect(barStyle.backgroundImage).toContain('repeating-linear-gradient');
    await expect(row.locator('.zd-bench-factor')).toContainText('× smaller');

    const lossRow = page.locator('[data-metric-id="echo_ms_p50"]');
    await expect(lossRow).toHaveClass(/zd-bench-metric--loss/);
    await expect(lossRow.locator('.zd-bench-factor')).toHaveClass(/zd-bench-factor--loss/);
    await expect(lossRow.locator('.zd-bench-factor--loss')).toContainText('rival faster');
    await expect(lossRow.locator('.zd-bench-loss-note')).toContainText('Rival is better');
  });

  test('credibility strip stays compact and links the raw JSON snapshot', async ({ page }) => {
    await page.goto(`${BASE}/benchmarks/`);
    const cred = page.locator('.zd-bench-cred');
    await expect(cred).toContainText('local-docker');
    await expect(cred).toContainText('v2 / common-v1');
    await expect(cred).toContainText(/2027-\d{2}-\d{2}T/);
    await expect(cred.locator('a')).toHaveAttribute('href', `${BASE}/benchmarks/latest.json`);
    const raw = await page.request.get(`${BASE}/benchmarks/latest.json`);
    expect(raw.ok()).toBeTruthy();
    const json = await raw.json();
    expect(json.schema_version).toBe(2);
    expect(json.rivals[0].display_name).toBe('Decky Loader');
  });

  test('landing teaser sells the comparison from real ratios above the fold', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(`${BASE}/`);
    const teaser = page.locator('#benchmarks.zd-bench-teaser');
    await expect(teaser).toBeVisible();
    const line = teaser.locator('.zd-bench-teaser-line');
    await expect(line).toContainText(/× smaller/);
    await expect(line).toContainText(/× faster/);
    await expect(line).toContainText('Decky Loader v4.0.0');
    await expect(teaser.getByRole('link', { name: /full results/ })).toHaveAttribute(
      'href',
      `${BASE}/benchmarks/`,
    );
    const box = await teaser.boundingBox();
    expect(box).not.toBeNull();
    expect(box?.y ?? 0).toBeLessThan(800);
  });

  test('benchmarks page fits a 320px viewport without horizontal overflow', async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 600 });
    await page.goto(`${BASE}/benchmarks/`);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow).toBeLessThanOrEqual(0);
  });
});
