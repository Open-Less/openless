// Static native SVG assets extracted from the authoritative HTML (no Web runtime).
import { readFileSync, writeFileSync } from 'node:fs';
import vm from 'node:vm';
const root = new URL('../', import.meta.url);
const html = readFileSync(new URL('../../docs/design/mobile-ui-wireframe.html', root), 'utf8');
const start = html.indexOf('function gitOrbitAvatarSVG(');
const end = html.indexOf('\nconst EXTRA_LANG_POOL', start);
const orbit = vm.runInNewContext(html.slice(start, end) + '\ngitOrbitAvatarSVG(58)', {}, { timeout: 1000 })
  .replace('<svg ', '<svg xmlns="http://www.w3.org/2000/svg" ')
  .replaceAll('rgba(255,255,255,0.42)', '#FFFFFF').replace('stroke-width="1.5"', 'stroke-width="1.5" stroke-opacity="0.42"')
  .replaceAll('rgba(255,255,255,0.72)', '#FFFFFF').replace('stroke-width="1.2"', 'stroke-width="1.2" stroke-opacity="0.72"');
const lockStart = html.indexOf('if (kind === "icon-lock")');
const lock = html.slice(lockStart, html.indexOf('if (kind === "icon-lock-mic")', lockStart)).match(/return `([\s\S]*?)`;/)[1];
const duoLine = html.split('\n').find(line => line.startsWith('const KUBAI_DUOTONE = '));
const duo = JSON.parse(duoLine.slice('const KUBAI_DUOTONE = '.length).replace(/;$/, ''));
let stale = false;
function emit(mode, name, svg) {
  const url = new URL(`entry/src/main/resources/${mode}/media/${name}.svg`, root);
  const content = svg.trim() + '\n';
  if (process.argv.includes('--check')) {
    if (readFileSync(url, 'utf8') !== content) { console.error('Stale: ' + url.pathname); stale = true; }
  } else writeFileSync(url, content);
}
for (const mode of ['base', 'dark']) {
  emit(mode, 'account_orbit', orbit);
  const slate = mode === 'base' ? '#7a869d' : '#8E8E93';
  const surface = mode === 'base' ? '#FFFFFF' : '#1C1C1E';
  function mix(ink, weight) {
    return '#' + [0, 1, 2].map(i => Math.round(parseInt(ink.slice(1 + i * 2, 3 + i * 2), 16) * weight +
      parseInt(surface.slice(1 + i * 2, 3 + i * 2), 16) * (1 - weight)).toString(16).padStart(2, '0')).join('');
  }
  emit(mode, 'account_lock', lock.replace('<svg ', '<svg xmlns="http://www.w3.org/2000/svg" ')
    .replaceAll('var(--empty-slate)', slate).replaceAll('var(--empty-icon-body)', mix(slate, mode === 'base' ? 0.38 : 0.34)));
  for (const [name, key, ink] of [['account_user', 'user', '#8E8E93'], ['account_verified', 'userCheck', '#34C759'],
    ['account_refresh', 'refresh', '#007AFF'], ['account_sync_lock', 'lock', '#FF9500'], ['account_change', 'key', '#5856D6'],
    ['account_cloud', 'cloud', '#2B5EED'], ['account_key', 'key', '#2B5EED'], ['account_server', 'server', '#8E8E93']]) {
    if (!duo[key]) throw new Error('Missing prototype icon ' + key);
    const markup = duo[key].m.replaceAll('currentColor', ink)
      .replaceAll('var(--kd-b)', mix(ink, mode === 'base' ? 0.38 : 0.42)).replaceAll('__K__', name);
    emit(mode, name, `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none">${markup}</svg>`);
  }
}
if (stale) process.exitCode = 1;
else console.log('Account prototype vectors verified (orbit, lock, user, verified, cloud, key, server; light/dark).');
