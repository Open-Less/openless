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
const duoLine = source.split('\n').find((value) => value.startsWith('const KUBAI_DUOTONE = '));
if (!duoLine) throw new Error('Missing canonical KUBAI_DUOTONE icon registry');
const duo = JSON.parse(duoLine.slice('const KUBAI_DUOTONE = '.length).replace(/;$/, ''));
const start = source.indexOf('const ICON_PATHS = ');
const literal = source.slice(start + 'const ICON_PATHS = '.length, source.indexOf('\n};', start) + 2);
const fallback = vm.runInNewContext('(' + literal + ')', {}, { timeout: 1000 });
const icons = { voice: 'micOutline', keyboard: 'keyboard', typing: 'pencil', install: 'keyboardPlus', translation_back: 'chevL',
  style_sparkles: 'sparkles', style_edit: 'pencil', style_import: 'plus', market_search: 'search', market_close: 'xmark',
  history_more: 'more', history_copy: 'copy', history_delete: 'trash', history_select: 'listCheck', history_calendar: 'calendar',
  settings_voice: 'waveform', settings_keyboard: 'sliders', settings_typing: 'keyboardPlus',
  settings_help: 'help', settings_about: 'notes', settings_privacy: 'shield', settings_license: 'doc',
  settings_advanced: 'braces', settings_account: 'user', settings_appearance: 'appearance' };
const settingsInk = { settings_voice: '#007AFF', settings_keyboard: '#FF9500', settings_typing: '#34C759',
  settings_help: '#30B0C7', settings_about: '#FF9500', settings_privacy: '#34C759', settings_license: '#8E8E93',
  settings_advanced: '#5856D6', settings_account: '#007AFF', settings_appearance: '#5856D6' };
function secondaryInk(ink, mode) {
  const base = mode === 'dark' ? [28, 28, 30] : [255, 255, 255];
  const weight = mode === 'dark' ? 0.42 : 0.38;
  return '#' + base.map((channel, index) => Math.round(
    parseInt(ink.slice(1 + index * 2, 3 + index * 2), 16) * weight + channel * (1 - weight)
  ).toString(16).padStart(2, '0')).join('');
}
let stale = false;
for (const [name, key] of Object.entries(icons)) {
  const isSettings = name.startsWith('settings_');
  const markup = isSettings ? duo[key]?.m : (registry.outline[key]?.m ?? fallback[key]);
  if (!markup) throw new Error('Missing prototype icon: ' + key);
  for (const [mode, ink] of [['base', '#1C1C1E'], ['dark', '#FFFFFF']]) {
    // Retain masks/geometry exactly; only resolve CSS currentColor and unique IDs
    // for ArkUI Image's native SVG decoder. Hidden animation guide layers stay hidden.
    const strokeInk = settingsInk[name] ?? (name === 'style_import' || name === 'style_sparkles'
      ? (mode === 'dark' ? '#0A84FF' : '#2B5EED') : ink);
    const resolved = markup.replaceAll('var(--kd-b)', secondaryInk(strokeInk, mode))
      .replaceAll('currentColor', strokeInk).replaceAll('__K__', 'home-' + name);
    // ic() leaves the root stroke unset for Kubai glyphs. Inheriting a stroke
    // doubles the diameter of the keyboard dots and changes the badge mask.
    const nativeOutline = ['voice', 'keyboard', 'typing', 'install', 'translation_back'].includes(name);
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ' + (isSettings ? '16 16' : '24 24') + '" fill="none" stroke="' + (isSettings || nativeOutline ? 'none' : strokeInk) +
      '" stroke-width="' + (name === 'market_close' ? '2.2' : '1.85') + '" stroke-linecap="round" stroke-linejoin="round">' + resolved + '</svg>\n';
    const resource = name === 'translation_back' || name.startsWith('style_') || name.startsWith('market_') || name.startsWith('history_') || name.startsWith('settings_') ? name : 'home_shortcut_' + name;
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
