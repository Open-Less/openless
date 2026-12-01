import { fixtureOrigin } from './support/server';
import { expect, test } from '@playwright/test';
import { openCapsuleStyleSettings, settleNavigation } from './support/navigation';

test('recording capsule retains its size and original pill geometry with translation', async ({
  page,
}) => {
  await page.goto(`${fixtureOrigin}/e2e/fixtures/capsule-motion.html?full&os=mac`);
  await page.waitForFunction(() => (window as any).fixture.hasListener('capsule:state'));
  await page.evaluate(() =>
    (window as any).fixture.emit('capsule:state', {
      state: 'recording',
      level: 0.25,
      translation: true,
      sessionId: 'geometry',
    }),
  );
  const capsule = page.locator('.ol-default-capsule');
  await expect(capsule).toBeVisible();
  await expect(capsule).toHaveCSS('width', '116px');
  await expect(capsule).toHaveCSS('height', '32px');
  await expect(capsule).toHaveCSS('border-radius', '999px');
  await expect(capsule).toHaveCSS('clip-path', 'none');
  for (const button of await capsule.locator('.ol-default-action').all()) {
    await expect(button).toHaveCSS('border-radius', '50%');
    await expect(button).toHaveCSS('clip-path', 'none');
  }
  await page.getByRole('combobox', { name: '翻译目标语言' }).click();
  await expect(page.getByRole('listbox')).toBeVisible();
  await expect(capsule).toHaveCSS('width', '116px');
  await expect(capsule).toHaveCSS('height', '32px');
});

test('settings switches, segmented indicators and popups keep their full outlines', async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto('/');
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置' });
  await dialog.getByRole('button', { name: 'AI 与模型', exact: true }).click();
  await settleNavigation(page);
  const group = dialog.getByRole('group', { name: '识别管线' });
  const indicator = group.locator('.ol-segmented-indicator');
  await expect(indicator).toHaveCSS('clip-path', 'none');
  await expect(group).toHaveCSS('clip-path', 'none');
  await group.getByRole('button', { name: '多模态模式' }).click();
  const frames = await group.evaluate(async (track) => {
    const indicator = track.querySelector<HTMLElement>('.ol-segmented-indicator')!;
    const result: { outside: number; scale: number }[] = [];
    for (let i = 0; i < 18; i++) {
      await new Promise(requestAnimationFrame);
      const outer = track.getBoundingClientRect();
      const inner = indicator.getBoundingClientRect();
      result.push({
        outside: Math.max(0, outer.left - inner.left, inner.right - outer.right),
        scale: new DOMMatrixReadOnly(getComputedStyle(indicator).transform).a,
      });
    }
    return result;
  });
  expect(Math.max(...frames.map((frame) => frame.outside))).toBeLessThan(2);
  expect(frames.every((frame) => Math.abs(frame.scale - 1) < 0.01)).toBe(true);
  await expect
    .poll(() =>
      indicator.evaluate((node) => {
        const selected = node.parentElement!.querySelector<HTMLElement>(
          'button[aria-pressed="true"]',
        )!;
        const a = node.getBoundingClientRect(),
          b = selected.getBoundingClientRect();
        return Math.max(Math.abs(a.left - b.left), Math.abs(a.width - b.width));
      }),
    )
    .toBeLessThan(1.5);
  expect(
    await indicator.evaluate((node) => new DOMMatrixReadOnly(getComputedStyle(node).transform).a),
  ).toBeCloseTo(1, 2);
  await dialog.getByRole('button', { name: '外观与语言', exact: true }).click();
  await settleNavigation(page);
  const toggle = dialog.getByRole('switch', { name: '概览页显示年度活动热力图' });
  await expect(toggle).toHaveCSS('border-radius', '999px');
  await expect(toggle.locator('.ol-switch-thumb')).toHaveCSS('border-radius', '999px');
  await expect(toggle).toHaveCSS('clip-path', 'none');
  const select = dialog.getByRole('combobox', { name: '字体系列' });
  await expect(select).toHaveCSS('clip-path', 'none');
  expect(await select.evaluate((node) => getComputedStyle(node).backgroundColor)).not.toBe(
    'rgba(0, 0, 0, 0)',
  );
  const before = await select.innerText();
  await select.click();
  const popup = page.locator('.ol-select-popup');
  await expect(popup).toBeVisible();
  await expect(popup).toHaveCSS('clip-path', 'none');
  await dialog.getByText('字体与排版', { exact: true }).click();
  await expect(popup).toBeHidden();
  await expect(select).toHaveText(before);
  await select.click();
  await page.getByRole('option', { name: 'Avenir Next · Aptos' }).click();
  await expect(select).toBeFocused();
  await expect(select).toHaveCSS('outline-style', 'none');
  await page.keyboard.press('Tab');
  await page.keyboard.press('Shift+Tab');
  await expect(select).toBeFocused();
  await expect(select).toHaveCSS('outline-style', 'solid');
  const theme = dialog.getByRole('group', { name: '主题' });
  await expect(theme).toHaveCSS('clip-path', 'none');
  await expect(theme).toHaveCSS('border-radius', '24px');
  await expect(theme.locator('.ol-segmented-option').first()).toHaveCSS('border-radius', '20px');
  await expect(theme.locator('.ol-segmented-indicator')).toHaveCSS('clip-path', 'none');
  await page.screenshot({ path: test.info().outputPath('appearance-controls.png') });
  await dialog.getByRole('button', { name: '通用', exact: true }).click();
  await openCapsuleStyleSettings(dialog);
  const capsuleGroup = dialog.locator('.ol-capsule-style-segmented');
  await expect(capsuleGroup).toBeVisible();
  await expect(capsuleGroup).toHaveCSS('clip-path', 'none');
  await expect(capsuleGroup).toHaveCSS('border-radius', '24px');
  await expect(capsuleGroup.locator('.ol-segmented-indicator')).toHaveCSS('border-radius', '20px');
  await expect(capsuleGroup.locator('.ol-segmented-indicator')).toHaveCSS('clip-path', 'none');
  await expect(dialog.locator('.ol-default-capsule')).toHaveCSS('border-radius', '999px');
  await page.screenshot({ path: test.info().outputPath('capsule-settings.png') });
});

test('history list keeps its rounded surface and native trackpad scrolling', async ({
  page,
}) => {
  await page.goto('/');
  await page.getByRole('button', { name: '历史', exact: true }).click();
  await settleNavigation(page);
  const list = page.locator('.ol-history-list');
  await expect(list).toBeVisible();
  const search = list.locator('.ol-history-search');
  const firstRecord = list.locator('[data-history-record]').first();
  await expect(list).toHaveCSS('border-radius', '28px');
  await expect(search).toHaveCSS('border-radius', '16px');
  await expect(firstRecord).toHaveCSS('border-radius', '16px');
  const outer = (await list.boundingBox())!;
  const field = (await search.boundingBox())!;
  const record = (await firstRecord.boundingBox())!;
  expect(field.x - outer.x).toBeCloseTo(field.y - outer.y, 0);
  expect(field.x - outer.x).toBeCloseTo(outer.x + outer.width - field.x - field.width, 0);
  expect(record.x).toBeCloseTo(field.x, 0);
  expect(record.width).toBeCloseTo(field.width, 0);
  const wheelPrevented = await list.locator('.ol-thinscroll').evaluate((node) => {
    const event = new WheelEvent('wheel', { deltaY: 13.25, bubbles: true, cancelable: true });
    node.dispatchEvent(event);
    return event.defaultPrevented;
  });
  expect(wheelPrevented).toBe(false);
  await page.screenshot({ path: test.info().outputPath('history-list.png') });
});

test('correction add uses the compact button material', async ({ page }) => {
  await page.goto('/');
  const tools = page.getByRole('button', { name: '工具', exact: true });
  await tools.click();
  await tools.evaluate(async (node) => {
    await Promise.all(
      node
        .parentElement!.getAnimations({ subtree: true })
        .map((animation) => animation.finished.catch(() => {})),
    );
  });
  const corrections = page.getByRole('button', { name: '纠正规则', exact: true });
  await corrections.click();
  await expect(corrections).toHaveAttribute('aria-current', 'page');
  await expect(page.locator('[data-ol-page="corrections"]')).toHaveAttribute(
    'data-transition-phase',
    'settled',
    { timeout: 15_000 },
  );
  await settleNavigation(page);
  const add = page.getByRole('button', { name: '添加', exact: true });
  await expect(add).toBeVisible();
  expect(await add.evaluate((el) => parseFloat(getComputedStyle(el).borderRadius))).toBeCloseTo(20 * 13 / 14, 2);
  await expect(add).toHaveCSS('clip-path', 'none');
  await page.screenshot({ path: test.info().outputPath('correction-add.png') });
  await expect(add).toHaveAttribute('data-button-variant', 'primary');
});

test('fallback border radii keep shared controls rounded without clipping', async ({ page }) => {
  await page.goto(`${fixtureOrigin}/e2e/fixtures/refinements.html`);
  // Suppress native corner shaping to exercise the plain border-radius geometry on both engines.
  await page.addStyleTag({ content: '* { corner-shape: round !important; }' });
  const cases = [
    [page.getByRole('button', { name: 'Material primary' }), '20px'],
    [page.getByRole('group', { name: 'Choices' }), '24px'],
    [page.getByRole('button', { name: 'One', exact: true }), '20px'],
    [page.locator('.ol-choice-chips .ol-segmented-indicator'), '20px'],
    [page.getByRole('switch', { name: 'Switch 0' }), '999px'],
    [page.getByRole('combobox', { name: 'Long menu' }), '16px'],
  ] as const;
  for (const [control, radius] of cases) {
    await expect(control).toHaveCSS('border-radius', radius);
    await expect(control).toHaveCSS('clip-path', 'none');
  }
});
