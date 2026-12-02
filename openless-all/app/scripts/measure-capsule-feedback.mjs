// In an app checkout with npm ci, run: node scripts/measure-capsule-feedback.mjs [other-app-root]
// Browser/React only: synthetic host events, no microphone, network provider or real hotkeys.
import { realpathSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
import { chromium } from 'playwright';

const root = realpathSync(
  resolve(process.argv[2] ?? dirname(dirname(fileURLToPath(import.meta.url)))),
);
const server = await createServer({
  root,
  configFile: resolve(root, 'vite.config.ts'),
  server: { host: '127.0.0.1', port: 0, strictPort: false },
  logLevel: 'error',
});
let browser;
try {
  await server.listen();
  browser = await chromium.launch(
    process.env.OPENLESS_CHROMIUM ? { executablePath: process.env.OPENLESS_CHROMIUM } : {},
  );
  const page = await browser.newPage({
    reducedMotion: 'no-preference',
    viewport: { width: 900, height: 650 },
  });
  for (const captions of [false, true]) {
    const url = `${server.resolvedUrls.local[0]}e2e/fixtures/capsule-motion.html?full&os=mac&label=capsule${captions ? '&transcript' : ''}`;
    await page.goto(url);
    await page.waitForFunction(() => window.fixture?.hasListener('capsule:state'));
    const times = await page.evaluate(async () => {
      const frame = () => new Promise(requestAnimationFrame);
      async function waitFor(test) {
        const start = performance.now();
        while (!test()) {
          if (performance.now() - start > 4000) throw new Error('capsule did not settle');
          await frame();
        }
      }
      const results = [];
      for (let i = 0; i < 31; i++) {
        const sessionId = `measurement-${i}`;
        window.fixture.emitTo('capsule', 'capsule:state', { sessionId, state: 'idle', level: 0 });
        await waitFor(() => !document.querySelector('.ol-capsule-pill'));
        await frame();
        const start = performance.now();
        window.fixture.emitTo('capsule', 'capsule:state', {
          sessionId,
          state: 'recording',
          level: 0.2,
          warming: false,
        });
        await waitFor(
          () =>
            document
              .querySelector('.ol-capsule-pill[data-recording="true"]')
              ?.getBoundingClientRect().height > 0,
        );
        await frame(); // A paint opportunity after React has committed the visual state.
        if (i) results.push(performance.now() - start);
        window.fixture.emitTo('capsule', 'capsule:state', { sessionId, state: 'idle', level: 0 });
        await waitFor(() => !document.querySelector('.ol-capsule-pill'));
      }
      return results.sort((a, b) => a - b);
    });
    const quantile = (p) => +times[Math.ceil(times.length * p) - 1].toFixed(1);
    console.log(
      JSON.stringify({
        root,
        backend: 'synthetic',
        renderer: browser.version(),
        captions,
        samples: times.length,
        metric: 'event_to_render_frame_ms',
        p50: quantile(0.5),
        p95: quantile(0.95),
        max: quantile(1),
      }),
    );
  }
} finally {
  await browser?.close();
  await server.close();
}
