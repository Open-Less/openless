import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import module from 'node:module';
import { join } from 'node:path';
import { resolve } from './resolve.mjs';

if (module.registerHooks) module.registerHooks({ resolve });
else module.register('./resolve.mjs', import.meta.url);
const { localeResources, localeLoaders, SUPPORTED_LOCALES } = await import('../../src/i18n/resources.ts');
const { zhCN } = await import('../../src/i18n/zh-CN.ts');
const { desktopUsageMessages } = await import('../../src/i18n/desktopUsage.ts');
const root = join(import.meta.dirname, 'src');
const literals = new Set();
const direct = new Set();
for (const file of readdirSync(root, { recursive: true })) {
  if (!file.endsWith('.rs')) continue;
  const source = readFileSync(join(root, file), 'utf8');
  for (const match of source.matchAll(/"([a-zA-Z][\w-]*(?:\.[\w-]+)+)"/g)) literals.add(match[1]);
  for (const match of source.matchAll(/\.t\(\s*"([^"]+)"/g)) direct.add(match[1]);
}

const strings = {};
for (const locale of SUPPORTED_LOCALES) {
  const base = locale === 'zh-CN' ? zhCN : await localeLoaders[locale]();
  const messages = { ...localeResources(base, locale), desktopUsage: desktopUsageMessages[locale] };
  for (const key of literals) {
    if (Object.hasOwn(messages, key.split('.')[0])) direct.add(key);
  }
  for (const name of Object.keys(messages.settings.providers.presets)) literals.add(`settings.providers.presets.${name}`);
  for (const state of Object.keys(messages.siwc.states)) literals.add(`siwc.states.${state}`);
  const selected = {};
  for (const key of literals) {
    const value = key.split('.').reduce((node, part) => node?.[part], messages);
    if (typeof value === 'string') selected[key] = value;
  }
  strings[locale] = selected;
}
if (process.argv.includes('--check')) {
  for (const [locale, messages] of Object.entries(strings)) {
    const missing = [...direct].filter((key) => !messages[key]);
    console.log(`${locale} ${Object.keys(messages).length} translations, missing ${missing.join(', ') || 'none'}`);
    if (missing.length) process.exitCode = 1;
  }
} else {
  writeFileSync(join(process.env.OUT_DIR, 'translations.json'), JSON.stringify(strings));
}
