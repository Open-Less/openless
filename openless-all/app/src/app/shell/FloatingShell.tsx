import { Suspense, useEffect, useRef, useState, type CSSProperties } from 'react';
import { afterPaint } from '../../lib/startupMetrics';
import { useTranslation } from 'react-i18next';
import { Icon } from '../../components/Icon';
import './shell-navigation.css';
import { getRuntimeOS, type OS } from '../../runtime/environment';
import { SettingsModal, type SettingsSectionId } from '../../features/settings/shell/SettingsModal';
import type { ServiceViewId } from '../../features/settings/shell/navigation';
import { CloudSyncSetupPrompt } from '../../features/cloud-sync/CloudSyncSetupPrompt';
import { useExitMount } from '../../lib/useExitMount';
import { SETTINGS_EXIT_MS } from '../../lib/motion';
import { Modal } from '../../ui/overlays/Modal';
import { TransitionViewport } from '../../ui/layout/TransitionViewport';
import { getCredentials } from '../../api/providers';
import {
  PROVIDER_SETUP_PROMPT_DEFERRED_KEY,
  shouldShowProviderSetupPrompt,
} from '../../lib/providerSetup';
import { MobileMoreSheet } from './MobileMoreSheet';
import { MobileStyleSheet } from './MobileStyleSheet';
import { applyStackedLayoutFromPrefs } from '../../lib/stackedLayout';
import { applyConservativeLayout } from '../../lib/conservativeLayout';
import { useConservativeLayout } from '../../lib/useMobileLayout';
import { useHotkeySettings } from '../../data/preferences';
import {
  MOBILE_BOTTOM_TABS,
  MORE_TABS,
  STYLE_TABS,
  subItemLabelKey,
  useAppState,
  type AppTab,
} from './navigation';
import { getPage, Overview } from './pages';
import { Button } from '../../ui/controls/Button';
import { HeadingText } from '../../ui/layout/HeadingText';

interface FloatingShellProps {
  os?: OS;
  initialTab?: AppTab;
  initialSettings?: boolean;
}

export function FloatingShell({
  os: osProp,
  initialTab = 'overview',
  initialSettings = false,
}: FloatingShellProps) {
  const os = osProp ?? getRuntimeOS();
  const { t } = useTranslation();
  const conservative = useConservativeLayout();
  const { prefs } = useHotkeySettings();
  const { currentTab, setCurrentTab, settingsOpen, setSettingsOpen } = useAppState(
    initialTab,
    initialSettings,
  );
  const [settingsInitialSection, setSettingsInitialSection] = useState<
    SettingsSectionId | undefined
  >();
  const [settingsInitialServiceView, setSettingsInitialServiceView] = useState<ServiceViewId>();
  const [providerPromptOpen, setProviderPromptOpen] = useState(false);
  const settingsMount = useExitMount(settingsOpen, SETTINGS_EXIT_MS);
  const providerPromptMount = useExitMount(providerPromptOpen);
  const [moreOpen, setMoreOpen] = useState(false);
  const [styleOpen, setStyleOpen] = useState(false);
  const pageRef = useRef<HTMLDivElement>(null);
  const displayTab = currentTab;

  useEffect(() => {
    if (prefs) return afterPaint('interactive');
  }, [!!prefs]);

  useEffect(() => {
    applyStackedLayoutFromPrefs(prefs?.stackedRowLayout);
    applyConservativeLayout(prefs?.conservativeLayout === true);
  }, [prefs?.stackedRowLayout, prefs?.conservativeLayout]);

  const Page = getPage(displayTab);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const credentials = await getCredentials();
        const promptDeferredValue = window.sessionStorage.getItem(
          PROVIDER_SETUP_PROMPT_DEFERRED_KEY,
        );
        if (!cancelled && shouldShowProviderSetupPrompt(credentials, promptDeferredValue)) {
          setProviderPromptOpen(true);
        }
      } catch (error) {
        console.warn('[startup] credential status unavailable', error);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const rememberProviderPrompt = () => {
    window.sessionStorage.setItem(PROVIDER_SETUP_PROMPT_DEFERRED_KEY, '1');
    setProviderPromptOpen(false);
  };

  const openSettings = (section?: SettingsSectionId, serviceView?: ServiceViewId) => {
    setSettingsInitialSection(section);
    setSettingsInitialServiceView(serviceView);
    setSettingsOpen(true);
    setMoreOpen(false);
    setStyleOpen(false);
  };

  const openProviderSettings = () => {
    rememberProviderPrompt();
    openSettings('services');
  };

  const mobileTitle = settingsOpen ? t('shell.footer.settings') : t(subItemLabelKey(currentTab));
  const moreTabActive = MORE_TABS.some((tab) => tab.id === currentTab);
  const styleTabActive = STYLE_TABS.some((tab) => tab.id === currentTab);

  return (
    <div
      style={{
        flex: 1,
        position: 'relative',
        display: 'flex',
        flexDirection: 'column',
        minHeight: 0,
        paddingTop: 0,
        background: 'var(--ol-app-shell-bg)',
      }}
    >
      <div style={{ display: 'contents' }}>
        <MobileTopBar
          title={mobileTitle}
          onOpenSettings={() => openSettings()}
          settingsActive={settingsOpen}
        />
      </div>
      <div
        data-ol-settings-open={settingsOpen ? 'true' : undefined}
        className="ol-app-shell-bg ol-shell-depth"
        style={{
          flex: 1,
          minHeight: 0,
          display: 'flex',
          overflow: 'hidden',
          position: 'relative',
          zIndex: 1,
        }}
      >
        <div style={{ flex: 1, minWidth: 0, padding: 0, display: 'flex' }}>
          <main
            className="ol-console-main"
            style={{
              flex: 1,
              minWidth: 0,
              overflow: 'hidden',
              background: 'var(--ol-surface)',
              borderRadius: 0,
              border: 'none',
              boxShadow: 'none',
              display: 'flex',
              flexDirection: 'column',
            }}
          >
            {/* Padding and overflow live on the transitioning page wrapper:
                  - naturally-sized pages (Overview / Vocab / Style): the wrapper scrolls
                    when the page content overflows
                  - height:100% pages (History's two columns): 100% resolves against the
                    wrapper's fixed height so each column's own overflow:auto can scroll */}
            <TransitionViewport
              mode="page"
              scrollRef={pageRef}
              contentKey={displayTab}
              page={displayTab}
              className={
                displayTab === 'overview' ? 'ol-thinscroll' : 'ol-thinscroll ol-scroll-fade'
              }
              style={{
                flex: 1,
                minHeight: 0,
                overflow: 'auto',
                boxSizing: 'border-box',
                padding:
                  '16px var(--ol-grid-margin-compact) calc(16px + env(safe-area-inset-bottom, 0px) + 56px)',
                position: 'relative',
                display: 'flex',
                flexDirection: 'column',
              }}
            >
              {displayTab === 'overview' ? (
                <Overview
                  onOpenHistory={() => setCurrentTab('history')}
                  onOpenSettings={openSettings}
                />
              ) : (
                <div
                  className={conservative ? 'ol-conservative-scope' : undefined}
                  style={{
                    display: 'flex',
                    flexDirection: 'column',
                    flex: 1,
                    minHeight: 0,
                  }}
                >
                  <Page />
                </div>
              )}
            </TransitionViewport>
          </main>
        </div>
      </div>

      {!settingsOpen && (
        <MobileBottomNav
          currentTab={currentTab}
          moreOpen={moreOpen}
          moreTabActive={moreTabActive}
          styleOpen={styleOpen}
          styleTabActive={styleTabActive}
          settingsOpen={settingsOpen}
          onSelectTab={(id) => {
            setMoreOpen(false);
            setStyleOpen(false);
            setCurrentTab(id);
          }}
          onOpenStyle={() => {
            setMoreOpen(false);
            setStyleOpen(true);
          }}
          onOpenMore={() => {
            setStyleOpen(false);
            setMoreOpen(true);
          }}
        />
      )}
      <MobileStyleSheet
        open={styleOpen}
        currentTab={currentTab}
        onClose={() => setStyleOpen(false)}
        onSelectTab={(id) => {
          setStyleOpen(false);
          setCurrentTab(id);
        }}
      />
      <MobileMoreSheet
        open={moreOpen}
        currentTab={currentTab}
        onClose={() => setMoreOpen(false)}
        onSelectTab={setCurrentTab}
        onOpenSettings={() => openSettings()}
      />

      {settingsMount.mounted && (
        <Suspense fallback={<div className="ol-settings-placeholder" aria-hidden="true" />}>
          <SettingsModal
            key={`${settingsInitialSection ?? 'default'}:${settingsInitialServiceView ?? 'default'}`}
            os={os}
            closing={settingsMount.closing}
            initialSettingsSection={settingsInitialSection}
            initialServiceView={settingsInitialServiceView}
            onClose={() => setSettingsOpen(false)}
          />
        </Suspense>
      )}

      {providerPromptMount.mounted ? (
        <ProviderSetupPrompt
          closing={providerPromptMount.closing}
          onLater={rememberProviderPrompt}
          onOpenSettings={openProviderSettings}
          onRestore={() => {
            rememberProviderPrompt();
            openSettings('cloudServices');
          }}
        />
      ) : null}
      <CloudSyncSetupPrompt
        blocked={settingsMount.mounted || providerPromptMount.mounted}
        onSetup={() => openSettings('cloudServices')}
      />
    </div>
  );
}

function MobileTopBar({
  title,
  onOpenSettings,
  settingsActive,
}: {
  title: string;
  onOpenSettings: () => void;
  settingsActive: boolean;
}) {
  const { t } = useTranslation();
  return (
    <header
      style={{
        flexShrink: 0,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        gap: 12,
        padding: 'calc(10px + env(safe-area-inset-top, 0px)) 14px 10px',
        borderBottom: '0.5px solid var(--ol-line-soft)',
        background: 'var(--ol-surface)',
        zIndex: 2,
      }}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: 8, minWidth: 0 }}>
        <img
          src="AppIcon.png"
          alt=""
          style={{ width: 22, height: 22, borderRadius: 5, flexShrink: 0 }}
        />
        <span
          style={{
            minWidth: 0,
            fontSize: 16,
            fontWeight: 'var(--ol-font-weight-semibold)',
            letterSpacing: '-0.02em',
            color: 'var(--ol-ink)',
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
          }}
        >
          {title}
        </span>
      </div>
      <button
        type="button"
        onClick={onOpenSettings}
        aria-label={t('shell.footer.settings')}
        className={settingsActive ? 'ol-nav-btn ol-nav-btn-active' : 'ol-nav-btn'}
        style={{
          width: 36,
          height: 36,
          flexShrink: 0,
          border: 0,
          borderRadius: 10,
          background: settingsActive ? 'var(--ol-surface-2)' : 'transparent',
          display: 'inline-flex',
          alignItems: 'center',
          justifyContent: 'center',
          cursor: 'default',
        }}
      >
        <Icon name="settings" size={18} />
      </button>
    </header>
  );
}

function MobileBottomNav({
  currentTab,
  moreOpen,
  moreTabActive,
  styleOpen,
  styleTabActive,
  settingsOpen,
  onSelectTab,
  onOpenStyle,
  onOpenMore,
}: {
  currentTab: AppTab;
  moreOpen: boolean;
  moreTabActive: boolean;
  styleOpen: boolean;
  styleTabActive: boolean;
  settingsOpen: boolean;
  onSelectTab: (tab: AppTab) => void;
  onOpenStyle: () => void;
  onOpenMore: () => void;
}) {
  const { t } = useTranslation();
  const moreActive = moreOpen || moreTabActive;
  const styleActive = !settingsOpen && (styleOpen || styleTabActive);

  return (
    <nav
      className="ol-mobile-bottom-nav"
      style={{
        position: 'absolute',
        left: 0,
        right: 0,
        bottom: 0,
        zIndex: 55,
        display: 'flex',
        alignItems: 'stretch',
        justifyContent: 'space-around',
        gap: 4,
        padding: '6px 8px calc(6px + env(safe-area-inset-bottom, 0px))',
        borderTop: '0.5px solid var(--ol-line-soft)',
        background: 'var(--ol-surface)',
      }}
    >
      {MOBILE_BOTTOM_TABS.map((tab) => {
        const active = !settingsOpen && currentTab === tab.id;
        return (
          <button
            key={tab.id}
            type="button"
            onClick={() => onSelectTab(tab.id)}
            className={active ? 'ol-nav-btn ol-nav-btn-active' : 'ol-nav-btn'}
            style={mobileNavBtnStyle}
          >
            <Icon name={tab.icon} size={18} />
            <span
              style={{
                fontSize: 10.5,
                fontWeight: active
                  ? 'var(--ol-font-weight-semibold)'
                  : 'var(--ol-font-weight-medium)',
              }}
            >
              {t(`nav.${tab.id}`)}
            </span>
          </button>
        );
      })}
      <button
        type="button"
        onClick={onOpenStyle}
        className={styleActive ? 'ol-nav-btn ol-nav-btn-active' : 'ol-nav-btn'}
        style={mobileNavBtnStyle}
      >
        <Icon name="style" size={18} />
        <span
          style={{
            fontSize: 10.5,
            fontWeight: styleActive
              ? 'var(--ol-font-weight-semibold)'
              : 'var(--ol-font-weight-medium)',
          }}
        >
          {t('nav.group.style')}
        </span>
      </button>
      <button
        type="button"
        onClick={onOpenMore}
        className={moreActive ? 'ol-nav-btn ol-nav-btn-active' : 'ol-nav-btn'}
        style={mobileNavBtnStyle}
      >
        <Icon name="more" size={18} />
        <span
          style={{
            fontSize: 10.5,
            fontWeight: moreActive
              ? 'var(--ol-font-weight-semibold)'
              : 'var(--ol-font-weight-medium)',
          }}
        >
          {t('nav.more')}
        </span>
      </button>
    </nav>
  );
}

const mobileNavBtnStyle: CSSProperties = {
  flex: 1,
  minWidth: 0,
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  justifyContent: 'center',
  gap: 4,
  padding: '6px 4px',
  border: 0,
  borderRadius: 10,
  background: 'transparent',
  fontFamily: 'inherit',
  cursor: 'default',
};

function ProviderSetupPrompt({
  closing = false,
  onLater,
  onOpenSettings,
  onRestore,
}: {
  closing?: boolean;
  onLater: () => void;
  onOpenSettings: () => void;
  onRestore: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Modal
      onClose={onLater}
      closing={closing}
      zIndex={70}
      width="360px"
      motionVariant="pop"
      style={{ padding: 20 }}
    >
      <div style={{ display: 'flex', alignItems: 'center', gap: 12, marginBottom: 12 }}>
        <div
          style={{
            width: 34,
            height: 34,
            borderRadius: 8,
            background: 'rgba(37,99,235,0.10)',
            color: 'var(--ol-blue)',
            display: 'inline-flex',
            alignItems: 'center',
            justifyContent: 'center',
            flexShrink: 0,
          }}
        >
          <Icon name="settings" size={17} />
        </div>
        <div
          className="ol-modal-title"
          style={{
            fontSize: 14,
            fontWeight: 'var(--ol-font-weight-semibold)',
            color: 'var(--ol-ink)',
          }}
        >
          <HeadingText>{t('shell.providerPrompt.title')}</HeadingText>
        </div>
      </div>
      <div className="ol-text-description" style={{ fontSize: 12.5, color: 'var(--ol-ink-3)', lineHeight: 1.55 }}>
        {t('shell.providerPrompt.body')}
      </div>
      <Button
        variant="secondary"
        size="sm"
        className="ol-tool-button"
        onClick={onRestore}
        style={{ marginTop: 16, width: '100%' }}
      >
        {t('cloudSync.restore')}
      </Button>
      <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 18 }}>
        <Button variant="secondary" size="sm" onClick={onLater}>
          {t('shell.providerPrompt.later')}
        </Button>
        <Button variant="primary" size="sm" onClick={onOpenSettings}>
          {t('shell.providerPrompt.openSettings')}
        </Button>
      </div>
    </Modal>
  );
}
