import { expect, test } from '@playwright/test';
import { GUIDE_VIDEOS } from '../src/features/onboarding/guideVideos';

test('published clips preload and autoplay in the tutorial', async ({ page }) => {
  test.setTimeout(60_000);
  const requests = new Set<string>();
  page.on('request', (request) => requests.add(request.url()));
  await page.goto('/?onboarding=tutorial&os=mac', { waitUntil: 'domcontentloaded' });
  await expect.poll(() => Object.values(GUIDE_VIDEOS).filter(({ src }) => requests.has(src!)).length)
    .toBe(3);
  const video = page.locator('.ol-guide-reading:not([aria-hidden="true"]) video');
  for (const key of ['shortcut', 'advanced', 'materials'] as const) {
    await expect(video).toHaveAttribute('src', GUIDE_VIDEOS[key].src!);
    await expect.poll(() => video.evaluate((clip: HTMLVideoElement) => clip.muted && !clip.paused && clip.currentTime), { timeout: 12_000 })
      .toBeGreaterThan(0.1);
    if (key !== 'materials') await page.getByRole('button', { name: '继续', exact: true }).click();
  }
});
