import type { zhCN } from './zh-CN';
import { withDeletionMessages } from './deletionMessages';
import { appStyleMessages } from './appStyleMessages';
import { modelDownloadMessages } from './modelDownloads';
import { historyLearningMessages } from './historyLearning';
import { askTurnReferenceMessages } from './askTurnReference';
import { emptyStateMessages } from './emptyStates';
import { vocabularyGroupMessages } from './vocabularyGroups';
import { aboutResourceMessages } from './aboutResources';

export const SUPPORTED_LOCALES = ['zh-CN', 'zh-TW', 'en', 'ja', 'ko', 'es', 'fr', 'de'] as const;
export type SupportedLocale = (typeof SUPPORTED_LOCALES)[number];

export const localeLoaders: Record<Exclude<SupportedLocale, 'zh-CN'>, () => Promise<typeof zhCN>> = {
  'zh-TW': () => import('./zh-TW').then((module) => module.zhTW),
  en: () => import('./en').then((module) => module.en),
  ja: () => import('./ja').then((module) => module.ja),
  ko: () => import('./ko').then((module) => module.ko),
  es: () => import('./es').then((module) => module.es),
  fr: () => import('./fr').then((module) => module.fr),
  de: () => import('./de').then((module) => module.de),
};

export function localeResources(messages: typeof zhCN, lng: SupportedLocale) {
  return {
    ...withDeletionMessages(messages, lng),
    modelDownloads: modelDownloadMessages[lng],
    appStyles: appStyleMessages[lng],
    historyLearning: historyLearningMessages[lng],
    askTurnReference: askTurnReferenceMessages[lng],
    emptyStates: emptyStateMessages[lng],
    vocabGroups: vocabularyGroupMessages[lng],
    aboutResources: aboutResourceMessages[lng],
  };
}
