import { readFileSync } from 'node:fs';
import { fixtureOrigin } from './support/server';
import { expect, test, type Page } from '@playwright/test';
import {
  desktopGuideDe,
  desktopGuideEn,
  desktopGuideEs,
  desktopGuideFr,
  desktopGuideJa,
  desktopGuideKo,
  desktopGuideZhCN,
  desktopGuideZhTW,
} from '../src/i18n/desktopGuide';
import { GUIDE_VIDEOS } from '../src/features/onboarding/guideVideos';

const active = (page: Page) =>
  page.locator('.ol-guide-reading:not([aria-hidden="true"]) .ol-guide-turn');
const fixtureUrl = `${fixtureOrigin}/e2e/fixtures/desktop-onboarding.html?os=mac`;
const tutorialMedia = 'https://openless.top/assets/docs/media/*.mp4';
async function start(page: Page) {
  await page.goto('/?onboarding=1&os=mac');
  await page.getByRole('button', { name: '开始吧', exact: true }).click();
}
async function reachMode(page: Page) {
  await start(page);
  await page.getByRole('button', { name: '稍后配置', exact: true }).click();
  await page.getByRole('button', { name: '稍后配置', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'mode');
}

test('an existing user can reopen the guide from Settings at the welcome step', async ({ page }) => {
  await page.goto('/?os=mac');
  await expect(page.getByRole('button', { name: '重新打开入门引导', exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const settings = page.getByRole('dialog', { name: '设置', exact: true });
  await settings.getByRole('button', { name: '权限与数据', exact: true }).click();
  await settings.getByRole('button', { name: '重新打开入门引导', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'welcome');
  await expect(active(page)).not.toContainText('自动风格');
  await expect(active(page)).not.toContainText('自动插入素材');
  await expect(page.getByRole('button', { name: '开始吧', exact: true })).toBeVisible();
});

for (const os of ['mac', 'win']) {
  test(`${os}: the complete standard guide retains answers, saves a shortcut, and hands off to the app`, async ({
    page,
  }) => {
    const errors: string[] = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.route(tutorialMedia, (route) => route.abort());
    await page.goto(`/?onboarding=1&os=${os}`);
    await expect(page.locator('.ol-guide-history')).toHaveCount(0);
    await expect(page.locator('.ol-guide-interaction')).not.toContainText('共');
    await page.getByRole('textbox', { name: '怎么称呼你？（选填）' }).fill('Ada');
    await page.getByRole('button', { name: '开始吧', exact: true }).click();
    await page.getByRole('button', { name: '体验授权' }).click();
    await expect(active(page)).toHaveAttribute('data-guide-step', 'microphone');
    await page.getByRole('button', { name: '继续', exact: true }).click();
    if (os === 'mac') {
      await page.getByRole('button', { name: '稍后配置', exact: true }).click();
    } else {
      await expect(active(page)).toHaveAttribute('data-guide-step', 'mode');
      await expect(page.locator('[data-guide-step="accessibility"]')).toHaveCount(0);
    }
    await page.getByRole('button', { name: '继续', exact: true }).click();
    await page.getByRole('button', { name: '配置服务', exact: true }).click();
    await expect(page.locator('.ol-model-setup-dialog')).toBeVisible();
    await page
      .locator('.ol-model-setup-footer')
      .getByRole('button', { name: '完成', exact: true })
      .click();
    await expect(page.locator('.ol-model-setup-dialog')).toHaveCount(0);
    await page.getByRole('button', { name: '保存并继续', exact: true }).click();
    await expect(active(page)).toHaveAttribute('data-guide-step', 'polish');
    await page.getByRole('button', { name: '稍后配置', exact: true }).click();
    await expect(active(page)).toHaveAttribute('data-guide-step', 'shortcut');
    if (os === 'win') await expect(active(page)).toContainText('鼠标侧键（Mouse4 / Mouse5）');
    const recorder = active(page).locator('.ol-shortcut-recorder');
    await recorder.getByRole('button').first().click();
    if (os === 'win') {
      await page.locator('.ol-shortcut-recording').dispatchEvent('mousedown', { button: 3 });
      await expect(recorder).toContainText('Mouse4');
      await recorder.getByRole('button').first().click();
    }
    await page.keyboard.press('F8');
    await expect(recorder).toContainText('F8');
    await page.getByRole('button', { name: '就用这个快捷键', exact: true }).click();
    await expect(active(page)).toHaveAttribute('data-guide-step', 'tutorialShortcut');
    await expect(active(page).getByRole('heading', { name: '按下 F8 使用', exact: true })).toBeVisible();
    await expect(active(page).locator('.ol-guide-video[data-empty="true"]')).toBeVisible();
    await expect(page.getByRole('button', { name: '稍后配置', exact: true })).toHaveCount(0);
    await page.getByRole('button', { name: '上一步', exact: true }).click();
    await expect(active(page)).toHaveAttribute('data-guide-step', 'shortcut');
    await page.getByRole('button', { name: '就用这个快捷键', exact: true }).click();
    await page.getByRole('button', { name: '继续', exact: true }).click();
    await expect(active(page)).toHaveAttribute('data-guide-step', 'tutorialAdvanced');
    await expect(active(page).getByRole('heading', { name: '让听写更顺手', exact: true })).toBeVisible();
    await page.getByRole('button', { name: '继续', exact: true }).click();
    await expect(active(page)).toHaveAttribute('data-guide-step', 'tutorialMaterials');
    await expect(active(page).getByRole('heading', { name: '自动插入素材', exact: true })).toBeVisible();
    await page.getByRole('button', { name: '继续', exact: true }).click();
    await expect(active(page)).toHaveAttribute('data-guide-step', 'finish');
    await expect(active(page).getByRole('heading')).toHaveAccessibleName('准备好慢慢探索了，Ada');
    await expect(active(page)).toContainText('还有一些内容留待配置');
    await page.getByRole('button', { name: '进入 OpenLess', exact: true }).click();
    await expect(page.getByRole('heading', { name: '今日概览', exact: true })).toBeVisible();
    await expect(page.locator('.ol-onboarding-layer')).toHaveCount(0);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(errors).toEqual([]);
  });
}

test('any step can defer the whole guide without a provider nag', async ({ page }) => {
  await start(page);
  await page.getByRole('button', { name: '先去看看', exact: true }).click();
  await expect(page.getByRole('heading', { name: '今日概览', exact: true })).toBeVisible();
  await expect(page.locator('.ol-guide')).toHaveCount(0);
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect(await page.evaluate(() => localStorage.getItem('ol.desktopOnboarding.v1'))).toBeNull();
  await page.reload();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'welcome');
});

test('the audio-model path removes the unused writing step and never reports an unconfigured service as done', async ({
  page,
}) => {
  await reachMode(page);
  await page.getByRole('button', { name: /一个多模态模型/ }).click();
  await page.getByRole('button', { name: '继续', exact: true }).click();
  await page.getByRole('button', { name: '保存并继续', exact: true }).click();
  await expect(active(page).getByRole('alert')).toContainText('请先完成服务配置');
  await page.getByRole('button', { name: '稍后配置', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'shortcut');
  await expect(page.locator('[data-guide-step="polish"]')).toHaveCount(0);
});

test('a narrow reduced-motion guide preserves controls, answers, and keyboard focus', async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 700 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await start(page);
  await expect(active(page).getByRole('heading')).toBeFocused();
  await expect(active(page)).toHaveCSS('animation-name', 'none');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  const footer = page.locator('.ol-guide-footer');
  const bounds = await footer.boundingBox();
  expect(bounds!.y + bounds!.height).toBeLessThanOrEqual(701);
  await page.getByRole('button', { name: '上一步', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'welcome');
  await expect(active(page).getByRole('textbox')).toBeVisible();
});

for (const entry of ['setup', 'tutorial-only']) {
  test(`${entry}: tutorial videos preload before navigation and play without a click`, async ({
    page,
  }) => {
    const clip = readFileSync(new URL('./fixtures/media/tutorial-playback.webm', import.meta.url));
    const requested = new Set<string>();
    const firstVideo = Promise.withResolvers<void>();
    await page.route(tutorialMedia, async (route) => {
      const request = route.request();
      requested.add(request.url());
      // Withhold the first clip while checking that both later clips have started.
      if (request.url() === GUIDE_VIDEOS.shortcut.src) await firstVideo.promise;
      const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers().range ?? '');
      if (!range) {
        await route.fulfill({ contentType: 'video/webm', body: clip });
        return;
      }
      const start = Number(range[1]);
      const end = range[2] ? Math.min(Number(range[2]), clip.length - 1) : clip.length - 1;
      await route.fulfill({
        status: 206,
        contentType: 'video/webm',
        headers: { 'content-range': `bytes ${start}-${end}/${clip.length}` },
        body: clip.subarray(start, end + 1),
      });
    });
    try {
      if (entry === 'setup') {
        await page.addInitScript(() => {
          localStorage.setItem('ol.desktopOnboarding.v1', JSON.stringify({ version: 1, step: 'shortcut' }));
        });
        await page.goto(fixtureUrl, { waitUntil: 'domcontentloaded' });
        await expect(active(page)).toHaveAttribute('data-guide-step', 'shortcut');
        await expect(page.locator('.ol-guide video')).toHaveCount(0);
      } else {
        await page.goto('/?onboarding=tutorial&os=mac', { waitUntil: 'domcontentloaded' });
      }
      await expect
        .poll(() => [...requested].sort())
        .toEqual(Object.values(GUIDE_VIDEOS).map(({ src }) => src).sort());
    } finally {
      firstVideo.resolve();
    }

    if (entry === 'setup') {
      await page.getByRole('button', { name: '就用这个快捷键', exact: true }).click();
    }
    const video = active(page).locator('video');
    for (const key of ['shortcut', 'advanced', 'materials'] as const) {
      await expect(video).toHaveAttribute('src', GUIDE_VIDEOS[key].src!);
      await expect
        .poll(() => video.evaluate((element) => element.muted && !element.paused && element.currentTime))
        .toBeGreaterThan(0.1);
      if (key !== 'materials') await page.getByRole('button', { name: '继续', exact: true }).click();
    }
  });
}

for (const [locale, guide] of Object.entries({
  en: desktopGuideEn,
  'zh-CN': desktopGuideZhCN,
  'zh-TW': desktopGuideZhTW,
  ja: desktopGuideJa,
  ko: desktopGuideKo,
  es: desktopGuideEs,
  fr: desktopGuideFr,
  de: desktopGuideDe,
})) {
  test(`tutorial page and Continue fit the scaled narrow guide in ${locale}`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 700 });
    await page.addInitScript((language) => {
      localStorage.setItem('ol.locale', language);
      localStorage.setItem('ol.desktopOnboarding.v1', JSON.stringify({ version: 1, step: 'tutorialAdvanced' }));
    }, locale);
    await page.goto(fixtureUrl);
    await page.addStyleTag({ content: '.ol-guide { zoom: 1.2; }' });
    for (const theme of ['light', 'dark']) {
      await page.locator('html').evaluate((root, value) => root.setAttribute('data-ol-theme', value), theme);
      await expect(active(page)).toHaveAttribute('data-guide-step', 'tutorialAdvanced');
      await expect(active(page).getByRole('heading', { name: guide.tutorialAdvancedTitle })).toBeVisible();
      const video = active(page).locator('.ol-guide-video');
      await video.scrollIntoViewIfNeeded();
      await expect(video).toBeInViewport();
      await expect(page.getByRole('button', { name: guide.next, exact: true })).toBeInViewport({ ratio: 1 });
      expect(await page.locator('.ol-guide-reading').evaluate((region) => region.scrollWidth - region.clientWidth)).toBeLessThanOrEqual(1);
    }
  });
}

test('Windows opens microphone settings, refreshes on return, and permits deferral without a device', async ({
  page,
}) => {
  await page.goto(fixtureUrl.replace('os=mac', 'os=win'));
  await page.getByRole('button', { name: '开始吧', exact: true }).click();
  await expect(active(page)).toContainText('桌面应用访问权限');
  await page.getByRole('button', { name: '打开系统设置', exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => (window as any).guideFixture.openedPanes))
    .toEqual(['microphone']);
  await expect(active(page)).toHaveAttribute('data-guide-step', 'microphone');
  await page.evaluate(() => {
    (window as any).guideFixture.microphone = 'noDevice';
    window.dispatchEvent(new Event('focus'));
  });
  await expect(active(page)).toContainText('还没有检测到麦克风');
  await expect(page.locator('.ol-guide-primary')).toBeDisabled();
  await page.getByRole('button', { name: '稍后配置', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'mode');
  await page.getByRole('button', { name: '上一步', exact: true }).click();
  await page.evaluate(() => {
    (window as any).guideFixture.microphone = 'granted';
    window.dispatchEvent(new Event('focus'));
  });
  await expect(active(page)).toContainText('已允许');
  await expect(active(page)).toHaveAttribute('data-guide-step', 'microphone');
  await page.getByRole('button', { name: '继续', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'mode');
  const calls = await page.evaluate(() => (window as any).guideFixture.calls as string[]);
  expect(calls).not.toContain('check_accessibility_permission');
  expect(calls).not.toContain('request_accessibility_permission');
  expect(calls).not.toContain('request_microphone_permission');
});

test('native permission changes stay on the current step and progress resumes after reload', async ({
  page,
}) => {
  await page.goto(fixtureUrl);
  await page.getByRole('button', { name: '开始吧', exact: true }).click();
  await expect(page.getByRole('button', { name: '打开系统设置' })).toBeVisible();
  await page.evaluate(() => {
    (window as any).guideFixture.microphone = 'granted';
    window.dispatchEvent(new Event('focus'));
  });
  await expect(active(page)).toContainText('已允许');
  await expect(active(page)).toHaveAttribute('data-guide-step', 'microphone');
  await page.reload();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'microphone');
  await page.getByRole('button', { name: '稍后配置', exact: true }).click();
  await page.getByRole('button', { name: '先去看看', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Guide completed' })).toBeVisible();
  expect(
    await page.evaluate(
      () => JSON.parse(localStorage.getItem('ol.desktopOnboarding.v1')!).finished,
    ),
  ).toBe(false);
});

test('native saves and permission failures remain retryable without advancing', async ({
  page,
}) => {
  await page.goto(fixtureUrl);
  await page.getByRole('button', { name: '开始吧', exact: true }).click();
  await page.evaluate(() => {
    (window as any).guideFixture.failPermission = true;
  });
  await page.getByRole('button', { name: '重新检查', exact: true }).click();
  await expect(active(page).getByRole('alert')).toBeVisible();
  await page.getByRole('button', { name: '稍后配置', exact: true }).click();
  await page.getByRole('button', { name: '稍后配置', exact: true }).click();
  await page.evaluate(() => {
    (window as any).guideFixture.failSave = true;
  });
  await page.getByRole('button', { name: /一个多模态模型/ }).click();
  await expect(active(page).getByRole('alert')).toBeVisible();
  await expect(page.getByRole('button', { name: /语音识别 \+ 文字润色/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await page.evaluate(() => {
    (window as any).guideFixture.failSave = false;
  });
  await page.getByRole('button', { name: '继续', exact: true }).click();
  await page.getByRole('button', { name: '保存并继续', exact: true }).click();
  await expect(active(page).getByRole('alert')).toContainText('请先完成服务配置');
  await page.evaluate(() => {
    (window as any).guideFixture.serviceReady = true;
  });
  await page.getByRole('button', { name: '保存并继续', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'polish');
});

test('the main action stays in place while the current step moves to the center', async ({
  page,
}) => {
  await page.goto('/?onboarding=1&os=mac');
  const button = page.locator('.ol-guide-interaction .ol-guide-primary');
  const before = (await button.boundingBox())!;
  await button.click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'microphone');
  await expect
    .poll(async () => Math.abs((await button.boundingBox())!.y - before.y))
    .toBeLessThan(1);
  await expect(active(page).getByRole('heading')).toBeFocused();
  const region = (await active(page).boundingBox())!;
  const viewport = page.viewportSize()!;
  expect(Math.abs(region.y + region.height / 2 - viewport.height / 2)).toBeLessThan(65);
  await page.getByRole('button', { name: '稍后配置', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'accessibility');
  expect(Math.abs((await button.boundingBox())!.y - before.y)).toBeLessThan(1);
});

test('welcome text appears immediately and the name field uses a single focus surface', async ({
  page,
}) => {
  await page.goto('/?onboarding=1&os=mac');
  const input = page.getByRole('textbox', { name: '怎么称呼你？（选填）' });
  await input.click();
  await expect(input).toHaveCSS('outline-style', 'none');
  await expect(input).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  const frame = input.locator('..');
  await expect(frame).toHaveClass(/\bol-field\b/);
  await expect(frame).toHaveCSS('padding-inline-start', '11px');
  await expect(frame).not.toHaveCSS('border-top-color', 'rgba(0, 0, 0, 0)');
  await expect(active(page).locator('.ol-guide-description').first()).toHaveCSS('opacity', '1');
  await expect(active(page).locator('.ol-reveal-glyph')).toHaveCount(0);
});

test('onboarding uses the shared searchable language popup above the footer', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 700 });
  await page.goto('/?onboarding=1&os=mac');
  const footer = page.locator('.ol-guide-footer');
  const trigger = footer.locator('.ol-select-trigger');
  await expect(footer.getByText('Language:', { exact: true })).toBeVisible();
  await expect(trigger).toHaveAccessibleName('Language');
  await expect(trigger).toContainText('简体中文');
  await trigger.click();
  const popup = page.locator('.ol-select-positioner[data-side="top"] .ol-select-popup');
  const search = popup.getByPlaceholder('搜索语言…');
  await expect(popup).toBeInViewport({ ratio: 1 });
  await expect(search).toBeFocused();
  await expect(search).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  await search.fill('English');
  await expect(popup.getByRole('option')).toHaveCount(1);
  await popup.getByRole('option', { name: 'English' }).click();
  await expect(page.getByRole('heading', { name: 'Hi, this is OpenLess' })).toBeVisible();
  await expect(trigger).toContainText('English');
  await page.reload();
  await expect(trigger).toContainText('English');
});

test('model setup stays in its own dialog and returns to the unchanged centered step', async ({
  page,
}) => {
  await reachMode(page);
  await page.getByRole('button', { name: '继续', exact: true }).click();
  await expect(active(page)).toHaveAttribute('data-guide-step', 'recognition');
  await expect(page.locator('.ol-guide-reading[data-transition-phase="settled"]')).toHaveCount(1);
  const before = (await active(page).boundingBox())!;
  const actionsBefore = (await page.locator('.ol-guide-interaction').boundingBox())!;
  expect(before.y + before.height).toBeLessThanOrEqual(actionsBefore.y + 1);
  await page.getByRole('button', { name: '配置服务', exact: true }).click();
  const popup = page.locator('.ol-model-setup-dialog');
  await expect(popup).toBeVisible();
  await expect(active(page).locator('.ol-reorder-list')).toHaveCount(0);
  await popup.getByRole('button', { name: '添加渠道', exact: true }).click();
  const editor = popup.getByRole('dialog', { name: '添加渠道', exact: true });
  expect(await editor.evaluate((element) => !!element.closest('[inert]'))).toBe(false);
  await editor.getByRole('combobox', { name: '供应商', exact: true }).click();
  await expect(page.getByRole('listbox')).toBeVisible();
  await page.keyboard.press('Escape');
  await editor.getByRole('button', { name: '返回渠道列表', exact: true }).click();
  await expect(editor).toHaveCount(0);
  await popup
    .locator('.ol-model-setup-footer')
    .getByRole('button', { name: '完成', exact: true })
    .click();
  await expect(popup).toHaveCount(0);
  expect(Math.abs((await active(page).boundingBox())!.y - before.y)).toBeLessThan(1);
  expect(
    Math.abs((await page.locator('.ol-guide-interaction').boundingBox())!.y - actionsBefore.y),
  ).toBeLessThan(1);
});
