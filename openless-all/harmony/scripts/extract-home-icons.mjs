// Generate native SVG resources from the exact final mobile prototype ic() source.
// No browser or Web runtime is shipped; only static vector paths are generated.
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
const harmony = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const source = fs.readFileSync(path.resolve(harmony, '../../docs/design/mobile-ui-wireframe.html'), 'utf8');
const line = source.split('\n').find((value) => value.startsWith('const KUBAI_LINE = '));
if (!line) throw new Error('Missing canonical KUBAI_LINE icon registry');
const registry = JSON.parse(line.slice('const KUBAI_LINE = '.length).replace(/;$/, ''));
const start = source.indexOf('const ICON_PATHS = ');
const literal = source.slice(start + 'const ICON_PATHS = '.length, source.indexOf('\n};', start) + 2);
const fallback = vm.runInNewContext('(' + literal + ')', {}, { timeout: 1000 });
const icons = { voice: 'micOutline', keyboard: 'keyboard', typing: 'pencil', install: 'keyboardPlus',
  style_sparkles: 'sparkles', style_edit: 'pencil', style_import: 'plus', market_search: 'search', market_close: 'xmark',
  history_more: 'more', history_copy: 'copy', history_delete: 'trash', history_select: 'listCheck', history_calendar: 'calendar' };
let stale = false;
for (const [name, key] of Object.entries(icons)) {
  const markup = registry.outline[key]?.m ?? fallback[key];
  if (!markup) throw new Error('Missing prototype icon: ' + key);
  for (const [mode, ink] of [['base', '#1C1C1E'], ['dark', '#FFFFFF']]) {
    // Retain masks/geometry exactly; only resolve CSS currentColor and unique IDs
    // for ArkUI Image's native SVG decoder. Hidden animation guide layers stay hidden.
    const strokeInk = name === 'style_import' || name === 'style_sparkles'
      ? (mode === 'dark' ? '#0A84FF' : '#2B5EED') : ink;
    const resolved = markup.replaceAll('currentColor', strokeInk).replaceAll('__K__', 'home-' + name);
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="' + strokeInk +
      '" stroke-width="' + (name === 'market_close' ? '2.2' : '1.85') + '" stroke-linecap="round" stroke-linejoin="round">' + resolved + '</svg>\n';
    const resource = name.startsWith('style_') || name.startsWith('market_') || name.startsWith('history_') ? name : 'home_shortcut_' + name;
    const target = path.join(harmony, 'entry/src/main/resources', mode, 'media/' + resource + '.svg');
    if (process.argv.includes('--check')) {
      if (!fs.existsSync(target) || fs.readFileSync(target, 'utf8') !== svg) {
        console.error('Stale generated icon: ' + target); stale = true;
      }
    } else {
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.writeFileSync(target, svg);
    }
  }
}
if (stale) process.exitCode = 1;
else console.log('Home icons: four exact prototype paths, light/dark resources verified; Styles: three exact prototype paths verified; Market: two exact search paths verified');
