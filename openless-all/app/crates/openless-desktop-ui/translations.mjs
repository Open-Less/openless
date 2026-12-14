import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import module from 'node:module';
import { join } from 'node:path';
import { resolve } from './resolve.mjs';

if (module.registerHooks) module.registerHooks({ resolve });
else module.register('./resolve.mjs', import.meta.url);
const { localeResources, localeLoaders, SUPPORTED_LOCALES } = await import('../../src/i18n/resources.ts');
const { zhCN } = await import('../../src/i18n/zh-CN.ts');
const { desktopUsageMessages } = await import('../../src/i18n/desktopUsage.ts');
const navigation = await import('../../src/features/settings/shell/navigation.ts');
const os = { darwin: 'mac', win32: 'win', macos: 'mac', windows: 'win', linux: 'linux' }[
  process.env.CARGO_CFG_TARGET_OS ?? process.platform
];
const sections = navigation.SETTINGS_SECTIONS.map(({ id, icon }) => ({
  id, icon, title: `modal.sections.${id}`, description: `modal.descriptions.${id}`,
}));
const pages = [
  ...navigation.visibleGeneralPages('desktop', os, true).map((page) => ({
    ...page, section: 'general', description: page.descriptionKey,
  })),
  ...navigation.visibleAdvancedPages('desktop', os, true).map((page) => ({
    ...page, section: 'advanced', description: navigation.advancedPageDescriptionKey(page.id) ?? '',
  })),
  ...[
    ['llm', 'sparkle', 'settings.providers.llmTitle'],
    ['asr', 'mic', 'settings.providers.asrTitle'],
    ['omni', 'bolt', 'settings.providers.omniTitle'],
    ['connections', 'link', 'settings.network.title'],
  ].map(([id, icon, titleKey]) => ({
    id, icon, titleKey, section: 'services', description: 'modal.descriptions.services',
  })),
].map((page) => ({
  ...page,
  title: page.titleKey,
  keywords: navigation.SETTINGS_SUBPAGE_KEYWORDS[`${page.section}:${page.id}`] ?? '',
}));
const roots = [
  join(import.meta.dirname, 'src'),
  join(import.meta.dirname, '../openless-desktop-bridge/src'),
];
const literals = new Set(['macDictationKey.Busy']);
const direct = new Set();
for (const item of [...sections, ...pages]) {
  literals.add(item.title);
  if (item.description) literals.add(item.description);
}
for (const item of sections) literals.add(`modal.searchKeywords.${item.id}`);
for (const root of roots) {
  for (const file of readdirSync(root, { recursive: true })) {
    if (!file.endsWith('.rs')) continue;
    const source = readFileSync(join(root, file), 'utf8');
    for (const match of source.matchAll(/"([a-zA-Z][\w-]*(?:\.[\w-]+)+)"/g)) literals.add(match[1]);
    for (const match of source.matchAll(/\.t\(\s*"([^"]+)"/g)) {
      direct.add(match[1]);
      literals.add(match[1]);
    }
  }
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
  const selected = {
    'hotkey.modeDoubleClickSuffix': {
      'zh-CN': '（双击）', 'zh-TW': '（按兩下）', en: '(Double press)', ja: '（2回押す）',
      ko: '(두 번 누르기)', es: '(Doble pulsación)', fr: '(Double pression)', de: '(Zweimal drücken)',
    }[locale],
  };
  const month = new Intl.DateTimeFormat(locale, { month: 'short', timeZone: 'UTC' });
  for (let index = 1; index <= 12; index++) {
    selected[`months.${index}`] = month.format(new Date(Date.UTC(2024, index - 1, 1)));
  }
  for (const key of literals) {
    const value = key.split('.').reduce((node, part) => node?.[part], messages);
    if (typeof value === 'string') selected[key] = value;
  }
  strings[locale] = selected;
}
const entry = ({ id, section = '', icon, title, description, keywords }) => {
  const aliases = keywords ?? [
    ...Object.values(strings).flatMap((locale) => [
      locale[title], locale[description], locale[`modal.searchKeywords.${id}`],
    ]),
    id === 'about' ? navigation.ABOUT_LINK_KEYWORDS : '',
  ].join(' ');
  return `Entry { id: ${JSON.stringify(id)}, section: ${JSON.stringify(section)}, icon: ${JSON.stringify(icon)}, title: ${JSON.stringify(title)}, description: ${JSON.stringify(description)}, keywords: ${JSON.stringify(aliases.toLowerCase())} }`;
};
const targets = `const SECTIONS: &[Entry] = &[${sections.map(entry).join(',\n')}];
const PAGES: &[Entry] = &[${pages.map(entry).join(',\n')}];`;
const icons = JSON.parse(readFileSync(join(import.meta.dirname, 'icons.json'), 'utf8')).icons;
for (const target of [...sections, ...pages]) {
  if (!icons[target.icon]) throw new Error(`Missing icon for ${target.id}`);
}
if (process.argv.includes('--check')) {
  for (const [locale, messages] of Object.entries(strings)) {
    const missing = [...direct].filter((key) => !messages[key]);
    console.log(`${locale} ${Object.keys(messages).length} translations, missing ${missing.join(', ') || 'none'}`);
    if (missing.length) process.exitCode = 1;
  }
} else {
  const output = process.env.OUT_DIR;
  writeFileSync(join(output, 'settings.rs'), targets);
  const locales = [];
  for (const [locale, messages] of Object.entries(strings)) {
    const name = `${locale}.json`;
    writeFileSync(join(output, name), JSON.stringify({ ...strings.en, ...messages }));
    locales.push(`"${locale}" => include_str!(concat!(env!("OUT_DIR"), "/${name}")),`);
  }
  writeFileSync(join(output, 'locales.rs'), `
fn translations(language: &str) -> serde_json::Result<Value> {
    serde_json::from_str(match language {
        ${locales.join('\n        ')}
        _ => include_str!(concat!(env!("OUT_DIR"), "/en.json")),
    })
}
`);
}
