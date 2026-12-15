// Run with playwright-core available to Node and Chrome installed. Capture the live
// 393px phone, including CSS keycaps, filters, fonts and the Kubai SVG masks.
import { createRequire } from 'node:module';
import { writeFileSync, readFileSync } from 'node:fs';
const { chromium } = createRequire(import.meta.url)('playwright-core');
const resources = new URL('../entry/src/main/resources/', import.meta.url);
function emit(name, data) {
  const path = new URL(name, resources);
  if (!process.argv.includes('--check')) writeFileSync(path, data);
  else if (!readFileSync(path).equals(data)) throw Error(`Stale artwork: ${name}`);
}
const browser = await chromium.launch({ channel: 'chrome' });
try {
  const page = await browser.newPage({ deviceScaleFactor: 3 });
  await page.goto(new URL('../../../docs/design/mobile-ui-wireframe.html', import.meta.url).href);
  await page.evaluate(() => {
    document.body.classList.remove('show-annotations');
    const stage = document.querySelector('.nav2-hero-stage');
    const width = stage.offsetWidth;
    const phone = stage.closest('.phone');
    document.body.replaceChildren(phone);
    phone.replaceChildren(stage);
    phone.style.cssText = 'position:fixed;top:0;left:0;transform:none;border:none;border-radius:0';
    stage.style.cssText = `position:absolute;top:0;left:0;width:${width}px`;
    return document.fonts.ready.then(() => true);
  });
  for (const mode of ['base', 'dark']) {
    for (let i = 0; i < 3; i++) {
      await page.evaluate(([mode, i]) => {
        document.body.dataset.theme = mode === 'base' ? 'light' : 'dark';
        const stage = document.querySelector('.nav2-hero-stage');
        stage.className = `nav2-hero-stage sky-${i}`;
        stage.innerHTML = renderNav2HeroVisual(i);
      }, [mode, i]);
      emit(`${mode}/media/home_hero_${i}.png`, await page.locator('.nav2-hero-stage').screenshot({ animations: 'disabled' }));
    }
  }
  // Frame zero is always the resting SVG (draw effects start invisible).
  const durations = { chart: 830, book: 780, sparkles: 800, sliders: 910, grid: 830, translate: 860, clock: 1050, plus: 820 };
  for (const [name, duration] of Object.entries(durations)) {
    const data = await page.evaluate(async ([name, duration]) => {
      const canvas = document.createElement('canvas');
      canvas.width = 60;
      canvas.height = 60 * 64;
      const ctx = canvas.getContext('2d');
      const host = document.createElement('div');
      host.innerHTML = ic(name, name === 'plus' ? 22 : 20, 1.85, name === 'chart' ? 'duo' : 'outline');
      const svg = host.firstElementChild;
      // Red and blue are independent masks for the two native theme colors.
      svg.style.color = '#f00';
      for (const path of svg.querySelectorAll('[stroke^="var(--kl-light"]')) {
        path.setAttribute('stroke', '#00f');
      }
      const ctrl = KubaiEngine.attach(svg);
      svg.setAttribute('width', '60');
      svg.setAttribute('height', '60');
      for (let frame = 0; frame < 64; frame++) {
        if (frame) ctrl.at((frame - 1) * duration / 63);
        const image = new Image();
        image.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(new XMLSerializer().serializeToString(svg));
        await image.decode();
        ctx.drawImage(image, 0, frame * 60);
      }
      return canvas.toDataURL().split(',')[1];
    }, [name, duration]);
    emit(`base/media/dock_${name}.png`, Buffer.from(data, 'base64'));
  }
} finally { await browser.close(); }
