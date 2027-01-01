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
    const claim = page.locator('.zd-bench-claim');
    await expect(claim).toHaveText(/^Decky Loader is \d+\.\d{2}× faster on raw throughput$/);
    await expect(claim).not.toContainText('startup');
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
    const startupDetail = await page
      .locator('[data-stat="startup"] .zd-bench-stat-detail')
      .innerText();
    expect(startupDetail).toMatch(/\d+\.\d{2}\u00a0ms\u00a0vs\u00a0\d+\.\d{2}\u00a0ms/);
    const memoryDetail = await page
      .locator('[data-stat="memory"] .zd-bench-stat-detail')
      .innerText();
    expect(memoryDetail).toMatch(/\d+\.\d{2}\u00a0MiB\u00a0vs\u00a0\d+\.\d{2}\u00a0MiB/);
    const throughputDetail = await page
      .locator('[data-stat="throughput"] .zd-bench-stat-detail')
      .innerText();
    expect(throughputDetail).toMatch(/\d,\d{3}\.\d{2}\u00a0req\/s/);

    const lossBlocks = page.locator('.zd-bench-stat-block--loss');
    await expect(lossBlocks).toHaveCount(1);
    await expect(lossBlocks.first()).toHaveAttribute('data-stat', 'throughput');
    const tag = lossBlocks.first().locator('.zd-bench-stat-tag');
    await expect(tag).toHaveText('DECKY FASTER');
    const tagStyle = await tag.evaluate((element) => {
      const style = getComputedStyle(element);
      return {
        backgroundColor: style.backgroundColor,
        backgroundImage: style.backgroundImage,
        borderStyle: style.borderTopStyle,
      };
    });
    expect(tagStyle.backgroundColor).toBe('rgb(10, 10, 10)');
    expect(tagStyle.backgroundImage).toContain('repeating-linear-gradient');
    expect(tagStyle.borderStyle).not.toBe('none');
  });

  test('stat blocks align head and sublabel heights at 1280 and 390', async ({ page }) => {
    for (const viewport of [
      { width: 1280, height: 800 },
      { width: 390, height: 844 },
    ]) {
      await page.setViewportSize(viewport);
      await page.goto(`${BASE}/benchmarks/`);
      const boxes = await page.locator('.zd-bench-stat-block').evaluateAll((elements) =>
        elements.map((element) => {
          const head = element.querySelector('.zd-bench-stat-head')?.getBoundingClientRect();
          const detail = element.querySelector('.zd-bench-stat-detail')?.getBoundingClientRect();
          return {
            headHeight: head?.height ?? 0,
            detailHeight: detail?.height ?? 0,
          };
        }),
      );
      expect(boxes).toHaveLength(4);
      const headHeights = boxes.map((box) => Math.round(box.headHeight * 10));
      const detailHeights = boxes.map((box) => Math.round(box.detailHeight * 10));
      expect(new Set(headHeights).size, `${viewport.width} head heights`).toBe(1);
      expect(new Set(detailHeights).size, `${viewport.width} detail heights`).toBe(1);
    }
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
    await expect(row.locator('[data-player="zerodeck"] .zd-bench-value')).toHaveText(
      /\d+\.\d{2}\u00a0MiB/,
    );

    const throughputRow = page.locator('[data-metric-id="throughput_rps"]');
    await expect(throughputRow.locator('[data-player="zerodeck"] .zd-bench-value')).toHaveText(
      /\d,\d{3}\.\d{2}\u00a0req\/s/,
    );

    const lossRow = page.locator('[data-metric-id="echo_ms_p50"]');
    await expect(lossRow).toHaveClass(/zd-bench-metric--loss/);
    await expect(lossRow.locator('.zd-bench-factor')).toHaveClass(/zd-bench-factor--loss/);
    await expect(lossRow.locator('.zd-bench-factor--loss')).toContainText('rival faster');
    const lossFactorStyle = await lossRow.locator('.zd-bench-factor--loss').evaluate((element) => {
      const style = getComputedStyle(element);
      return style.backgroundImage;
    });
    expect(lossFactorStyle).toContain('repeating-linear-gradient');
    await expect(lossRow.locator('.zd-bench-loss-note')).toContainText('Rival is better');
  });

  test('credibility strip stays compact, neutral and links the raw JSON snapshot', async ({
    page,
  }) => {
    await page.goto(`${BASE}/benchmarks/`);
    const cred = page.locator('.zd-bench-cred');
    await expect(cred).toContainText('local-docker');
    await expect(cred).toContainText('v2 / common-v1');
    await expect(cred).toContainText(/2027-\d{2}-\d{2}T/);
    await expect(cred.locator('a')).toHaveAttribute('href', `${BASE}/benchmarks/latest.json`);
    const colors = await cred.evaluate((element) => {
      const labels = Array.from(element.querySelectorAll('dt')).map(
        (label) => getComputedStyle(label).color,
      );
      const link = element.querySelector('a');
      return { labels, link: link ? getComputedStyle(link).color : '' };
    });
    expect(new Set(colors.labels).size).toBe(1);
    expect(colors.labels[0]).not.toBe('rgb(255, 66, 88)');
    expect(colors.link).toBe('rgb(255, 66, 88)');
    const raw = await page.request.get(`${BASE}/benchmarks/latest.json`);
    expect(raw.ok()).toBeTruthy();
    const json = await raw.json();
    expect(json.schema_version).toBe(2);
    expect(json.rivals[0].display_name).toBe('Decky Loader');
  });

  test('landing teaser sells the comparison from named ratios above the fold', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(`${BASE}/`);
    const teaser = page.locator('#benchmarks.zd-bench-teaser');
    await expect(teaser).toBeVisible();
    const line = teaser.locator('.zd-bench-teaser-line');
    await expect(line).toContainText(/× smaller binary/);
    await expect(line).toContainText(/× faster startup/);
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
