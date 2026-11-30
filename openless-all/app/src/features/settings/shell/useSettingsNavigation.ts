import { useEffect, useLayoutEffect, useRef, useState, type MutableRefObject } from 'react';
import { useTranslation } from 'react-i18next';
import { getDictationReferencesStatus } from '../../../api/dictationReferences';
import { ensureLocaleLoaded, SUPPORTED_LOCALES } from '../../../i18n';
import { isTauriHost, type OS } from '../../../runtime/environment';
import { getCachedPlatformCapabilities, getPlatformCapabilities } from '../../../runtime/platform';
import {
  ABOUT_PAGES,
  SETTINGS_SECTIONS,
  SETTINGS_SUBPAGE_KEYWORDS,
  advancedPageDescriptionKey,
  availableServiceViews,
  searchSettingsTargets,
  visibleAdvancedPages,
  visibleGeneralPages,
  visibleSettingsSections,
  type AboutPageId,
  type AdvancedPageId,
  type GeneralPageId,
  type SearchableSettingsTarget,
  type ServiceViewId,
  type SettingsSectionId,
} from './navigation';

export function useSettingsNavigation({
  os,
  initialSettingsSection,
  initialServiceView,
  channelCloseRef,
  beforeLeave,
  onClose,
}: {
  os: OS;
  initialSettingsSection?: SettingsSectionId;
  initialServiceView?: ServiceViewId;
  channelCloseRef: MutableRefObject<(() => void) | null>;
  beforeLeave: (action: () => void | Promise<void>) => Promise<boolean>;
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [searchAliases, setSearchAliases] = useState<Record<string, string>>({});
  useEffect(() => {
    let active = true;
    void Promise.all(SUPPORTED_LOCALES.map(ensureLocaleLoaded)).then(() => {
      if (!active) return;
      setSearchAliases(Object.fromEntries(SETTINGS_SECTIONS.map(({ id }) => [
        id,
        SUPPORTED_LOCALES.flatMap((locale) => {
          const translate = i18n.getFixedT(locale);
          return ['sections', 'descriptions', 'searchKeywords'].map((part) =>
            translate(`modal.${part}.${id}`),
          );
        }).join(' '),
      ])));
    });
    return () => { active = false; };
  }, [i18n]);
  const [section, setSection] = useState(initialSettingsSection ?? 'general');
  const [generalPage, setGeneralPage] = useState<GeneralPageId | 'root'>('root');
  const [advancedPage, setAdvancedPage] = useState<AdvancedPageId | null>(null);
  const [aboutPage, setAboutPage] = useState<AboutPageId | 'root'>('root');
  const [voiceSettingsOpen, setVoiceSettingsOpen] = useState(false);
  const [requestedServiceView, setRequestedServiceView] = useState(initialServiceView);
  const [asrNavigation, setAsrNavigation] = useState(0);
  const [query, setQuery] = useState('');
  const [platformCaps, setPlatformCaps] = useState(getCachedPlatformCapabilities);
  const [referencesSupported, setReferencesSupported] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const surfaceRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const pendingQuery = useRef('');
  const returnEntry = useRef<GeneralPageId | AdvancedPageId | AboutPageId | null>(null);
  const focusHeading = useRef(false);
  const supportsShortcuts = platformCaps?.supportsDesktopHotkey ?? (os === 'mac' || os === 'win');
  const sections = visibleSettingsSections(supportsShortcuts, platformCaps?.platform).map(
    (item) => ({
      ...item,
      title: t(`modal.sections.${item.id}`),
      description: t(`modal.descriptions.${item.id}`),
      keywords: `${t(`modal.searchKeywords.${item.id}`)} ${searchAliases[item.id] ?? ''}`,
    }),
  );
  const generalPages = visibleGeneralPages(platformCaps?.platform, os, isTauriHost());
  const advancedPages = visibleAdvancedPages(platformCaps?.platform, os, referencesSupported);
  const serviceViews = availableServiceViews(platformCaps?.supportsLocalModels === true, os);
  const serviceViewMeta: Record<ServiceViewId, { icon: string; titleKey: string }> = {
    llm: { icon: 'sparkle', titleKey: 'settings.providers.llmTitle' },
    asr: { icon: 'mic', titleKey: 'settings.providers.asrTitle' },
    omni: { icon: 'bolt', titleKey: 'settings.providers.omniTitle' },
    models: { icon: 'mic', titleKey: 'localAsr.title' },
    connections: { icon: 'link', titleKey: 'settings.network.title' },
  };
  const searchableTargets: SearchableSettingsTarget[] = [
    ...sections.map((item) => ({
      key: `section:${item.id}`,
      section: item.id,
      icon: item.icon,
      title: item.title,
      description: item.description,
      keywords: item.keywords,
    })),
    ...generalPages.map((page) => ({
      key: `general:${page.id}`,
      section: 'general' as const,
      generalPage: page.id,
      icon: page.icon,
      title: t(page.titleKey),
      parentTitle: t('modal.sections.general'),
      description: t(page.descriptionKey),
      keywords: SETTINGS_SUBPAGE_KEYWORDS[`general:${page.id}`] ?? '',
    })),
    ...serviceViews.map((view) => ({
      key: `services:${view}`,
      section: 'services' as const,
      serviceView: view,
      icon: serviceViewMeta[view].icon,
      title: t(serviceViewMeta[view].titleKey),
      parentTitle: t('modal.sections.services'),
      description: t('modal.descriptions.services'),
      keywords: SETTINGS_SUBPAGE_KEYWORDS[`services:${view}`] ?? '',
    })),
    ...advancedPages.map((page) => {
      const descKey = advancedPageDescriptionKey(page.id);
      return {
        key: `advanced:${page.id}`,
        section: 'advanced' as const,
        advancedPage: page.id,
        icon: page.icon,
        title: t(page.titleKey),
        parentTitle: t('modal.sections.advanced'),
        description: descKey ? t(descKey) : '',
        keywords: SETTINGS_SUBPAGE_KEYWORDS[`advanced:${page.id}`] ?? '',
      };
    }),
    ...ABOUT_PAGES.map((page) => ({
      key: `about:${page.id}`,
      section: 'about' as const,
      aboutPage: page.id,
      icon: page.icon,
      title: t(page.titleKey),
      parentTitle: t('modal.sections.about'),
      description: t(page.descriptionKey),
      keywords: SETTINGS_SUBPAGE_KEYWORDS[`about:${page.id}`] ?? '',
    })),
  ];
  const searching = query.trim().length > 0;
  const results = searchSettingsTargets(searchableTargets, query);
  const activeAdvancedPage =
    section === 'advanced' && !searching
      ? advancedPages.find((page) => page.id === advancedPage)
      : undefined;
  const advancedDescriptionKey = activeAdvancedPage && advancedPageDescriptionKey(activeAdvancedPage.id);
  const activeGeneralPage =
    section === 'general' && !searching
      ? generalPages.find((page) => page.id === generalPage)
      : undefined;
  const activeAboutPage =
    section === 'about' && !searching
      ? ABOUT_PAGES.find((page) => page.id === aboutPage)
      : undefined;
  const showingVoiceSettings = activeAdvancedPage?.id === 'voiceEnhancement' && voiceSettingsOpen;
  const contentTitle = searching
    ? t('modal.searchResults')
    : showingVoiceSettings
      ? t('settings.recording.dsp.title')
      : activeAdvancedPage
        ? t(activeAdvancedPage.titleKey)
        : activeGeneralPage
          ? t(activeGeneralPage.titleKey)
          : activeAboutPage
            ? t(activeAboutPage.titleKey)
            : t(`modal.sections.${section}`);
  const contentDescription = searching
    ? t('modal.searchCount', { count: results.length })
    : showingVoiceSettings
      ? t('settings.recording.dsp.description')
      : activeAdvancedPage
        ? advancedDescriptionKey ? t(advancedDescriptionKey) : ''
        : activeGeneralPage
          ? t(activeGeneralPage.descriptionKey)
          : activeAboutPage
            ? t(activeAboutPage.descriptionKey)
            : t(`modal.descriptions.${section}`);

  useEffect(() => {
    let active = true;
    void getPlatformCapabilities()
      .then(async (caps) => {
        if (!active) return;
        setPlatformCaps(caps);
        if (caps.platform === 'desktop') {
          const { supported } = await getDictationReferencesStatus();
          if (active) setReferencesSupported(supported);
        }
      })
      .catch((error) => {
        if (active) console.warn('[settings] capability read failed', error);
      });
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    if (!supportsShortcuts && section === 'shortcuts') setSection('general');
    if (platformCaps && platformCaps.platform !== 'android' && section === 'inputMethod')
      setSection('general');
  }, [supportsShortcuts, platformCaps, section]);

  useLayoutEffect(() => {
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
  }, [section, searching, advancedPage, generalPage, aboutPage, voiceSettingsOpen]);

  useEffect(() => {
    if (advancedPage !== 'voiceEnhancement' && voiceSettingsOpen) setVoiceSettingsOpen(false);
    if (
      advancedPage &&
      !visibleAdvancedPages(platformCaps?.platform, os, referencesSupported).some(
        (page) => page.id === advancedPage,
      )
    )
      setAdvancedPage(null);
  }, [advancedPage, voiceSettingsOpen, platformCaps, os, referencesSupported]);

  const closeSettings = () => {
    void beforeLeave(() => {
      channelCloseRef.current?.();
      onClose();
    });
  };
  const changeQuery = (next: string) => {
    focusHeading.current = false;
    if (!channelCloseRef.current && (section !== 'services' || searching)) {
      setQuery(next);
      return;
    }
    // The latest search text is kept while a previously edited channel flushes.
    pendingQuery.current = next;
    void beforeLeave(() => {
      channelCloseRef.current?.();
      setQuery(pendingQuery.current);
    });
  };
  const openAdvancedPage = (page: AdvancedPageId) => {
    returnEntry.current = null;
    focusHeading.current = true;
    setAdvancedPage(page);
  };
  const backToAdvanced = () => {
    focusHeading.current = false;
    if (advancedPage === 'voiceEnhancement' && voiceSettingsOpen) {
      focusHeading.current = true;
      setVoiceSettingsOpen(false);
      return;
    }
    void beforeLeave(() => {
      returnEntry.current = advancedPage;
      setAdvancedPage(null);
    });
  };
  const onGeneralPageChange = (page: GeneralPageId | 'root') => {
    if (page === 'root') {
      focusHeading.current = false;
      returnEntry.current = activeGeneralPage?.id ?? null;
    } else {
      returnEntry.current = null;
      focusHeading.current = true;
    }
    setGeneralPage(page);
  };
  const onAboutPageChange = (page: AboutPageId | 'root') => {
    if (page === 'root') {
      focusHeading.current = false;
      returnEntry.current = activeAboutPage?.id ?? null;
    } else {
      returnEntry.current = null;
      focusHeading.current = true;
    }
    setAboutPage(page);
  };
  const focusReturnedEntry = () => {
    if (focusHeading.current) {
      // The heading belongs to the incoming surface and cannot receive focus while inert.
      const heading = surfaceRef.current?.querySelector<HTMLElement>(
        '[data-transition-phase="settled"] h2',
      );
      if (heading && !heading.closest('[inert]')) {
        heading.focus({ preventScroll: true });
        if (document.activeElement === heading) focusHeading.current = false;
      }
      return;
    }
    const id = returnEntry.current;
    if (!id) return;
    const attribute =
      section === 'general'
        ? 'data-ol-general-entry'
        : section === 'about'
          ? 'data-ol-about-entry'
          : 'data-ol-advanced-entry';
    const entry = scrollRef.current?.querySelector<HTMLElement>(`[${attribute}="${id}"]`);
    if (entry && !entry.closest('[inert]')) {
      entry.focus();
      if (document.activeElement === entry) returnEntry.current = null;
    }
  };
  const selectSection = (
    next: SettingsSectionId,
    fromSearch = false,
    serviceView?: ServiceViewId,
  ) => {
    void beforeLeave(() => {
      channelCloseRef.current?.();
      setSection(next);
      setRequestedServiceView(next === 'services' ? serviceView : undefined);
      setAdvancedPage(null);
      setGeneralPage('root');
      setAboutPage('root');
      returnEntry.current = null;
      focusHeading.current = fromSearch;
      setQuery('');
    });
  };
  const openSearchResult = (target: SearchableSettingsTarget) => {
    void beforeLeave(() => {
      channelCloseRef.current?.();
      setSection(target.section);
      setRequestedServiceView(target.section === 'services' ? target.serviceView : undefined);
      setGeneralPage(target.section === 'general' ? (target.generalPage ?? 'root') : 'root');
      setAdvancedPage(target.section === 'advanced' ? (target.advancedPage ?? null) : null);
      setAboutPage(target.section === 'about' ? (target.aboutPage ?? 'root') : 'root');
      returnEntry.current = null;
      focusHeading.current = true;
      setQuery('');
    });
  };
  const jumpToAsr = () => {
    setAsrNavigation((value) => value + 1);
    setQuery('');
    setAdvancedPage(null);
    setGeneralPage('root');
    setAboutPage('root');
    returnEntry.current = null;
    focusHeading.current = false;
    setSection('services');
  };
  const onEscape = () => {
    if (query) {
      focusHeading.current = false;
      setQuery('');
      searchRef.current?.focus();
    } else if (activeAdvancedPage) backToAdvanced();
    else if (activeGeneralPage) onGeneralPageChange('root');
    else if (activeAboutPage) onAboutPageChange('root');
    else closeSettings();
  };

  return {
    advancedPage,
    advancedPages,
    activeAdvancedPage,
    activeGeneralPage,
    activeAboutPage,
    onGeneralPageChange,
    onAboutPageChange,
    focusReturnedEntry,
    asrNavigation,
    backToAdvanced,
    closeSettings,
    closeRef,
    contentDescription,
    contentTitle,
    destination: `${section}:${activeAdvancedPage?.id ?? activeGeneralPage?.id ?? activeAboutPage?.id ?? ''}`,
    jumpToAsr,
    onEscape,
    openAdvancedPage,
    openLocalModels: () => selectSection('services', false, 'models'),
    openSearchResult,
    platformCaps,
    query,
    requestedServiceView,
    results,
    searchRef,
    searching,
    section,
    sections,
    selectSection,
    setQuery,
    changeQuery,
    showingVoiceSettings,
    scrollRef,
    surfaceRef,
    voiceSettingsOpen,
    setVoiceSettingsOpen: (open: boolean) => {
      focusHeading.current = true;
      setVoiceSettingsOpen(open);
    },
  };
}
