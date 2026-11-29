import { fixtureOrigin } from './support/server';
import { openMicrophoneSettings, settleNavigation, settleSelectDismissal } from './support/navigation';
import { test, expect, type Locator, type Page } from '@playwright/test';
import { ASK_ANYTHING_AVAILABLE } from '../src/lib/appVersion';

const fixture = `${fixtureOrigin}/e2e/fixtures/refinements.html`;

test('flat buttons scale with type and respond to hover, press, and keyboard', async ({ page }) => {
  await page.goto(fixture);
  const button = (variant: string) => page.getByRole('button', { name: `Material ${variant}`, exact: true });
  const primary = button('primary');
  const secondary = button('secondary');
  await primary.scrollIntoViewIfNeeded();
  await expect(primary).toHaveCSS('font-size', '14px');
  await expect(primary).toHaveCSS('height', '40px');
  await expect(primary).toHaveCSS('border-radius', '20px');
  await expect(primary).toHaveCSS('padding-inline-start', '18px');
  await expect(primary.locator('svg')).toHaveCSS('width', '16px');
  await expect(primary).toHaveCSS('background-color', 'rgb(9, 9, 11)');
  await expect(secondary).toHaveCSS('font-size', '16px');
  expect(await secondary.evaluate((el) => el.getBoundingClientRect().height)).toBeCloseTo(40 * 16 / 14, 1);
  expect(await secondary.evaluate((el) => parseFloat(getComputedStyle(el).borderRadius))).toBeCloseTo(20 * 16 / 14, 2);
  const tertiary = button('tertiary');
  expect(await tertiary.evaluate((el) => parseFloat(getComputedStyle(el).borderRadius))).toBeCloseTo(20 * 13 / 14, 2);
  await expect(tertiary).toHaveCSS('background-color', 'rgb(244, 244, 245)');
  await expect(button('ghost')).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  for (const variant of ['primary', 'secondary', 'tertiary', 'ghost', 'text']) {
    await expect(button(variant)).toHaveCSS('background-image', 'none');
    await expect(button(variant)).toHaveCSS('box-shadow', 'none');
  }
  await primary.hover();
  await expect(primary).not.toHaveCSS('background-color', 'rgb(9, 9, 11)');
  await expect(primary).toHaveCSS('box-shadow', 'none');
  await page.mouse.down();
  await expect(primary).toHaveCSS('transform', 'matrix(1.018, 0, 0, 0.97, 0, 1)');
  await expect(primary).toHaveCSS('background-image', 'none');
  await expect(primary).toHaveCSS('box-shadow', 'none');
  await page.mouse.up();
  await button('text').hover();
  await expect(button('text').locator('.ol-button-arrow')).toHaveCSS('transform', 'matrix(1, 0, 0, 1, 2, 0)');
  await expect(button('text').locator('.ol-button-label')).toHaveCSS('text-decoration-line', 'underline');
  await primary.focus();
  await page.keyboard.press('Tab');
  await expect(secondary).toBeFocused();
  await expect(secondary).toHaveCSS('outline-width', '2px');
  await expect(button('disabled')).toBeDisabled();
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await primary.hover();
  await page.mouse.down();
  await expect(primary).toHaveCSS('transform', 'none');
  await page.mouse.up();
});

test('style and dictionary action buttons use the shared size-scaled material', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '风格', exact: true }).click();
  await page.getByRole('button', { name: '润色模式', exact: true }).click();
  const importZip = page.getByRole('button', { name: '导入 ZIP' });
  await expect(importZip).toHaveAttribute('data-button-variant', 'primary');
  await expect(importZip).toHaveCSS('border-radius', '20px');
  await expect(importZip).toHaveCSS('height', '40px');
  await expect(page.getByRole('button', { name: '激活', exact: true }).first()).toHaveAttribute('data-button-size', 'sm');
  await page.getByRole('button', { name: '词典', exact: true }).click();
  const dictionary = page.locator('[data-ol-page="vocab"]');
  await expect(dictionary).toHaveAttribute('data-transition-phase', 'settled');
  const select = dictionary.locator('.ol-vocab-select-mode');
  expect(await select.evaluate((el) => parseFloat(getComputedStyle(el).borderRadius))).toBeCloseTo(20 * 13 / 14, 2);
});

async function openShortcuts(page: Page) {
  await page.goto('/');
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '快捷键', exact: true }).click();
  await settleNavigation(page);
}

test('shortcut search remains visible without focus', async ({ page }) => {
  await openShortcuts(page);
  const search = page.getByRole('searchbox', { name: '搜索命令或按键' });
  await expect(search).toHaveCSS('clip-path', 'none');
  await expect(search).toHaveCSS('appearance', 'none');
  await expect(search).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  const frame = search.locator('..');
  await expect(frame).toHaveCSS('border-radius', '12px');
  const colors = await frame.evaluate((element) => ({
    search: getComputedStyle(element).backgroundColor,
    page: getComputedStyle(element.closest('.ol-settings-content') ?? document.body)
      .backgroundColor,
  }));
  expect(colors.search).not.toBe('rgba(0, 0, 0, 0)');
  expect(colors.search).not.toBe(colors.page);
  await search.focus();
  await expect(search).toHaveCSS('clip-path', 'none');
  await search.fill('速记');
  await expect(page.locator('.ol-shortcut-row')).toHaveCount(1);
});

test('awareness settings have a dedicated advanced page', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  await dialog.getByRole('button', { name: /^(高级功能|实验与扩展)$/ }).click();
  await settleNavigation(dialog);
  await dialog.locator('[data-ol-advanced-entry="cursorContext"]').click();
  await expect(dialog.locator('[data-ol-advanced-page="cursorContext"]')).toBeVisible();
  await expect(dialog.getByText('手改学词', { exact: true })).toBeVisible();
  const expression = dialog.getByRole('switch', { name: '学习表达习惯', exact: true });
  await expect(expression).toBeVisible();
  await expect(expression).toHaveAttribute('aria-checked', 'false');
  await expression.click();
  await expect(expression).toHaveAttribute('aria-checked', 'true');
  await dialog.getByRole('button', { name: '清除表达习惯', exact: true }).click();
  const confirmation = page.getByRole('dialog', { name: '清除表达习惯' });
  await expect(confirmation).toBeVisible();
  await confirmation.getByRole('button', { name: '清空', exact: true }).click();
  await expect(confirmation).toHaveCount(0);
  await expect(dialog.getByText('已形成 0 项稳定偏好')).toBeVisible();
});

test('shortcut search and categories live in the flat settings pane; keyboard close preserves exit', async ({
  page,
}) => {
  await openShortcuts(page);
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  await expect(dialog).toHaveCSS('border-radius', '0px');
  expect(await dialog.locator('.ol-shortcuts .ol-card').count()).toBe(0);
  const search = dialog.getByRole('searchbox', { name: '搜索命令或按键' });
  await expect(search).toHaveCSS('opacity', '1');
  await search.fill('速记');
  await expect(dialog.locator('.ol-shortcut-row')).toHaveCount(1);
  await search.fill('NoSuchCommand');
  await expect(dialog.getByText('没有匹配的命令')).toBeVisible();
  await search.fill('');
  await dialog
    .getByRole('navigation', { name: '分类' })
    .getByRole('button', { name: '系统', exact: true })
    .click();
  await expect(dialog.locator('.ol-shortcut-row[role="group"]')).toHaveCount(1);
  await expect(dialog.locator('.ol-shortcut-row[role="group"]')).toContainText('打开 OpenLess');
  await expect(dialog.getByText('Less Computer', { exact: true })).toHaveCount(0);
  await dialog.getByRole('button', { name: '返回应用', exact: true }).press('Enter');
  await expect(dialog).toHaveCount(0);
  await page.getByRole('button', { name: '设置', exact: true }).press('Enter');
  await expect(dialog).toBeVisible();
  await expect(page.locator('.ol-settings-workspace')).toHaveCSS('opacity', '1');
});

test('trackpad input stays native, scrollbar chrome is hidden and scrolling settles', async ({
  page,
}) => {
  // Make overflow deterministic: the test measures delivery, independent of the default viewport.
  await page.setViewportSize({ width: 1300, height: 600 });
  // The wheel distance is asserted in CSS pixels, which match device pixels only at 100%.
  await page.addInitScript(() => localStorage.setItem('ol-font-scale', 'medium'));
  await openShortcuts(page);
  const content = page.locator('.ol-settings-scroll[data-transition-phase="settled"]');
  await expect(content).toHaveCSS('scroll-behavior', 'auto');
  await expect(content).toHaveCSS('scrollbar-width', 'none');
  await content.evaluate((el) => {
    const event = new WheelEvent('wheel', { deltaY: 13.25, bubbles: true, cancelable: true });
    el.dispatchEvent(event);
    el.setAttribute('data-wheel-prevented', String(event.defaultPrevented));
  });
  await expect(content).toHaveAttribute('data-wheel-prevented', 'false');
  await page
    .getByRole('navigation', { name: '设置分类' })
    .getByRole('button', { name: '通用', exact: true })
    .click();
  await openMicrophoneSettings(page);
  await expect(content.locator('.ol-shortcut-binding').first()).toBeVisible();
  await content.hover();
  const destination = await content.evaluate((el) =>
    Math.min(el.scrollTop + 450, el.scrollHeight - el.clientHeight),
  );
  await page.mouse.wheel(0, 450);
  // A single unchanged 120ms sample can still be WebKit's intermediate 11px
  // compositor position. Await the complete clamped native wheel displacement
  // before asserting rest; this is stronger than accepting any positive offset.
  await expect.poll(() => content.evaluate((el) => el.scrollTop)).toBe(destination);
  const stopped = await content.evaluate((el) => el.scrollTop);
  await page.waitForTimeout(160);
  expect(await content.evaluate((el) => el.scrollTop)).toBe(stopped);
});

test('compact typography selects persist font, size and reading width without network fonts', async ({
  page,
}) => {
  const fonts: string[] = [];
  page.on('request', (request) => {
    if (request.resourceType() === 'font') fonts.push(request.url());
  });
  await page.addInitScript(() => {
    if (localStorage.getItem('ol-font-scale') === null) {
      localStorage.setItem('ol-font-scale', 'medium');
    }
  });
  await page.goto('/');
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '外观与语言', exact: true }).click();
  await settleNavigation(page);
  const section = page.locator('.ol-typography');
  await expect(section.getByRole('combobox')).toHaveCount(3);
  await expect(section.getByText('文字用途', { exact: true })).toHaveCount(0);
  await expect(
    section.locator(
      '.ol-font-options, .ol-typography-preview, input[type="search"], input[type="file"]',
    ),
  ).toHaveCount(0);
  expect((await section.boundingBox())!.height).toBeLessThan(280);
  await section.getByRole('combobox', { name: '字体系列' }).click();
  await expect(page.getByRole('listbox')).toBeVisible();
  await expect(section.getByRole('listbox')).toHaveCount(0);
  await page.getByRole('option', { name: 'Avenir Next · Aptos', exact: true }).click();
  await settleSelectDismissal(page);
  await expect(section.getByRole('combobox', { name: '字体系列' })).toBeFocused();
  await section.getByRole('combobox', { name: '阅读宽度' }).press('Enter');
  await page.getByRole('option', { name: '聚焦', exact: true }).click();
  await expect(page.locator('html')).toHaveCSS('--ol-reading-width', '56ch');
  await settleSelectDismissal(page);
  await section.getByRole('combobox', { name: '界面大小' }).click();
  await page.getByRole('option', { name: '110%', exact: true }).click();
  await expect(page.locator('html')).toHaveCSS('--ol-interface-scale', '1.1');
  const stored = await page.evaluate(() => JSON.parse(localStorage.getItem('ol.typography.v1')!));
  expect(stored.fonts).toEqual({
    ui: 'humanist',
    body: 'humanist',
    title: 'humanist',
    numbers: 'humanist',
    code: 'mono',
  });
  await page.reload();
  await expect(page.locator('html')).toHaveCSS('--ol-reading-width', '56ch');
  await expect(page.locator('.ol-viewport-content')).toHaveCSS('zoom', '1.1');
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '外观与语言', exact: true }).click();
  await settleNavigation(page);
  await expect(section.getByRole('combobox', { name: '字体系列' })).toHaveText(
    'Avenir Next · Aptos',
  );
  await section.getByRole('combobox', { name: '字体系列' }).click();
  await page.getByRole('option', { name: '系统默认', exact: true }).click();
  await expect(page.locator('html')).not.toHaveAttribute(
    'style',
    /--ol-font-(sans|body|display|numeric):/,
  );
  expect(fonts).toEqual([]);
});

test('startup has no video and records real navigation-relative milestones', async ({ page }) => {
  const videos: string[] = [];
  page.on('request', (request) => {
    if (/\.mp4/.test(request.url())) videos.push(request.url());
  });
  await page.goto('/');
  await expect(page.getByRole('button', { name: '设置', exact: true })).toBeVisible();
  await expect
    .poll(() => page.evaluate(() => performance.getEntriesByName('openless:interactive').length))
    .toBe(1);
  const marks = await page.evaluate(() =>
    performance
      .getEntriesByType('mark')
      .filter((m) => m.name.startsWith('openless:'))
      .map((m) => ({ name: m.name, at: m.startTime })),
  );
  expect(marks.find((m) => m.name === 'openless:html')!.at).toBeLessThan(
    marks.find((m) => m.name === 'openless:interactive')!.at,
  );
  expect(videos).toEqual([]);
  await expect(page.locator('video')).toHaveCount(0);
});

const styleDestinations = [
  ['润色模式', 'style'],
  ['风格市场', 'marketplace'],
] as const;
const toolDestinations = [
  ['纠正规则', 'corrections'],
  ['翻译', 'translation'],
  ['速记', 'quickNote'],
] as const;

for (const layout of ['desktop', 'narrow'] as const) {
  test(`every main destination and settings category stays readable · ${layout}`, async ({
    page,
  }, info) => {
    const narrow = layout === 'narrow';
    if (narrow) await page.setViewportSize({ width: 375, height: 812 });
    const errors: string[] = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto('/?os=mac');

    const nav = page.locator(narrow ? '.ol-mobile-bottom-nav' : '.ol-sidebar-surface nav');
    const expectDestination = async (id: string) => {
      const heading = page
        .locator(`main [data-ol-page="${id}"][data-transition-phase="settled"]`)
        .getByRole('heading', { level: 1 });
      await expect(heading).toBeVisible();
      await expect(heading).toBeInViewport();
    };
    const visit = async (scope: Locator, name: string, id: string, fromSheet = false) => {
      const button = scope.getByRole('button', { name, exact: true });
      const available = id !== 'selectionAsk' || ASK_ANYTHING_AVAILABLE;
      if (available) {
        await button.click();
      } else {
        await expect(button).toBeDisabled();
        if (fromSheet) await scope.getByRole('button', { name: '关闭', exact: true }).click();
      }
      if (fromSheet) await expect(page.locator('.ol-mobile-navigation-sheet')).toHaveCount(0);
      if (available) await expectDestination(id);
    };

    await expectDestination('overview');
    await visit(nav, '历史', 'history');
    await visit(nav, '概览', 'overview');

    if (narrow) {
      const visitFromSheet = async (sheet: string, name: string, id: string) => {
        await nav.getByRole('button', { name: sheet, exact: true }).click();
        const dialog = page.getByRole('dialog', { name: sheet, exact: true });
        await visit(dialog, name, id, true);
      };
      for (const [name, id] of styleDestinations) await visitFromSheet('风格', name, id);
      await visitFromSheet('更多', '词典', 'vocab');
      for (const [name, id] of toolDestinations) await visitFromSheet('更多', name, id);
    } else {
      await visit(nav, '词典', 'vocab');
      await nav.getByRole('button', { name: '风格', exact: true }).click();
      for (const [name, id] of styleDestinations) await visit(nav, name, id);
      const tools = nav.getByRole('button', { name: '工具', exact: true });
      await tools.click();
      await expect(tools).toHaveAttribute('aria-expanded', 'true');
      await expect(nav.getByRole('button', { name: /^(纠正规则|翻译|速记)$/ })).toHaveText(
        toolDestinations.map(([name]) => name),
      );
      for (const [name, id] of toolDestinations) await visit(nav, name, id);
      await visit(page.locator('.ol-sidebar-surface'), '用量', 'usage');
    }

    await page.getByRole('button', { name: '设置', exact: true }).click();
    const settings = page.getByRole('dialog', { name: '设置', exact: true });
    const categories = settings.getByRole('navigation', { name: '设置分类' });
    for (const name of [
      '通用',
      '快捷键',
      'AI 与模型',
      '云服务',
      '外观与语言',
      '权限与数据',
      '高级功能',
      '关于与更新',
    ]) {
      const entry = categories.getByRole('button', { name, exact: true });
      await entry.click();
      await expect(entry).toHaveAttribute('aria-current', 'page');
      await settleNavigation(settings);
      const heading = settings.getByRole('heading', { name, level: 2, exact: true }).first();
      await expect(heading).toBeVisible();
      await expect(heading).toBeInViewport();
    }
    if (narrow) {
      await categories.getByRole('button', { name: '快捷键', exact: true }).click();
      await settleNavigation(settings);
      const scroll = settings.locator('.ol-settings-scroll[data-transition-phase="settled"]');
      expect(await scroll.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
      await page.screenshot({ path: info.outputPath('refinements-mobile.png') });
      await settings.getByRole('button', { name: '关闭', exact: true }).click();
      await expect(settings).toHaveCount(0);
    }
    expect(errors).toEqual([]);
  });
}

test('dragging closes the old slot, ripples around the landing line, and cancels or keyboard reorders', async ({
  page,
}) => {
  await page.goto(fixture);
  const row = page.locator('[data-row="Beta"]');
  const handle = page.getByRole('button', { name: 'Beta', exact: true });
  const rect = (await handle.boundingBox())!;
  const rowTop = (await row.boundingBox())!.y;
  const rowWidth = (await row.boundingBox())!.width;
  const line = page.locator('.ol-reorder-line[data-visible]');
  const third = page.locator('[data-row="Gamma"]');
  const initial = (await third.boundingBox())!.y;
  await handle.hover();
  await expect(handle).toHaveCSS('cursor', 'pointer');
  await page.mouse.move(rect.x + rect.width / 2, rect.y + rect.height / 2);
  await page.mouse.down();
  await expect(line).toHaveCount(0);
  await expect(row).toHaveAttribute('data-reordering', 'active');
  await expect(page.locator('body')).toHaveCSS('cursor', 'grabbing');
  await page.mouse.move(rect.x + rect.width / 2, rect.y + rect.height / 2 + 60, { steps: 4 });
  await expect(line).toBeVisible();
  await expect.poll(async () => Math.abs((await row.boundingBox())!.width - rowWidth * 0.9)).toBeLessThan(1);
  await expect.poll(async () => Math.abs((await row.boundingBox())!.y - rowTop - 60)).toBeLessThan(1);
  await expect.poll(async () => initial - (await third.boundingBox())!.y).toBeGreaterThan(77);
  await page.mouse.move(rect.x + rect.width / 2, rect.y + rect.height / 2, { steps: 4 });
  await expect(line).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await expect(page.locator('[data-reordering]')).toHaveCount(0);
  await expect(page.getByTestId('commits')).toHaveText('0');
  expect(
    await page
      .locator('[data-row]')
      .evaluateAll((elements) => elements.map((el) => el.getAttribute('data-row'))),
  ).toEqual(['Alpha', 'Beta', 'Gamma', 'Delta']);
  await handle.press('ArrowDown');
  await expect(page.getByTestId('commits')).toHaveText('1');
  expect(
    await page
      .locator('[data-row]')
      .evaluateAll((elements) => elements.map((el) => el.getAttribute('data-row'))),
  ).toEqual(['Alpha', 'Gamma', 'Beta', 'Delta']);
  await expect(handle).toBeFocused();
});

test('switch ripple never changes sibling state; keyboard and reduced motion suppress it', async ({
  page,
}) => {
  await page.goto(fixture);
  await page.getByRole('switch', { name: 'Switch 0' }).click();
  await expect(page.getByRole('switch', { name: 'Switch 0' })).toHaveAttribute(
    'aria-checked',
    'true',
  );
  await expect(page.getByRole('switch', { name: 'Switch 1' })).toHaveAttribute(
    'aria-checked',
    'true',
  );
  await expect(page.getByRole('switch', { name: 'Switch 2' })).toHaveAttribute(
    'aria-checked',
    'false',
  );
  await page.waitForTimeout(350);
  await page.getByRole('switch', { name: 'Switch 0' }).press('Enter');
  expect(
    await page
      .getByRole('switch', { name: 'Switch 1' })
      .evaluate((el) => el.getAnimations().length),
  ).toBe(0);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('switch', { name: 'Switch 0' }).click();
  expect(
    await page
      .getByRole('switch', { name: 'Switch 1' })
      .evaluate((el) => el.getAnimations().length),
  ).toBe(0);
});

test('text height grows with contents and chips give the selection actual layout space', async ({
  page,
}) => {
  await page.goto(fixture);
  const clip = page.locator('.ol-expandable-text-clip');
  const initial = (await clip.boundingBox())!.height;
  await page.getByRole('button', { name: '展开全文' }).click();
  await expect(page.getByRole('button', { name: '收起' })).toHaveAttribute('aria-expanded', 'true');
  await expect.poll(async () => (await clip.boundingBox())!.height).toBeGreaterThan(initial * 3);
  // This assertion concerns layout space, not the temporary FLIP/scale
  // transforms applied by Framer Motion (which WebKit samples fractionally).
  const before = await page
    .getByRole('button', { name: 'Three', exact: true })
    .evaluate((el) => (el as HTMLElement).offsetLeft);
  await page.getByRole('button', { name: 'Two', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Two', exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  const selected = await page.getByRole('button', { name: 'Two', exact: true }).evaluate((el) => ({
    x: (el as HTMLElement).offsetLeft,
    width: (el as HTMLElement).offsetWidth,
  }));
  const last = await page
    .getByRole('button', { name: 'Three', exact: true })
    .evaluate((el) => (el as HTMLElement).offsetLeft);
  expect(selected.x + selected.width).toBeLessThan(last);
  expect(last).toBeGreaterThanOrEqual(before - 1);
});

test('swipe departure is directional, removable and undoable', async ({ page }) => {
  await page.goto(fixture);
  const card = page.getByTestId('card');
  await card.scrollIntoViewIfNeeded();
  const rect = (await card.boundingBox())!;
  await page.mouse.move(rect.x + 100, rect.y + 70);
  await page.mouse.down();
  await page.mouse.move(rect.x + 270, rect.y + 70, { steps: 12 });
  await expect
    .poll(() =>
      card.evaluate((element) => new DOMMatrixReadOnly(getComputedStyle(element).transform).m41),
    )
    .toBeGreaterThan(120);
  await page.mouse.up();
  await expect(card).toHaveCount(0);
  await page.getByRole('button', { name: 'Undo', exact: true }).click();
  await expect(card).toBeVisible();
});

test('buttons and segmented controls use smooth corners where supported', async ({ page }) => {
  await page.goto(fixture);
  const supportsCorners = await page.evaluate(() => CSS.supports('corner-shape', 'superellipse(1.5)'));
  const track = page.getByRole('group', { name: 'Choices' });
  const option = track.getByRole('button', { name: 'One', exact: true });
  const indicator = track.locator('.ol-segmented-indicator');
  const button = page.getByRole('button', { name: 'Material primary' });
  await expect(track).toHaveCSS('border-radius', '24px');
  await expect(option).toHaveCSS('border-radius', '20px');
  await expect(indicator).toHaveCSS('border-radius', '20px');
  for (const control of [track, option, indicator, button]) {
    await expect(control).toHaveCSS('clip-path', 'none');
    if (supportsCorners) await expect(control).toHaveCSS('corner-shape', 'superellipse(1.5)');
  }
  await page.getByRole('button', { name: 'Open modal fixture', exact: true }).click();
  const dialog = page.locator('.ol-dialog-card');
  await expect(dialog).toHaveCSS('border-radius', '32px');
  await expect(dialog).toHaveCSS('clip-path', 'none');
  if (supportsCorners) await expect(dialog).toHaveCSS('corner-shape', 'superellipse(1.25)');
});

test('dark buttons use theme surfaces and readable foreground colors', async ({ page }) => {
  await page.goto(fixture);
  await page.locator('html').evaluate((root) => root.setAttribute('data-ol-theme', 'dark'));
  const primary = page.getByRole('button', { name: 'Material primary' });
  const secondary = page.getByRole('button', { name: 'Material secondary' });
  const tertiary = page.getByRole('button', { name: 'Material tertiary' });
  await expect(primary).toHaveCSS('background-color', 'rgb(59, 130, 246)');
  await expect(primary).toHaveCSS('color', 'rgb(248, 251, 255)');
  const contrast = await primary.evaluate((element) => {
    const luminance = (color: string) => {
      const channels = color.match(/[\d.]+/g)!.map((channel) => Number(channel) / 255);
      return channels.reduce((sum, channel, index) => {
        const linear = channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
        return sum + linear * [0.2126, 0.7152, 0.0722][index];
      }, 0);
    };
    const style = getComputedStyle(element);
    return (luminance(style.color) + 0.05) / (luminance(style.backgroundColor) + 0.05);
  });
  expect(contrast).toBeGreaterThan(3.5);
  await expect(secondary).toHaveCSS('background-color', 'rgb(42, 42, 46)');
  await expect(secondary).toHaveCSS('border-top-color', 'rgb(63, 63, 70)');
  await expect(secondary).toHaveCSS('color', 'rgb(250, 250, 250)');
  await expect(tertiary).toHaveCSS('background-color', 'rgba(226, 232, 240, 0.1)');
  await expect(tertiary).toHaveCSS('color', 'rgb(250, 250, 250)');
  for (const button of [primary, secondary, tertiary]) {
    await expect(button).toHaveCSS('background-image', 'none');
    await expect(button).toHaveCSS('box-shadow', 'none');
  }
});
