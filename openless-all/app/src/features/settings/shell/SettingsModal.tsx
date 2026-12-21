import { officialLinks } from '../../../lib/officialLinks';
import { HeadingText } from '../../../ui/layout/HeadingText';
import { TextField } from '../../../ui/controls/TextField';
import { useEffect, useId, useRef, useState, type CSSProperties } from 'react';
import { useTranslation } from 'react-i18next';
import { Icon } from '../../../components/Icon';
import { KubaiLineIcon } from '../../../components/KubaiLineIcon';
import { sherpaEngine } from '../../../api/local-asr';
import type { SherpaEngineStatus } from '../../../lib/sherpaEngine';
import { useInteraction } from '../../../ui/overlays/InteractionProvider';
import { EmptyState } from '../../../ui/feedback/EmptyState';
import { openExternal } from '../../../api/files';
import { useMobileLayout, useConservativeLayout } from '../../../lib/useMobileLayout';
import type { OS } from '../../../runtime/environment';
import {
  AboutTab,
  GeneralTab,
  InputMethodTab,
  ServicesTab,
  CloudServicesTab,
  PrivacyTab,
  AdvancedTab,
  AppearanceTab,
  VoiceEnhancementDepthContext,
} from './tabs';
import type { SettingsSectionId, ServiceViewId } from './navigation';
import { useSettingsNavigation } from './useSettingsNavigation';
import { useSettingsLayer } from './useSettingsLayer';
import { PopupContainer, ViewportPortal } from '../../../ui/layout/AppViewport';
import './settings-workspace.css';
import { ChannelEditorHostContext } from './ChannelEditorHostContext';
import { useHotkeySettings } from '../../../data/preferences';
import {
  useExperimentalAsr,
  ExperimentalAsrGuidance,
} from '../../local-asr/ExperimentalAsrSection';
import { ProviderLeaveContext, useProviderForm } from '../../providers/ProviderForm';
import { TransitionViewport } from '../../../ui/layout/TransitionViewport';
import { Button } from '../../../ui/controls/Button';
import { BackButton } from '../../../ui/controls/BackButton';

export type { SettingsSectionId } from './navigation';

interface SettingsModalProps {
  os: OS;
  onClose: () => void;
  initialSettingsSection?: SettingsSectionId;
  initialServiceView?: ServiceViewId;
  closing?: boolean;
  onPaintedChange?: (ready: boolean) => void;
}

const LINKS = [
  { id: 'helpCenter', icon: 'help', href: 'docs' },
  { id: 'releaseNotes', icon: 'doc', href: 'https://github.com/Open-Less/openless/releases' },
];

export function SettingsModal({
  os,
  onClose,
  initialSettingsSection,
  initialServiceView,
  closing = false,
  onPaintedChange,
}: SettingsModalProps) {
  const { t } = useTranslation();
  const { confirm, notify } = useInteraction();
  const resultDescriptionId = useId();
  const [sherpaStatus, setSherpaStatus] = useState<SherpaEngineStatus | null>(null);
  const [deletingSupportLib, setDeletingSupportLib] = useState(false);
  const providerForm = useProviderForm();
  const mobile = useMobileLayout();
  const conservative = useConservativeLayout();
  const channelCloseRef = useRef<(() => void) | null>(null);
  const [channelContainer, setChannelContainer] = useState<HTMLDivElement | null>(null);
  const [channelBackground, setChannelBackground] = useState<HTMLDivElement | null>(null);
  const { updatePrefs } = useHotkeySettings();
  const nav = useSettingsNavigation({
    os,
    initialSettingsSection,
    initialServiceView,
    channelCloseRef,
    beforeLeave: providerForm.finish,
    onClose,
  });
  const {
    advancedPage,
    advancedPages,
    activeAdvancedPage,
    activeGeneralPage,
    onGeneralPageChange,
    focusReturnedEntry,
    asrNavigation,
    backToAdvanced,
    closeSettings,
    closeRef,
    contentDescription,
    contentTitle,
    destination,
    jumpToAsr,
    openAdvancedPage,
    openLocalModels,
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
    showingVoiceSettings,
    scrollRef,
    surfaceRef,
    voiceSettingsOpen,
    setVoiceSettingsOpen,
  } = nav;
  const experimentalAsr = useExperimentalAsr(false);
  const showingLocalModelsHeader = activeAdvancedPage?.id === 'localModels';

  useEffect(() => {
    if (!showingLocalModelsHeader) return;
    let active = true;
    let stop: (() => void) | undefined;
    void sherpaEngine
      .listen((next) => {
        if (active) setSherpaStatus(next);
      })
      .then((unlisten) => {
        if (active) stop = unlisten;
        else unlisten();
      })
      .catch(() => {});
    void sherpaEngine
      .status()
      .then((status) => {
        if (active) setSherpaStatus(status);
      })
      .catch(() => {});
    return () => {
      active = false;
      stop?.();
    };
  }, [showingLocalModelsHeader]);

  const canDeleteSupportLibrary = showingLocalModelsHeader && sherpaStatus?.phase === 'ready';

  const onDeleteSupportLibrary = async () => {
    if (deletingSupportLib) return;
    await confirm({
      title: t('experimentalAsr.deleteSupportLibrary'),
      description: t('experimentalAsr.deleteSupportLibraryConfirm'),
      confirmLabel: t('common.delete'),
      tone: 'danger',
      icon: 'trash',
      errorMessage: t('common.operationFailed'),
      onConfirm: async () => {
        setDeletingSupportLib(true);
        try {
          const next = await sherpaEngine.remove();
          setSherpaStatus(next);
          notify({ state: 'deleted', message: t('common.deleted') });
        } finally {
          setDeletingSupportLib(false);
        }
      },
    });
  };
  const openExperimentalAsrChannels = async () => {
    const navigated = await providerForm.finish(async () => {
      await updatePrefs((current) => ({ ...current, pipelineMode: 'traditional' }));
      channelCloseRef.current?.();
      jumpToAsr();
    });
    if (!navigated) throw new Error(t('common.operationFailed'));
  };
  const overlayRef = useRef<HTMLDivElement>(null);
  const layer = useSettingsLayer({
    overlayRef,
    surfaceRef,
    closing,
    mobile,
    initialFocus: closeRef,
    onEscape: nav.onEscape,
    onPaintedChange,
  });

  const searchBox = (
    <TextField
      ref={searchRef}
      type="search"
      value={query}
      onChange={(event) => {
        nav.changeQuery(event.target.value);
      }}
      placeholder={t('modal.searchPlaceholder')}
      aria-label={t('modal.searchPlaceholder')}
      className="ol-settings-search-field"
      searchAction={
        query && (
          <Button
            variant="ghost"
            size="sm"
            iconOnly
            aria-label={t('modal.clearSearch')}
            onClick={() => {
              setQuery('');
              searchRef.current?.focus();
            }}
            style={{ flexShrink: 0 }}
          >
            <Icon name="close" size={12} />
          </Button>
        )
      }
    />
  );

  return (
    <ProviderLeaveContext.Provider value={providerForm.register}>
      <ViewportPortal>
        <div
          ref={overlayRef}
          className="ol-settings-workspace"
          style={{
            position: layer.boundary ? 'absolute' : 'fixed',
            inset: 0,
            background: 'var(--ol-surface)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            padding: 0,
            zIndex: layer.priority,
            pointerEvents: closing ? 'none' : undefined,
          }}
        >
          <PopupContainer.Provider value={layer.popupHost}>
            <div
              ref={surfaceRef}
              role="dialog"
              aria-label={t('shell.footer.settings')}
              className="ol-settings-surface"
              data-ol-mobile={'true'}
              onClick={(event) => event.stopPropagation()}
              tabIndex={-1}
              style={{
                width: '100%',
                maxWidth: '100%',
                height: '100%',
                maxHeight: '100%',
                minHeight: 0,
                background: 'var(--ol-settings-content-bg)',
                borderRadius: undefined,
                border: 'none',
                boxShadow: 'none',
                display: 'flex',
                flexDirection: 'column',
                overflow: 'hidden',
              }}
            >
              {/* Desktop no longer has a title bar spanning both columns;
            the sidebar and content each run to the top, with title/auto-save/close
            folded into the right column's top. Mobile keeps the full-width header
            (title + close + full-row search). */}
              {
                <header
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    flexWrap: 'wrap',
                    gap: 12,
                    padding: 'calc(12px + env(safe-area-inset-top, 0px)) 16px 12px',
                    borderBottom: '0.5px solid var(--ol-line-soft)',
                    flexShrink: 0,
                  }}
                >
                  <div
                    style={{
                      flex: 1,
                      order: 0,
                      fontSize: 17,
                      fontWeight: 'var(--ol-font-weight-demibold)',
                    }}
                  >
                    {t('shell.footer.settings')}
                  </div>
                  <Button
                    variant="ghost"
                    size="sm"
                    iconOnly
                    ref={closeRef}
                    onClick={closeSettings}
                    aria-label={t('common.close')}
                    style={{ order: 1 }}
                  >
                    <Icon name="close" size={17} />
                  </Button>
                  <div style={{ order: 2, flex: '1 0 100%', minWidth: 0 }}>{searchBox}</div>
                </header>
              }
              <div
                style={{
                  flex: 1,
                  minHeight: 0,
                  display: 'flex',
                  flexDirection: 'column',
                }}
              >
                <aside
                  className="ol-settings-rail"
                  style={{
                    flexShrink: 0,
                    minHeight: 0,
                    overflow: 'auto',
                    padding: '8px 12px',
                    background: 'var(--ol-settings-rail-bg)',
                    borderRight: undefined,
                    borderBottom: '0.5px solid var(--ol-line-soft)',
                    display: 'flex',
                    flexDirection: 'column',
                    gap: 12,
                  }}
                >
                  <nav
                    aria-label={t('modal.categoriesLabel')}
                    className="ol-thinscroll"
                    style={{
                      display: 'flex',
                      flexDirection: 'row',
                      gap: 4,
                      overflowX: 'auto',
                    }}
                  >
                    {/* States (idle / hover / selected) come from .ol-settings-rail-btn, the
                    same selection language as the main sidebar. */}
                    {sections.map((item) => {
                      const active = !searching && section === item.id;
                      return (
                        <button
                          key={item.id}
                          type="button"
                          aria-current={active ? 'page' : undefined}
                          onClick={() => selectSection(item.id)}
                          className="ol-settings-rail-btn"
                          style={{
                            ...railButtonStyle,
                            padding: '8px 12px',
                          }}
                        >
                          <span className="ol-settings-rail-label">{item.title}</span>
                        </button>
                      );
                    })}
                  </nav>
                </aside>
                <div
                  ref={setChannelContainer}
                  className="ol-settings-content-pane"
                  data-ol-advanced={section === 'advanced' && !searching ? 'true' : undefined}
                  style={{
                    flex: 1,
                    minWidth: 0,
                    minHeight: 0,
                    display: 'flex',
                    flexDirection: 'column',
                    position: 'relative',
                  }}
                >
                  <ChannelEditorHostContext.Provider
                    value={{
                      container: channelContainer,
                      background: channelBackground,
                      registerClose: (close) => {
                        channelCloseRef.current = close;
                      },
                    }}
                  >
                    <div
                      ref={setChannelBackground}
                      style={{
                        display: 'flex',
                        flexDirection: 'column',
                        flex: 1,
                        minHeight: 0,
                        position: 'relative',
                      }}
                    >
                      <TransitionViewport
                        mode="page"
                        header={
                          <>
                            {/* The toolbar title belongs to its page; static auto-save chrome stays pinned outside. */}
                            {(activeAdvancedPage || activeGeneralPage) && (
                              <div
                                className="ol-settings-page-toolbar"
                                style={{
                                  padding: '18px 16px 0',
                                }}
                              >
                                <div className="ol-settings-page-title-group">
                                  {(activeAdvancedPage || activeGeneralPage) && (
                                    <BackButton
                                      className="ol-settings-back"
                                      onClick={
                                        activeAdvancedPage
                                          ? backToAdvanced
                                          : () => onGeneralPageChange('root')
                                      }
                                      label={t('modal.back')}
                                    />
                                  )}
                                  <h2 className="ol-settings-page-title" tabIndex={-1}>
                                    <HeadingText>{contentTitle}</HeadingText>
                                    {activeAdvancedPage &&
                                      'beta' in activeAdvancedPage &&
                                      activeAdvancedPage.beta && (
                                        <span className="ol-beta-tag">Beta</span>
                                      )}
                                  </h2>
                                </div>
                                {canDeleteSupportLibrary ? (
                                  <Button
                                    size="sm"
                                    variant="secondary"
                                    tone="danger"
                                    className="ol-settings-delete-support-btn"
                                    disabled={deletingSupportLib}
                                    onClick={() => void onDeleteSupportLibrary()}
                                  >
                                    <KubaiLineIcon name="trash" size={14} />
                                    <span>{t('experimentalAsr.deleteSupportLibrary')}</span>
                                  </Button>
                                ) : null}
                              </div>
                            )}
                            <div
                              className="ol-settings-page-subtitle-wrap"
                              style={{
                                padding: '16px 16px 12px',
                              }}
                            >
                              {!activeAdvancedPage && !activeGeneralPage && (
                                <h2
                                  className="ol-settings-page-title ol-settings-page-title--compact"
                                  tabIndex={-1}
                                >
                                  <HeadingText>{contentTitle}</HeadingText>
                                </h2>
                              )}
                              {activeAdvancedPage?.id !== 'localModels' &&
                                activeAdvancedPage?.id !== 'dictationReferences' && (
                                  <p
                                    className="ol-settings-page-subtitle"
                                    style={{
                                      margin:
                                        !activeAdvancedPage && !activeGeneralPage ? '7px 0 0' : 0,
                                    }}
                                    aria-live="polite"
                                  >
                                    {contentDescription}
                                  </p>
                                )}
                            </div>
                          </>
                        }
                        scrollRef={scrollRef}
                        onEntered={focusReturnedEntry}
                        contentKey={`${destination}:${showingVoiceSettings ? 'dsp' : 'page'}:${searching ? 'search' : 'content'}`}
                        className={[
                          'ol-thinscroll ol-settings-scroll',
                          conservative ? 'ol-conservative-scope' : '',
                        ].join(' ')}
                        style={{
                          flex: 1,
                          minHeight: 0,
                          overflow: 'auto',
                          padding: '0 16px calc(20px + env(safe-area-inset-bottom, 0px))',
                        }}
                      >
                        <VoiceEnhancementDepthContext.Provider
                          value={{ open: voiceSettingsOpen, setOpen: setVoiceSettingsOpen }}
                        >
                          {searching && (
                            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
                              {results.map((item) => (
                                <button
                                  key={item.key}
                                  type="button"
                                  className="ol-settings-search-result"
                                  aria-label={item.title}
                                  aria-describedby={`${resultDescriptionId}-${item.key}`}
                                  onClick={() => openSearchResult(item)}
                                  style={{
                                    ...navButtonStyle,
                                    border: '0.5px solid var(--ol-line)',
                                    padding: 16,
                                    alignItems: 'flex-start',
                                    background: 'var(--ol-surface)',
                                  }}
                                >
                                  <Icon name={item.icon} size={18} />
                                  <span style={{ flex: 1, minWidth: 0 }}>
                                    <span
                                      style={{
                                        display: 'flex',
                                        alignItems: 'baseline',
                                        flexWrap: 'wrap',
                                        gap: '4px 8px',
                                        marginBottom: 5,
                                      }}
                                    >
                                      <span
                                        className="ol-card-title"
                                        style={{ fontWeight: 'var(--ol-font-weight-semibold)' }}
                                      >
                                        <HeadingText>{item.title}</HeadingText>
                                      </span>
                                      {item.parentTitle && (
                                        <span style={{ fontSize: 11.5, color: 'var(--ol-ink-4)' }}>
                                          {item.parentTitle}
                                        </span>
                                      )}
                                    </span>
                                    <span
                                      id={`${resultDescriptionId}-${item.key}`}
                                      className="ol-text-description"
                                      style={{
                                        fontSize: 12,
                                        color: 'var(--ol-ink-3)',
                                        lineHeight: 1.6,
                                      }}
                                    >
                                      {item.description}
                                    </span>
                                  </span>
                                  <Icon name="chevRight" size={14} />
                                </button>
                              ))}
                              {results.length === 0 && (
                                <EmptyState
                                  size="page"
                                  kind="no-results"
                                  wireframe="no-results"
                                  title={t('emptyStates.noResults.settingsTitle', {
                                    query: query.trim(),
                                  })}
                                  description={t('emptyStates.noResults.settingsDesc')}
                                  primaryAction={{
                                    label: t('emptyStates.clearSearch'),
                                    onClick: () => {
                                      setQuery('');
                                      searchRef.current?.focus();
                                    },
                                  }}
                                />
                              )}
                            </div>
                          )}
                          {/* Category replacement keeps each form's lifecycle separate. */}
                          <div
                            key={section}
                            className="ol-settings-sections"
                            data-section={section}
                            style={{
                              display: searching ? 'none' : 'flex',
                              flexDirection: 'column',
                              gap: 16,
                            }}
                          >
                            {section === 'general' && (
                              <GeneralTab
                                os={os}
                                platform={platformCaps?.platform}
                                onOpenLocalModels={openLocalModels}
                                page={activeGeneralPage?.id ?? 'root'}
                                onPageChange={onGeneralPageChange}
                              />
                            )}
                            {section === 'inputMethod' && <InputMethodTab />}
                            {section === 'appearance' && <AppearanceTab />}
                            {section === 'services' && (
                              <ServicesTab
                                asrNavigation={asrNavigation}
                                initialView={requestedServiceView}
                                beforeLeave={providerForm.finish}
                              />
                            )}
                            {section === 'cloudServices' && <CloudServicesTab />}
                            {section === 'privacy' && <PrivacyTab />}
                            {section === 'advanced' && (
                              <AdvancedTab
                                pages={advancedPages}
                                page={advancedPage}
                                onOpenPage={openAdvancedPage}
                                experimentalAsr={experimentalAsr}
                                onOpenAsr={openExperimentalAsrChannels}
                              />
                            )}
                            {section === 'about' && <AboutTab />}
                          </div>
                          {!searching && <HelpLinks />}
                        </VoiceEnhancementDepthContext.Provider>
                      </TransitionViewport>
                    </div>
                  </ChannelEditorHostContext.Provider>
                </div>
              </div>
            </div>
          </PopupContainer.Provider>
          <div ref={layer.setPopupHost} />
        </div>
      </ViewportPortal>
      <ExperimentalAsrGuidance
        controller={experimentalAsr}
        onOpenAsr={openExperimentalAsrChannels}
      />
    </ProviderLeaveContext.Provider>
  );
}

function HelpLinks() {
  const { t, i18n } = useTranslation();
  const links = officialLinks(i18n.language);
  return (
    <div
      style={{
        display: 'flex',
        flexDirection: 'column',
        gap: 4,
        paddingTop: 16,
        marginTop: 20,
        borderTop: '0.5px solid var(--ol-line-soft)',
      }}
    >
      {LINKS.map((link) => (
        <button
          key={link.id}
          type="button"
          onClick={() => void openExternal(link.href === 'docs' ? links.docs : link.href)}
          className="ol-settings-rail-link"
          style={{ ...railButtonStyle, padding: '8px 10px' }}
        >
          <Icon name={link.icon} size={14} />
          <span style={{ flex: 1 }}>{t(`modal.sections.${link.id}`)}</span>
          <Icon name="external" size={11} />
        </button>
      ))}
    </div>
  );
}
const navButtonStyle: CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  gap: 10,
  padding: '8px 10px',
  border: 0,
  borderRadius: 'var(--ol-control-radius)',
  background: 'transparent',
  color: 'var(--ol-ink-2)',
  font: 'inherit',
  fontSize: 14,
  cursor: 'pointer',
  textAlign: 'left',
};
const railButtonStyle: CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  gap: 10,
  flexShrink: 0,
  border: 0,
  borderRadius: 'var(--ol-control-radius)',
  fontFamily: 'inherit',
  fontSize: 14,
  textAlign: 'left',
};
