import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { ICONS } from '../../src/ui/icons/Icon.tsx';

const output = process.env.OUT_DIR;
const icons = Object.entries(ICONS).map(([name, component]) => {
  const svg = renderToStaticMarkup(createElement(component, { size: 16, strokeWidth: 1.75 }));
  writeFileSync(join(output, `${name}.svg`), svg);
  return `  "openless/${name}.svg" => Some(include_bytes!(concat!(env!("OUT_DIR"), "/${name}.svg")).as_slice()),`;
});
writeFileSync(join(output, 'icons.rs'), ['match path {', ...icons, '  _ => None,', '}'].join('\n'));

const load = (file) => import(`../../src/i18n/${file}.ts`);
const { withDeletionMessages } = await load('deletionMessages');
const supplements = {
  modelDownloads: (await load('modelDownloads')).modelDownloadMessages,
  appStyles: (await load('appStyleMessages')).appStyleMessages,
  historyLearning: (await load('historyLearning')).historyLearningMessages,
  askTurnReference: (await load('askTurnReference')).askTurnReferenceMessages,
  emptyStates: (await load('emptyStates')).emptyStateMessages,
  vocabGroups: (await load('vocabularyGroups')).vocabularyGroupMessages,
  aboutResources: (await load('aboutResources')).aboutResourceMessages,
};
for (const locale of ['zh-CN', 'zh-TW', 'en', 'ja', 'ko', 'es', 'fr', 'de']) {
  const messages = (await load(locale))[locale.replace('-', '')];
  const catalog = withDeletionMessages(messages, locale);
  for (const [key, translations] of Object.entries(supplements)) {
    catalog[key] = translations[locale];
  }
  writeFileSync(join(process.env.OUT_DIR, `${locale}.json`), JSON.stringify(catalog));
}
