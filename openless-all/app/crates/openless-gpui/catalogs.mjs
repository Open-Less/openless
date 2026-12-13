import { registerHooks } from 'node:module';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

// The existing translation modules use extensionless, relative TypeScript imports.
registerHooks({
  resolve(specifier, context, next) {
    if (specifier.startsWith('.') && !specifier.endsWith('.ts')) {
      return next(`${specifier}.ts`, context);
    }
    return next(specifier, context);
  },
});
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
