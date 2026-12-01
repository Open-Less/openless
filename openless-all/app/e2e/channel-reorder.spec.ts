import { expect, test, type Locator, type Page } from '@playwright/test';
import { settleNavigation } from './support/navigation';

const cards = (list: Locator) => list.locator('[data-channel-id]');
const ids = (list: Locator) => cards(list).evaluateAll((rows) => rows.map((row) => row.getAttribute('data-channel-id')));

async function openTraditionalChannels(page: Page, view: string) {
  await page.goto('/?os=mac&frame=0');
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: 'AI 与模型', exact: true }).click();
  await settleNavigation(page);
  await page.getByRole('button', { name: '传统模式', exact: true }).click();
  await page.locator('.ol-service-views').getByRole('button', { name: view, exact: true }).click();
  await settleNavigation(page);
  const list = page.locator('.ol-settings-surface .ol-reorder-list:visible');
  await expect(cards(list)).toHaveCount(3);
  return list;
}

async function dragFirstToSecond(page: Page, list: Locator) {
  const handle = cards(list).first().locator('.ol-drag-handle');
  await handle.scrollIntoViewIfNeeded();
  const start = (await handle.boundingBox())!;
  const first = (await cards(list).first().boundingBox())!;
  const second = (await cards(list).nth(1).boundingBox())!;
  const x = start.x + start.width / 2;
  const y = start.y + start.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + second.y - first.y, { steps: 5 });
  await expect(list.locator('.ol-reorder-line[data-visible]')).toBeVisible();
}

test('traditional speech recognition reorders enabled channels, cancels on Escape and outside, then saves', async ({ page }) => {
  const list = await openTraditionalChannels(page, '语音识别');
  const original = await ids(list);
  const reordered = [original[1], original[0], original[2]];
  await dragFirstToSecond(page, list);
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(list.locator('[data-reordering]')).toHaveCount(0);
  expect(await ids(list)).toEqual(original);

  await dragFirstToSecond(page, list);
  const bounds = (await list.boundingBox())!;
  await page.mouse.move(bounds.x - 12, bounds.y + bounds.height / 2);
  await page.mouse.up();
  await expect(list.locator('[data-reordering]')).toHaveCount(0);
  expect(await ids(list)).toEqual(original);

  await dragFirstToSecond(page, list);
  await page.mouse.up();
  await expect.poll(() => ids(list)).toEqual(reordered);
  await expect(cards(list).first()).toHaveAttribute('data-channel-active', 'true');
  await page.locator('.ol-service-views').getByRole('button', { name: '语言模型', exact: true }).click();
  await settleNavigation(page);
  await page.locator('.ol-service-views').getByRole('button', { name: '语音识别', exact: true }).click();
  await settleNavigation(page);
  await expect.poll(() => ids(list)).toEqual(reordered);
});

test('traditional language models show only the line with reduced motion and support focused arrow reordering', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const list = await openTraditionalChannels(page, '语言模型');
  const original = await ids(list);
  await dragFirstToSecond(page, list);
  await expect(list.locator('[data-reordering="active"]')).toHaveCount(0);
  await expect(cards(list).first()).toHaveCSS('transform', 'none');
  const line = list.locator('.ol-reorder-line[data-visible]');
  expect(await line.evaluate((element) => getComputedStyle(element, '::before').opacity)).toBe('0.15');
  await page.mouse.up();
  await expect.poll(() => ids(list)).toEqual([original[1], original[0], original[2]]);
  await expect(list.locator('.ol-reorder-line')).toHaveCount(0);

  const moved = list.locator(`[data-channel-id="${original[0]}"] .ol-drag-handle`);
  await expect(moved).toBeFocused();
  await moved.press('ArrowDown');
  expect(await ids(list)).toEqual([original[1], original[0], original[2]]);
  await moved.press('ArrowUp');
  await expect.poll(() => ids(list)).toEqual(original);
  await expect(moved).toBeFocused();
});
