import { expect, test, type Page } from '@playwright/test';
import { openCapsuleStyleSettings, settleNavigation } from './support/navigation';

const errors = new WeakMap<Page, string[]>();
test.beforeEach(async ({ page }) => {
  const pageErrors: string[] = [];
  errors.set(page, pageErrors);
  page.on('pageerror', (error) => pageErrors.push(error.message));
  await page.goto('/?os=mac');
  await expect(page.getByRole('button', { name: '设置', exact: true })).toBeVisible();
});
test.afterEach(async ({ page }) => {
  expect(errors.get(page)).toEqual([]);
});

test('page navigation uses a 120 ms exit and a 150 ms entrance', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.evaluate(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (frames, options) {
      const animation = animate.call(this, frames, options);
      const duration = String(animation.effect!.getTiming().duration);
      if (this.matches('main [data-ol-page="overview"][data-transition-phase="exit"]')) {
        document.body.dataset.testPageExit = duration;
      }
      if (this.matches('main [data-ol-page="history"][data-transition-phase="enter"]')) {
        document.body.dataset.testPageEnter = duration;
        Element.prototype.animate = animate;
      }
      return animation;
    };
  });
  await page.getByRole('button', { name: '历史', exact: true }).click();
  await expect(page.locator('main [data-ol-page="history"]')).toHaveAttribute(
    'data-transition-phase',
    'settled',
  );
  const body = page.locator('body');
  await expect(body).toHaveAttribute('data-test-page-exit', '120');
  await expect(body).toHaveAttribute('data-test-page-enter', '150');
});

test('settings entrance exposes its starting pose, interpolates and releases its layer', async ({
  page,
}) => {
  type Frame = { opacity: number; y: number; scale: number };
  type ProbeWindow = Window & {
    settingsEntranceProbe: {
      entries: {
        element: HTMLElement;
        animation: Animation;
        initial: Frame;
        completed: boolean;
        cancelled: boolean;
      }[];
      restore: () => void;
    };
  };
  await page.evaluate(() => {
    const original = Element.prototype.animate;
    const probe: ProbeWindow['settingsEntranceProbe'] = {
      entries: [],
      restore: () => {
        Element.prototype.animate = original;
      },
    };
    (window as ProbeWindow).settingsEntranceProbe = probe;
    // Capture creation, not a later DOM scan that may miss a short-lived effect.
    Element.prototype.animate = function (keyframes, options) {
      const animation = original.call(this, keyframes, options);
      if (this instanceof HTMLElement && this.matches('.ol-settings-workspace')) {
        const style = getComputedStyle(this);
        const transform = new DOMMatrixReadOnly(style.transform);
        const entry = {
          element: this,
          animation,
          initial: { opacity: Number(style.opacity), y: transform.m42, scale: transform.m11 },
          completed: false,
          cancelled: false,
        };
        probe.entries.push(entry);
        void animation.finished.then(
          () => {
            entry.completed = true;
          },
          () => {
            entry.cancelled = true;
          },
        );
      }
      return animation;
    };
  });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  // Let the application's own clock and finished promise complete untouched.
  await expect
    .poll(
      () =>
        page.evaluate(() => {
          const entry = (window as ProbeWindow).settingsEntranceProbe.entries.at(-1);
          return entry
            ? {
                completed: entry.completed,
                cancelled: entry.cancelled,
                playState: entry.animation.playState,
                currentTime: entry.animation.currentTime,
              }
            : { completed: false, missing: true };
        }),
      { timeout: 15_000 },
    )
    .toMatchObject({ completed: true });
  await expect(dialog).toHaveCSS('opacity', '1');
  await expect(dialog).toHaveCSS('transform', 'none');
  await expect
    .poll(() => dialog.evaluate((element) => (element as HTMLElement).style.willChange))
    .toBe('');
  const { initial, frames, duration } = await page.evaluate(async () => {
    const probe = (window as ProbeWindow).settingsEntranceProbe;
    probe.restore();
    const entry = probe.entries.at(-1)!;
    const effect = entry.animation.effect as KeyframeEffect;
    // Scrub a separate copy only after the real entrance has finished. Rewinding
    // the app's live animation changes its finished-promise lifecycle in WebKit.
    const copy = new Animation(
      new KeyframeEffect(entry.element, effect.getKeyframes(), effect.getTiming()),
      document.timeline,
    );
    copy.pause();
    try {
      await copy.ready;
      const duration = Number(effect.getTiming().duration);
      const frames = [0, 0.1, 0.2, 0.4, 0.6, 0.8, 0.95].map((fraction) => {
        copy.currentTime = duration * fraction;
        const style = getComputedStyle(entry.element);
        const transform = new DOMMatrixReadOnly(style.transform);
        return { opacity: Number(style.opacity), y: transform.m42, scale: transform.m11 };
      });
      return { initial: entry.initial, frames, duration };
    } finally {
      copy.cancel();
    }
  });
  expect(duration).toBe(400);
  expect(initial.opacity).toBeLessThan(0.1);
  // Settings enters as a surface, then releases its transform at rest for crisp text.
  expect(initial.y).toBeCloseTo(10, 1);
  expect(initial.scale).toBeCloseTo(0.965, 3);
  expect(frames.some((frame) => frame.scale > 0.966 && frame.scale < 0.999)).toBe(true);
  expect(frames.some((frame) => frame.opacity > 0.1 && frame.opacity < 0.9)).toBe(true);
  expect(new Set(frames.map((frame) => frame.opacity)).size).toBeGreaterThan(3);
  await expect(dialog).toHaveCSS('opacity', '1');
  await expect(dialog).toHaveCSS('transform', 'none');
});

test('a vocabulary popup scales to rest without bouncing or sliding from the edge', async ({
  page,
}) => {
  await page.getByRole('button', { name: '词典', exact: true }).click();
  await settleNavigation(page);
  await page.evaluate(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      const animation = animate.call(this, keyframes, options);
      if (this.matches('.ol-dialog-card')) {
        Element.prototype.animate = animate;
        animation.pause();
        animation.currentTime = 0;
      }
      return animation;
    };
  });
  await page.getByRole('button', { name: '新词', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '添加新词', exact: true });
  const { duration, frames } = await dialog.evaluate(async (element) => {
    const animation = element.getAnimations().find((entry) => entry.id === 'ol-surface-enter')!;
    await animation.ready;
    const duration = Number(animation.effect!.getComputedTiming().activeDuration);
    const frames = [0, 0.2, 0.4, 0.6, 0.8, 1].map((fraction) => {
      animation.currentTime = duration * fraction;
      const matrix = new DOMMatrixReadOnly(getComputedStyle(element).transform);
      return { scale: matrix.m11, y: matrix.m42 };
    });
    animation.finish();
    return { duration, frames };
  });
  expect(duration).toBeLessThanOrEqual(200);
  expect(frames[0].scale).toBeLessThan(1);
  expect(Math.abs(frames[0].y)).toBeLessThan(12);
  expect(
    frames.every(({ scale }, index) => scale <= 1 && (!index || scale >= frames[index - 1].scale)),
  ).toBe(true);
  await expect(dialog).toHaveCSS('transform', 'none');
});

test('rapid return to the current page cannot leave it transparent or inert', async ({ page }) => {
  for (let attempt = 0; attempt < 3; attempt++) {
    await page.getByRole('button', { name: '历史', exact: true }).press('Enter');
    await page.getByRole('button', { name: '概览', exact: true }).press('Enter');
    await settleNavigation(page);
    const content = page.locator('main [data-ol-page="overview"]');
    await expect(page.getByRole('heading', { name: '今日概览', exact: true })).toBeVisible();
    await expect(content).toHaveCSS('opacity', '1');
    expect(await content.evaluate((element) => (element as HTMLElement).inert)).toBe(false);
    // WebKit may deliver the animation completion after its last painted frame.
    await expect
      .poll(() => content.evaluate((element) => (element as HTMLElement).style.willChange))
      .toBe('');
  }
});

async function pauseHistoryEntrance(page: Page, fraction: number) {
  await page.evaluate((fraction) => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      const animation = animate.call(this, keyframes, options);
      if (this.matches('main [data-ol-page="history"][data-transition-phase="enter"]')) {
        Element.prototype.animate = animate;
        animation.pause();
        animation.currentTime = Number(animation.effect!.getComputedTiming().activeDuration) * fraction;
      }
      return animation;
    };
  }, fraction);
  await page.getByRole('button', { name: '历史', exact: true }).click();
  const history = page.locator('main [data-ol-page="history"]');
  await expect(history).toHaveAttribute('data-transition-phase', 'enter');
  await history.evaluate(async (element) => {
    await element.getAnimations().find((animation) => animation.id === 'ol-page-enter')!.ready;
  });
  return history;
}

for (const [frame, fraction] of [['first frame', 0], ['mid-fade', 0.5]] as const) {
  test(`returning from the incoming page at its ${frame} restores the retained page`, async ({
    page,
  }) => {
    const history = await pauseHistoryEntrance(page, fraction);
    const overview = page.locator('main [data-ol-page="overview"]');
    const opacity = await history.evaluate((element) => Number(getComputedStyle(element).opacity));
    if (fraction === 0) {
      expect(opacity).toBe(0);
    } else {
      expect(opacity).toBeGreaterThan(0);
      expect(opacity).toBeLessThan(1);
    }
    await expect(history).toHaveCSS('filter', 'none');
    await expect(overview).toHaveAttribute('data-transition-phase', 'retained');
    await expect(overview).toHaveAttribute('inert', '');
    await expect(overview).toHaveCSS('opacity', '1');
    await expect(overview).toHaveCSS('filter', 'none');

    await page.getByRole('button', { name: '概览', exact: true }).click();
    await settleNavigation(page);
    await expect(
      page.locator('main .ol-transition-viewport > [data-transition-phase]'),
    ).toHaveCount(1);
    await expect(history).toHaveCount(0);
    await expect(overview).toHaveCSS('opacity', '1');
    await expect(overview).toHaveCSS('filter', 'none');
    expect(await overview.evaluate((element) => (element as HTMLElement).inert)).toBe(false);
  });
}

test('enabling reduced motion mid-fade settles the latest page without movement', async ({
  page,
}) => {
  const surface = await pauseHistoryEntrance(page, 0.5);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await settleNavigation(page);
  await expect(surface).toHaveCSS('opacity', '1');
  await expect(surface).toHaveCSS('filter', 'none');
  expect(await surface.evaluate((element) => element.getAnimations().length)).toBe(0);
  expect(await surface.evaluate((element) => (element as HTMLElement).inert)).toBe(false);
  await expect(page.locator('main [data-ol-page="overview"]')).toHaveCount(0);
});

test('closing during entry preserves the painted opacity and releases the dialog', async ({
  page,
}) => {
  await page.evaluate(() => {
    const observer = new MutationObserver(() => {
      const panel = document.querySelector<HTMLElement>('.ol-settings-workspace');
      const animation = panel?.getAnimations().find((entry) => entry.id === 'ol-surface-enter');
      if (panel && animation && !panel.dataset.testEntryPending) {
        panel.dataset.testEntryPending = 'true';
        // Pin after the dialog's first-frame startup callback has resumed the entrance.
        requestAnimationFrame(() => {
          requestAnimationFrame(() => {
            animation.pause();
            animation.currentTime = 72;
            panel.dataset.testEntryOpacity = getComputedStyle(panel).opacity;
          });
        });
      }
      const exit = panel?.getAnimations().find((entry) => entry.id === 'ol-surface-exit');
      if (exit) {
        document.body.dataset.testExitOpacity = String(
          (exit.effect as KeyframeEffect).getKeyframes()[0].opacity,
        );
        observer.disconnect();
      }
    });
    observer.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['style'],
    });
  });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  const workspace = page.locator('.ol-settings-workspace');
  await expect(workspace).toHaveAttribute('data-test-entry-opacity', /.+/);
  const before = Number(await workspace.getAttribute('data-test-entry-opacity'));
  expect(before).toBeGreaterThan(0);
  expect(before).toBeLessThan(1);
  await dialog.getByRole('button', { name: '返回应用', exact: true }).click();
  await expect(page.locator('body')).toHaveAttribute('data-test-exit-opacity', /.+/);
  const from = Number(await page.locator('body').getAttribute('data-test-exit-opacity'));
  expect(Math.abs(from - before)).toBeLessThan(0.001);
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole('button', { name: '设置', exact: true })).toBeEnabled();
});

test('reduced motion keeps model gates and uses an opacity-only exit', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  await dialog.getByRole('button', { name: 'AI 与模型', exact: true }).click();
  await expect(dialog.getByRole('button', { name: /^多模态模型/ })).toBeDisabled();
  const retired = dialog.getByRole('button', { name: '本地模型。无法使用', exact: true });
  await expect(retired).toBeDisabled();
  await expect(retired).toHaveAttribute('data-retired-local-models', 'true');
  await dialog.getByRole('button', { name: '多模态模式', exact: true }).click();
  for (const label of ['语言模型', '语音识别']) {
    await expect(
      dialog.getByRole('button', { name: `${label}。无法使用`, exact: true }),
    ).toBeDisabled();
  }
  await expect(dialog.getByRole('button', { name: '多模态模型', exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  await dialog.evaluate((element) => {
    const workspace = element.closest('.ol-settings-workspace')!;
    const original = workspace.animate.bind(workspace);
    workspace.animate = (frames, options) => {
      const animation = original(frames, options);
      workspace.setAttribute('data-test-exit-duration', String(animation.effect?.getTiming().duration));
      workspace.setAttribute('data-test-exit-fades-only', String((animation.effect as KeyframeEffect).getKeyframes().every((frame) => 'opacity' in frame && (!frame.transform || frame.transform === 'none'))));
      return animation;
    };
  });
  await dialog.getByRole('button', { name: '返回应用', exact: true }).click();
  const exiting = page.locator('.ol-settings-workspace[data-test-exit-duration="120"][data-test-exit-fades-only="true"]');
  await expect(exiting).toHaveCount(1);
  await expect(page.locator('.ol-settings-workspace')).toHaveCount(0);
});

test('mobile drawers retain their exit and can be opened again', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 });
  const more = page.getByRole('button', { name: '更多', exact: true });
  await more.click();
  const drawer = page.getByRole('dialog', { name: '更多', exact: true });
  await expect(drawer).toHaveCSS('opacity', '1');
  await page.evaluate(() => {
    const observer = new MutationObserver(() => {
      const drawer = document.querySelector('.ol-mobile-navigation-sheet .ol-dialog-card');
      if (drawer?.getAnimations().some((animation) => animation.id === 'ol-surface-exit')) {
        document.body.dataset.testDrawerExit = 'true';
        observer.disconnect();
      }
    });
    observer.observe(document.body, {
      subtree: true,
      attributes: true,
      attributeFilter: ['style'],
    });
  });
  await drawer.getByRole('button', { name: '关闭', exact: true }).click();
  await expect(page.locator('body')).toHaveAttribute('data-test-drawer-exit', 'true');
  await expect(drawer).toHaveCount(0);
  await more.click();
  await expect(drawer).toHaveCSS('opacity', '1');
  const rect = await drawer.boundingBox();
  expect(rect).not.toBeNull();
  expect(rect!.x).toBeGreaterThanOrEqual(-1);
  expect(rect!.x + rect!.width).toBeLessThanOrEqual(376);
});

test('changing reduced motion stops the decorative WebGL loop', async ({ page }) => {
  const supported = await page.evaluate(() => {
    const context = document.createElement('canvas').getContext('webgl');
    context?.getExtension('WEBGL_lose_context')?.loseContext();
    return Boolean(context);
  });
  test.skip(!supported, 'This runner does not provide a WebGL context');
  await page.evaluate(() => {
    const probe = window as Window & { motionDraws: number };
    probe.motionDraws = 0;
    const draw = WebGLRenderingContext.prototype.drawArrays;
    WebGLRenderingContext.prototype.drawArrays = function (...args) {
      probe.motionDraws++;
      return draw.apply(this, args);
    };
  });
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  // OpenLess is now the default; opt into the optional WebGL style for this probe.
  await openCapsuleStyleSettings(page);
  await page.getByRole('group', { name: '胶囊样式' }).getByRole('button', { name: /Siri/ }).click();
  await expect
    .poll(() => page.evaluate(() => (window as Window & { motionDraws: number }).motionDraws))
    .toBeGreaterThan(5);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  // Let the preference change and its static repaint finish before checking for idle work.
  await page.waitForTimeout(300);
  const before = await page.evaluate(
    () => (window as Window & { motionDraws: number }).motionDraws,
  );
  await page.waitForTimeout(500);
  expect(await page.evaluate(() => (window as Window & { motionDraws: number }).motionDraws)).toBe(
    before,
  );
});

test('multimodal settings fit one desktop page and keep all service entries visible', async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  await dialog.getByRole('button', { name: 'AI 与模型', exact: true }).click();
  await dialog.getByRole('button', { name: '多模态模式', exact: true }).click();
  const navigation = dialog.getByRole('group', { name: '服务设置分类', exact: true });
  const card = dialog.locator('.ol-omni-settings');
  await expect(navigation.getByRole('button')).toHaveText([
    '语言模型',
    '语音识别',
    '多模态模型',
    '本地模型',
    '连接与扩展',
  ]);
  await expect(navigation.locator('.ol-service-inactive-tag')).toHaveCount(0);
  await expect(card.getByLabel('额外 Headers', { exact: true })).toBeVisible();
  for (const viewport of [
    { width: 1300, height: 835 },
    { width: 1280, height: 720 },
  ]) {
    await page.setViewportSize(viewport);
    await expect
      .poll(() =>
        card.evaluate((element) => {
          const scroll = element.closest('.ol-thinscroll')!;
          return scroll.scrollHeight - scroll.clientHeight;
        }),
      )
      .toBeLessThanOrEqual(1);
    await expect
      .poll(() => navigation.evaluate((element) => element.scrollWidth - element.clientWidth))
      .toBeLessThanOrEqual(1);
    await expect(card.getByRole('button', { name: '验证', exact: true })).toBeInViewport({
      ratio: 1,
    });
  }
  await dialog.getByRole('combobox', { name: '供应商', exact: true }).click();
  await page.getByRole('option', { name: '阿里云百炼 Omni', exact: true }).click();
  await expect(card.getByLabel('额外 Headers', { exact: true })).toHaveCount(0);
  await expect(card.getByRole('button', { name: '验证', exact: true })).toBeInViewport({
    ratio: 1,
  });
});

test('pipeline selection stays evenly inset across three modes', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  await dialog.getByRole('button', { name: 'AI 与模型', exact: true }).click();
  const track = dialog.locator('.ol-service-pipeline-track');
  for (const name of ['传统模式', '多模态模式', 'DeepSeek 大统一']) {
    await dialog.getByRole('button', { name, exact: true }).click();
    await expect
      .poll(() =>
        track.evaluate((element, selectedName) => {
          const outer = element.getBoundingClientRect();
          const selected = element.querySelector<HTMLElement>('button[aria-pressed="true"]')!;
          const chip = element.querySelector<HTMLElement>('.ol-segmented-indicator')!;
          const item = selected.getBoundingClientRect();
          const inner = chip.getBoundingClientRect();
          return Math.max(
            Math.abs(inner.top - item.top),
            Math.abs(inner.left - item.left),
            Math.abs(inner.width - item.width),
            Math.abs(inner.height - item.height),
            Math.abs(inner.top - outer.top - (outer.bottom - inner.bottom)),
            selectedName === '多模态模式'
              ? 0
              : Math.abs(
                  (selectedName === '传统模式'
                    ? inner.left - outer.left
                    : outer.right - inner.right) -
                    (inner.top - outer.top),
                ),
          );
        }, name),
      )
      .toBeLessThan(0.75);
  }
});

test('selection highlights move and settle correctly after a rapid mode return', async ({
  page,
}) => {
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  await dialog.getByRole('button', { name: 'AI 与模型', exact: true }).click();
  await page.evaluate(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...args) {
      const animation = animate.apply(this, args);
      queueMicrotask(() => {
        if (animation.id === 'ol-selection-move') {
          const frames = (animation.effect as KeyframeEffect).getKeyframes();
          if (frames[0].transform !== frames.at(-1)!.transform) {
            document.body.dataset.selectionMoved = 'true';
          }
          const indicator = this as HTMLElement;
          if (!indicator.dataset.testSelectionPose) {
            animation.pause();
            animation.currentTime = 72;
            indicator.dataset.testSelectionPose = getComputedStyle(indicator).transform;
          } else {
            indicator.dataset.testSelectionFrom = String(frames[0].transform);
          }
        }
      });
      return animation;
    };
  });
  await dialog.getByRole('button', { name: '多模态模式', exact: true }).click();
  await expect(page.locator('body')).toHaveAttribute('data-selection-moved', 'true');
  await dialog.getByRole('button', { name: '传统模式', exact: true }).click();
  for (const selector of ['.ol-service-pipeline-indicator']) {
    const indicator = dialog.locator(selector);
    await expect(indicator).toHaveAttribute('data-test-selection-from', /.+/);
    expect(await indicator.getAttribute('data-test-selection-from')).toBe(
      await indicator.getAttribute('data-test-selection-pose'),
    );
    await expect
      .poll(() =>
        dialog.locator(selector).evaluate((indicator) => {
          const selected = indicator.parentElement!.querySelector<HTMLElement>(
            'button[aria-pressed="true"]',
          )!;
          return Math.abs(
            indicator.getBoundingClientRect().left - selected.getBoundingClientRect().left,
          );
        }),
      )
      .toBeLessThan(1);
    await expect
      .poll(() =>
        dialog.locator(selector).evaluate((element) => (element as HTMLElement).style.willChange),
      )
      .toBe('');
  }
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await dialog.getByRole('button', { name: '多模态模式', exact: true }).click();
  expect(
    await dialog.evaluate(
      (element) =>
        element
          .getAnimations({ subtree: true })
          .filter((animation) => animation.id === 'ol-selection-move').length,
    ),
  ).toBe(0);
});

test('provider changes reveal configuration and validation feedback', async ({ page }) => {
  await page.getByRole('button', { name: '设置', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '设置', exact: true });
  await dialog.getByRole('button', { name: 'AI 与模型', exact: true }).click();
  await dialog.getByRole('button', { name: '多模态模式', exact: true }).click();
  const form = dialog.locator('.ol-omni-settings > div');
  // Retain the actual entrance at an intermediate frame for deterministic inspection.
  await page.evaluate(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...args) {
      const animation = animate.apply(this, args);
      if (this.matches('.ol-omni-settings > div')) {
        animation.pause();
        animation.currentTime = 72;
      }
      return animation;
    };
  });
  await dialog.getByRole('combobox', { name: '供应商', exact: true }).click();
  await page.getByRole('option', { name: '阿里云百炼 Omni', exact: true }).click();
  await expect(dialog.getByLabel('额外 Headers', { exact: true })).toHaveCount(0);
  const opacity = Number(await form.evaluate((element) => getComputedStyle(element).opacity));
  expect(opacity).toBeGreaterThan(0);
  expect(opacity).toBeLessThan(1);
  await form.evaluate((element) =>
    element.getAnimations().forEach((animation) => animation.play()),
  );
  await expect
    .poll(() => form.evaluate((element) => (element as HTMLElement).style.willChange))
    .toBe('');
  await dialog.getByRole('button', { name: '验证', exact: true }).click();
  await expect(dialog.locator('.ol-provider-result')).toHaveAttribute('data-status', 'success');
  await expect(dialog.locator('.ol-provider-result')).toHaveCSS('animation-name', 'ol-feedback-in');
  await expect(dialog.getByRole('button', { name: '验证', exact: true })).toBeEnabled();
});
