import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import * as lucide from 'lucide-react';
import { lineStill } from 'kubai-icons/line';

const root = import.meta.dirname;
const source = readFileSync(join(root, '../../src/ui/icons/Icon.tsx'), 'utf8');
const entries = source.match(/export const ICONS:[^=]+=\s*{([^}]+)}/)?.[1];
if (!entries) throw new Error('Missing desktop icon map');
const icons = {};
for (const entry of entries.split(',').map((value) => value.trim()).filter(Boolean)) {
  const [key, component] = entry.split(/:\s*/);
  const glyph = lucide[component === 'ImageIcon' ? 'Image' : component];
  if (!glyph) throw new Error(`Missing icon ${key}`);
  icons[key] = renderToStaticMarkup(createElement(glyph, { size: 24, strokeWidth: 1.75, color: '#fff' }));
}
icons.volume = renderToStaticMarkup(createElement(lucide.Volume2, { size: 24, strokeWidth: 1.75, color: '#fff' }));
const lines = readFileSync(join(root, '../../src/ui/icons/KubaiLineIcon.tsx'), 'utf8');
for (const [, key] of lines.matchAll(/from 'kubai-icons\/line\/icons\/([\w-]+)'/g)) {
  const { default: glyph } = await import(`kubai-icons/line/icons/${key}`);
  icons[`line-${key}`] = lineStill(glyph.line, { size: 24, s: 1.75, color: '#ffffff', id: key });
}
const notices = ['lucide-react', 'kubai-icons'].map((name) =>
  readFileSync(join(root, '../../node_modules', name, 'LICENSE'), 'utf8'));
const data = JSON.stringify({ notices, icons }, null, 2) + '\n';
const path = join(root, 'icons.json');
if (process.argv.includes('--check')) {
  if (data !== readFileSync(path, 'utf8')) throw new Error('Regenerate desktop icons with icons.mjs');
} else {
  writeFileSync(path, data);
}
console.log(`Verified ${Object.keys(icons).length} desktop SVGs`);
