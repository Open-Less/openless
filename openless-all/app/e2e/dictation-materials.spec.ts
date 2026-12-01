import { expect, test } from '@playwright/test';
import { fixtureOrigin } from './support/server';

for (const os of ['mac', 'win']) {
  test(`copied material appears immediately at its speech position on ${os}`, async ({ page }, info) => {
    await page.goto(`${fixtureOrigin}/e2e/fixtures/capsule-motion.html?full&os=${os}&transcript`);
    await page.waitForFunction(() => (window as any).fixture.hasListener('backend:event'));
    const emit = async (event: string, payload: unknown) => page.evaluate(
      ({ event, payload }) => (window as any).fixture.emit(event, payload), { event, payload },
    );
    await emit('capsule:state', { state: 'recording', sessionId: 'copy-session', level: 0.2 });
    await emit('backend:event', { sequence: 1, sessionId: 'copy-session', kind: {
      type: 'dictation_state_changed', payload: { sessionId: 'copy-session', phase: 'recording' },
    } });
    const speech = async (sequence: number, text: string) => emit('backend:event', {
      sequence, sessionId: 'copy-session', kind: { type: 'transcript_delta', payload: { text, offset: 0, isFinal: false } },
    });
    const rail = page.locator('.ol-capsule-transcript-rail');
    await speech(2, '运行到这里报错');
    await expect(rail).toContainText('运行到这里报错');
    // The clipboard collector sends a full projection without waiting for ASR.
    await speech(3, '运行到这里报错 error E0425\n  at main.rs:9');
    await emit('capsule:state', { state: 'recording', sessionId: 'copy-session', referenceCount: 1 });
    await expect(rail).toContainText('error E0425');
    await expect(page.locator('.ol-capsule-reference-badge')).toHaveText('素材');
    await speech(4, '运行到这里报错 error E0425\n  at main.rs:9请帮我检查原因');
    await expect(rail).toContainText('main.rs:9请帮我检查原因');
    await expect(rail).not.toContainText('OPENLESS_MATERIAL');
    await emit('capsule:state', { state: 'recording', sessionId: 'copy-session', referenceCount: 2 });
    await expect(page.locator('.ol-capsule-reference-badge')).toHaveText('素材');
    await page.setViewportSize({ width: 640, height: 700 });
    await emit('prefs:changed', { capsuleTranscriptEnabled: true, capsuleTranscriptFontSize: 20 });
    await expect(rail).toBeVisible();
    await expect(page.locator('.ol-capsule-reference-badge')).toBeVisible();
    await page.screenshot({ path: info.outputPath(`materials-${os}.png`) });
  });
}
