import type { OS } from '../../../runtime/environment';
import type { PlatformKind } from '../../../api/contracts';
import { ASK_ANYTHING_AVAILABLE } from '../../../lib/appVersion';

export type SettingsSectionId =
  | 'general'
  | 'inputMethod'
  | 'shortcuts'
  | 'appearance'
  | 'services'
  | 'cloudServices'
  | 'privacy'
  | 'advanced'
  | 'about';

export const ADVANCED_PAGES = [
  { id: 'localModels', icon: 'mic', titleKey: 'experimentalAsr.title', beta: true },
  { id: 'intentRouting', icon: 'sparkle', titleKey: 'askEntrySettings.routing', beta: true },
  {
    id: 'cursorContext',
    icon: 'search',
    titleKey: 'settings.advancedPages.cursorContextTitle',
    beta: true,
  },
  {
    id: 'dictationReferences',
    icon: 'paperclip',
    titleKey: 'settings.advancedPages.dictationReferencesTitle',
    beta: true,
  },
  {
    id: 'voiceEnhancement',
    icon: 'mic',
    titleKey: 'settings.advancedPages.voiceEnhancementTitle',
    beta: true,
  },
  {
    id: 'liveInput',
    icon: 'keyboard',
    titleKey: 'settings.advancedPages.liveInputTitle',
    beta: true,
  },
  {
    id: 'polishStrategy',
    icon: 'pencil',
    titleKey: 'settings.advancedPages.polishStrategyTitle',
    beta: true,
  },
  { id: 'webSearch', icon: 'search', titleKey: 'settings.advancedPages.webSearchTitle' },
  {
    id: 'startupDiagnostics',
    icon: 'bolt',
    titleKey: 'settings.advancedPages.startupDiagnosticsTitle',
  },
  { id: 'customSyncServer', icon: 'cloud', titleKey: 'cloudSyncE2ee.customServerTitle' },
  { id: 'debug', icon: 'bolt', titleKey: 'settings.debug.title' },
] as const;

export type AdvancedPage = (typeof ADVANCED_PAGES)[number];
export type AdvancedPageId = AdvancedPage['id'];

export function advancedPageDescriptionKey(page: AdvancedPageId): string | undefined {
  if (page === 'dictationReferences') return undefined;
  return page === 'intentRouting' ? 'askEntrySettings.routingHint' : `modal.advancedPages.${page}`;
}

export const GENERAL_PAGES = [
  {
    id: 'recording',
    icon: 'mic',
    titleKey: 'settings.generalPages.recordingTitle',
    descriptionKey: 'settings.generalPages.recordingDesc',
  },
  {
    id: 'translation',
    icon: 'translate',
    titleKey: 'shiftTranslation.title',
    descriptionKey: 'shiftTranslation.description',
  },
  {
    id: 'askEntry',
    icon: 'sparkle',
    titleKey: 'askEntrySettings.title',
    descriptionKey: 'askEntrySettings.description',
  },
  {
    id: 'askHistory',
    icon: 'history',
    titleKey: 'selectionAsk.history.title',
    descriptionKey: 'selectionAsk.history.desc',
  },
  {
    id: 'capsule',
    icon: 'layout',
    titleKey: 'settings.generalPages.capsuleTitle',
    descriptionKey: 'settings.generalPages.capsuleDesc',
  },
  {
    id: 'textInput',
    icon: 'pencil',
    titleKey: 'settings.generalPages.textInputTitle',
    descriptionKey: 'settings.generalPages.textInputDesc',
  },
  {
    id: 'phone',
    icon: 'link',
    titleKey: 'settings.generalPages.phoneTitle',
    descriptionKey: 'settings.generalPages.phoneDesc',
  },
] as const;

export type GeneralPage = (typeof GENERAL_PAGES)[number];
export type GeneralPageId = GeneralPage['id'];

export function visibleGeneralPages(
  platform: PlatformKind | undefined,
  os?: OS,
  native = false,
): GeneralPage[] {
  const unifiedAsk = native && platform === 'desktop' && (os === 'mac' || os === 'win');
  return GENERAL_PAGES.filter((page) => {
    if ((page.id === 'askEntry' || page.id === 'askHistory') && !ASK_ANYTHING_AVAILABLE) return false;
    if (page.id === 'translation') return platform == null || platform === 'desktop';
    if (page.id === 'askEntry') return unifiedAsk;
    if (page.id === 'askHistory') return !unifiedAsk;
    if (page.id === 'phone') return platform === 'desktop';
    if (page.id === 'capsule') return platform == null || platform === 'desktop';
    return true;
  });
}

export function visibleAdvancedPages(
  platform: PlatformKind | undefined,
  os: OS,
  dictationReferencesSupported = false,
): AdvancedPage[] {
  return ADVANCED_PAGES.filter((page) => {
    if (page.id === 'dictationReferences')
      return platform === 'desktop' && dictationReferencesSupported;
    if (page.id === 'intentRouting') return platform === 'desktop' && (os === 'mac' || os === 'win');
    if (page.id === 'liveInput') return platform === 'desktop' && os === 'win';
    if (page.id === 'localModels') return platform === 'desktop' && os === 'mac';
    if (page.id === 'debug')
      return platform === 'desktop' || platform === 'android' || platform === 'harmony';
    return true;
  });
}

// Native readers exist on macOS, Windows, and Android. Generic mobile and Harmony
// have no cursor-context capture, so the toggle stays hidden there.
export function showsCursorContextControl(platform: PlatformKind | undefined, os: OS): boolean {
  if (platform === 'mobile' || platform === 'harmony' || os === 'harmony') return false;
  if (platform === 'android' || os === 'android') return true;
  return os === 'mac' || os === 'win';
}

export interface SettingsNavigationItem {
  id: SettingsSectionId;
  icon: string;
}

export const SETTINGS_SECTIONS: SettingsNavigationItem[] = [
  { id: 'general', icon: 'mic' },
  { id: 'inputMethod', icon: 'keyboard' },
  { id: 'shortcuts', icon: 'bolt' },
  { id: 'services', icon: 'sparkle' },
  { id: 'cloudServices', icon: 'cloud' },
  { id: 'appearance', icon: 'settings' },
  { id: 'privacy', icon: 'shield' },
  { id: 'advanced', icon: 'flask' },
  { id: 'about', icon: 'info' },
];

export function visibleSettingsSections(
  supportsDesktopHotkey: boolean,
  platform?: PlatformKind,
): SettingsNavigationItem[] {
  return SETTINGS_SECTIONS.filter((item) => {
    if (item.id === 'shortcuts') return supportsDesktopHotkey;
    if (item.id === 'inputMethod') return platform === 'android';
    return true;
  });
}

export interface SearchableSettingsSection extends SettingsNavigationItem {
  title: string;
  description: string;
  keywords: string;
}

export function searchSettingsSections<T extends SearchableSettingsSection>(
  sections: T[],
  query: string,
): T[] {
  const normalize = (text: string) => text.normalize('NFKC').toLocaleLowerCase();
  const terms = normalize(query).trim().split(/\s+/).filter(Boolean);
  return sections.filter((item) => {
    const text = normalize(`${item.title} ${item.description} ${item.keywords}`);
    return terms.every((term) => text.includes(term));
  });
}

export type ServiceViewId = 'llm' | 'asr' | 'omni' | 'models' | 'connections';

export function availableServiceViews(localModels: boolean, os?: OS): ServiceViewId[] {
  return [
    'llm',
    'asr',
    'omni',
    ...(localModels || os === 'mac' ? (['models'] as const) : []),
    'connections',
  ];
}

export function isServiceViewInactive(
  view: ServiceViewId,
  multimodal: boolean,
  os?: OS,
  voiceActivationModels = false,
): boolean {
  if (view === 'models' && os === 'win' && voiceActivationModels) return false;
  if (view === 'models' && os === 'mac') return true;
  return multimodal ? view !== 'omni' && view !== 'connections' : view === 'omni';
}

export function resolveServiceView(
  requested: ServiceViewId,
  available: ServiceViewId[],
  multimodal: boolean,
  os?: OS,
  voiceActivationModels = false,
): ServiceViewId {
  const enabled = available.filter(
    (view) => !isServiceViewInactive(view, multimodal, os, voiceActivationModels),
  );
  return enabled.includes(requested) ? requested : enabled[0];
}
