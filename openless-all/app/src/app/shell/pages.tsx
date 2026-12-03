import { lazy, type ComponentType } from 'react';
import { historyStore } from '../../data/history';
import { History } from '../../features/history/History';
import { Overview } from '../../features/overview/Overview';
import { preloadStylePacks } from '../../data/style-packs';
import { preloadVocabEntries } from '../../data/vocabulary';
import type { AppTab } from './navigation';

const loaders = {
  ask: () => import('../../features/qa/AskTool').then((module) => ({ default: module.AskTool })),
  appStyles: () =>
    import('../../features/style-packs/AppStyleRouting').then((module) => ({
      default: module.AppStyleRouting,
    })),
  usage: () => import('../../features/usage/Usage').then((module) => ({ default: module.Usage })),
  vocab: () =>
    import('../../features/vocabulary/Vocab').then((module) => ({ default: module.Vocab })),
  style: () =>
    import('../../features/style-packs/Style').then((module) => ({ default: module.Style })),
  marketplace: () =>
    import('../../features/marketplace/Marketplace').then((module) => ({
      default: module.Marketplace,
    })),
  translation: () =>
    import('../../features/translation/Translation').then((module) => ({
      default: module.Translation,
    })),
  quickNote: () =>
    import('../../features/quick-note/QuickNote').then((module) => ({ default: module.QuickNote })),
  corrections: () =>
    import('../../features/corrections/Corrections').then((module) => ({
      default: module.Corrections,
    })),
};

export { Overview };

const pages: Partial<Record<AppTab, ComponentType>> = {
  // History is a primary destination on both desktop and mobile.
  history: History,
  usage: lazy(loaders.usage),
  ask: lazy(loaders.ask),
  vocab: lazy(loaders.vocab),
  style: lazy(loaders.style),
  appStyles: lazy(loaders.appStyles),
  marketplace: lazy(loaders.marketplace),
  translation: lazy(loaders.translation),
  quickNote: lazy(loaders.quickNote),
  corrections: lazy(loaders.corrections),
};

export function getPage(tab: AppTab) {
  return pages[tab] ?? Overview;
}

export function preloadPage(tab: AppTab) {
  if (tab in loaders) void loaders[tab as keyof typeof loaders]().catch(() => {});
  if (tab === 'history' || tab === 'quickNote') {
    void historyStore.records.load().catch(() => {});
    void preloadStylePacks();
  } else if (tab === 'style') {
    void preloadStylePacks();
  } else if (tab === 'vocab') {
    void preloadVocabEntries();
  }
}

let allPreloaded = false;

export function preloadAllPages() {
  if (allPreloaded) return;
  allPreloaded = true;
  for (const load of Object.values(loaders)) {
    void load().catch(() => {});
  }
  void historyStore.records.load().catch(() => {});
  void preloadStylePacks();
  void preloadVocabEntries();
}
