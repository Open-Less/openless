import { useEffect } from 'react';
import { TextField } from '../../ui/controls/TextField';
import { Segmented } from '../../ui/controls/Segmented';
import { Button } from '../../ui/controls/Button';
import { HeadingText } from '../../ui/layout/HeadingText';
import {
  ArrowRight,
  Check,
  ChevronLeft,
  Keyboard,
  Mic,
  ShieldCheck,
  Sparkles,
  Volume2,
} from 'lucide-react';
import { getHotkeyUsageHint, setDictationHotkey } from '../../api/hotkeys';
import { isTutorialStep } from '../../api/onboarding';
import { DESKTOP_GUIDE_TUTORIAL } from './tutorialManifest';
import { preloadGuideVideos, releaseGuideVideos } from './guideVideoPool';
import { getCredentials } from '../../api/providers';
import { CloudSyncWelcome } from '../../components/CloudSyncSetupPrompt';
import { ModelSetupDialog } from './ModelSetupDialog';
import { GuideProgressDots, GuideTutorialPoints, GuideTutorialVideo } from './GuideTutorialStep';
import { ShortcutRecorder } from '../../components/ShortcutRecorder';
import { TransitionViewport } from '../../components/ui/TransitionViewport';
import { setLocalePreference } from '../../i18n';
import { InterfaceLanguagePicker } from '../../ui/controls/InterfaceLanguagePicker';
import { ProviderLeaveContext } from '../providers/ProviderForm';
import './desktop-onboarding.css';
import { granted, useDesktopGuide } from './useDesktopGuide';

export function DesktopOnboarding({ onComplete }: { onComplete: () => void | Promise<void> }) {
  const {
    t,
    i18n,
    preview,
    os,
    prefs,
    loading,
    preferencesError,
    refreshPreferences,
    updatePrefs,
    progress,
    name,
    setName,
    setCredentials,
    editing,
    setEditing,
    busy,
    error,
    storageError,
    form,
    stageRef,
    multimodal,
    steps,
    step,
    index,
    currentMode,
    refreshPermissions,
    run,
    advance,
    exploreFirst,
    back,
    title,
    body,
    reply,
    permission,
    isPermission,
    serviceConfigured,
    deferred,
    primaryLabel,
    primaryDisabled,
    primaryAction,
    tutorialLabels,
  } = useDesktopGuide({ onComplete });
  const tutorialPage = (id: string) => DESKTOP_GUIDE_TUTORIAL.pages.find((page) => page.id === id);
  useEffect(() => {
    preloadGuideVideos(DESKTOP_GUIDE_TUTORIAL.pages);
    return () => releaseGuideVideos();
  }, []);
  const tutorial = isTutorialStep(step);
  const split = tutorial || step === 'finish';
  return (
    <ProviderLeaveContext.Provider value={form.register}>
      <div className="ol-guide" data-os={os} data-preview={preview || undefined}>
        <header className="ol-guide-header" data-tauri-drag-region>
          <div className="ol-guide-brand">
            <img src="/AppIcon.png" width="25" height="25" alt="" />
            <span>OpenLess</span>
          </div>
          <Button
            className="ol-guide-text-button"
            variant="text"
            size="sm"
            onClick={() => void exploreFirst()}
            disabled={busy}
          >
            {t('desktopGuide.skipAll')}
          </Button>
        </header>
        <main
          className="ol-guide-center"
          data-layout={split ? 'split' : undefined}
          aria-label={t('onboarding.welcome')}
        >
          <div className="ol-guide-stage" ref={stageRef}>
            <TransitionViewport
              contentKey={step}
              className="ol-guide-reading ol-thinscroll"
              style={{ overflowY: 'auto' }}
              onEntered={() =>
                stageRef.current
                  ?.querySelector<HTMLElement>(
                    '[data-transition-phase="settled"] h1, [data-transition-phase="settled"] h2',
                  )
                  ?.focus({ preventScroll: true })
              }
            >
              {[step].map((id) => {
                const active = id === step;
                return (
                  <section
                    key={id}
                    className="ol-guide-turn"
                    data-guide-step={id}
                    aria-labelledby={`guide-${id}`}
                    data-layout={split ? 'split' : undefined}
                  >
                    <div className="ol-guide-copy">
                      {id === 'welcome' ? (
                        <h1 id={`guide-${id}`} tabIndex={-1}>
                          <HeadingText>{title(id)}</HeadingText>
                        </h1>
                      ) : (
                        <h2 id={`guide-${id}`} tabIndex={-1}>
                          <HeadingText>{title(id)}</HeadingText>
                        </h2>
                      )}
                      {!tutorial && <p className="ol-guide-description">{body(id)}</p>}
                      {!active && (
                        <div className="ol-guide-reply">
                          <span>{reply(id)}</span>
                        </div>
                      )}
                      {active && (
                        <>
                          {id === 'welcome' && (
                            <>
                              <p className="ol-guide-description">
                                {t('desktopGuide.welcomeBody')}
                              </p>
                              <form
                                className="ol-guide-welcome-form"
                                onSubmit={(event) => {
                                  event.preventDefault();
                                  void run(() => advance('done'));
                                }}
                              >
                                <TextField
                                  value={name}
                                  onChange={(event) => setName(event.target.value)}
                                  maxLength={40}
                                  placeholder={t('desktopGuide.name')}
                                  aria-label={t('desktopGuide.name')}
                                  autoComplete="given-name"
                                />
                              </form>
                              {!preview && (
                                <div className="ol-guide-restore">
                                  <CloudSyncWelcome inline />
                                </div>
                              )}
                            </>
                          )}
                          {isPermission && (
                            <>
                              <div className="ol-guide-permission">
                                {id === 'microphone' ? (
                                  <Mic size={22} />
                                ) : (
                                  <ShieldCheck size={22} />
                                )}
                                <span>
                                  {t(`desktopGuide.${granted(permission) ? 'allowed' : 'pending'}`)}
                                </span>
                                {granted(permission) && (
                                  <Check size={18} className="ol-guide-success" />
                                )}
                              </div>
                              <p className="ol-guide-hint">
                                {permission === 'noDevice'
                                  ? t('desktopGuide.unavailable')
                                  : id === 'microphone' && os === 'win' && !granted(permission)
                                    ? t('desktopGuide.windowsMicrophoneHint')
                                    : t(`desktopGuide.${id}Hint`)}
                              </p>
                            </>
                          )}
                          {id === 'mode' && (
                            <Segmented<'traditional' | 'multimodal'>
                              className="ol-guide-choices"
                              optionClassName="ol-guide-choice"
                              label={title(id)}
                              value={currentMode}
                              disabled={busy || loading || !prefs}
                              onChange={(mode) =>
                                void run(() =>
                                  updatePrefs((current) => ({
                                    ...current,
                                    pipelineMode: mode,
                                    multimodalPipelineEnabled: mode === 'multimodal',
                                  })),
                                )
                              }
                              options={(['traditional', 'multimodal'] as const).map((mode) => ({
                                value: mode,
                                label: t(`desktopGuide.${mode}`),
                                description: t(`desktopGuide.${mode}Hint`),
                                icon:
                                  mode === 'traditional' ? (
                                    <Volume2 size={23} />
                                  ) : (
                                    <Sparkles size={23} />
                                  ),
                              }))}
                            />
                          )}
                          {(id === 'recognition' || id === 'polish') && (
                            <>
                              <div className="ol-guide-service-status">
                                <span>
                                  {t(
                                    `desktopGuide.${serviceConfigured ? 'configured' : 'notConfigured'}`,
                                  )}
                                </span>
                                <Button
                                  variant="secondary"
                                  className="ol-guide-secondary"
                                  onClick={() => void run(() => setEditing((value) => !value))}
                                  disabled={busy}
                                >
                                  {t(`desktopGuide.${editing ? 'edit' : 'configure'}`)}
                                </Button>
                              </div>
                            </>
                          )}
                          {id === 'shortcut' && (
                            <>
                              <div className="ol-guide-shortcut">
                                <Keyboard size={24} />
                                {prefs && (
                                  <ShortcutRecorder
                                    value={prefs.dictationHotkey}
                                    sideSpecificModifiers
                                    allowMouseButtons={os === 'win'}
                                    disabled={busy}
                                    onSave={async (binding) => {
                                      await setDictationHotkey(binding);
                                      await refreshPreferences();
                                    }}
                                  />
                                )}
                              </div>
                              <p className="ol-guide-hint">
                                {t(
                                  `desktopGuide.${os === 'win' ? 'windowsShortcutHint' : 'shortcutHint'}`,
                                )}
                              </p>
                              {prefs && (
                                <p className="ol-guide-description">
                                  {getHotkeyUsageHint(
                                    prefs.hotkey,
                                    undefined,
                                    prefs.dictationHotkey,
                                  )}
                                </p>
                              )}
                            </>
                          )}
                          {tutorialPage(id) && (
                            <GuideTutorialPoints page={tutorialPage(id)!} labels={tutorialLabels} />
                          )}
                          {id === 'finish' && deferred.length > 0 && (
                            <p className="ol-guide-hint">{t('desktopGuide.finishPending')}</p>
                          )}
                          {(error || preferencesError) && (
                            <div className="ol-guide-error" role="alert">
                              {error || t('desktopGuide.saveError')}
                              <Button
                                variant="text"
                                size="sm"
                                trailingIcon={null}
                                className="ol-guide-text-button"
                                onClick={() => void run(refreshPreferences)}
                                disabled={busy}
                              >
                                {t('common.retry')}
                              </Button>
                            </div>
                          )}
                          {storageError && (
                            <p className="ol-guide-hint" role="status">
                              {t('desktopGuide.storageError')}
                            </p>
                          )}
                        </>
                      )}
                    </div>
                    {tutorialPage(id) && (
                      <GuideTutorialVideo page={tutorialPage(id)!} label={title(id)} />
                    )}
                    {id === 'finish' && (
                      <div className="ol-guide-summary">
                        {steps
                          .filter(
                            (item) =>
                              !['welcome', 'mode', 'finish'].includes(item) &&
                              !isTutorialStep(item),
                          )
                          .map((item) => (
                            <div key={item}>
                              <span>{title(item)}</span>
                              <span
                                className={
                                  progress.answers[item] === 'done' ? 'ol-guide-success' : ''
                                }
                              >
                                {t(
                                  `desktopGuide.${progress.answers[item] === 'done' ? 'allSet' : 'deferred'}`,
                                )}
                              </span>
                            </div>
                          ))}
                      </div>
                    )}
                  </section>
                );
              })}
            </TransitionViewport>
          </div>
          <div className="ol-guide-interaction">
            <div className="ol-guide-actions">
              <div className="ol-guide-actions-start">
                {index > 0 && (
                  <Button
                    variant="text"
                    size="sm"
                    trailingIcon={null}
                    className="ol-guide-text-button"
                    disabled={busy}
                    onClick={() => void back()}
                  >
                    <ChevronLeft size={14} />
                    {t('desktopGuide.back')}
                  </Button>
                )}
                {split && (
                  <GuideProgressDots
                    steps={[...steps.filter(isTutorialStep), 'finish']}
                    current={step}
                  />
                )}
                {isPermission && !preview && !granted(permission) && (
                  <Button
                    variant="text"
                    size="sm"
                    trailingIcon={null}
                    className="ol-guide-text-button"
                    disabled={busy}
                    onClick={() => void run(refreshPermissions)}
                  >
                    {t('desktopGuide.recheck')}
                  </Button>
                )}
              </div>
              <div className="ol-guide-actions-end">
                <Button
                  variant="primary"
                  trailingIcon={<ArrowRight size={16} aria-hidden="true" />}
                  className="ol-guide-primary"
                  disabled={primaryDisabled}
                  onClick={() => void primaryAction()}
                >
                  {primaryLabel}
                </Button>
              </div>
            </div>
          </div>
        </main>
        <ModelSetupDialog
          open={editing}
          kind={step === 'polish' ? 'llm' : multimodal ? 'omni' : 'asr'}
          onClose={async () => {
            setCredentials(await getCredentials());
            setEditing(false);
          }}
        />
        <footer className="ol-guide-footer">
          <div className="ol-guide-footer-start">
            {!split && step !== 'welcome' && (
              <Button
                variant="text"
                size="sm"
                trailingIcon={null}
                className="ol-guide-text-button"
                disabled={busy}
                onClick={() => void run(() => advance('later'))}
              >
                {t('desktopGuide.later')}
              </Button>
            )}
            {preview && <span>{t('desktopGuide.preview')}</span>}
          </div>
          <div className="ol-guide-language">
            <span aria-hidden="true">Language:</span>
            <InterfaceLanguagePicker
              ariaLabel="Language"
              value={i18n.resolvedLanguage ?? i18n.language}
              onChange={(next) =>
                void run(async () => {
                  await setLocalePreference(next);
                })
              }
              includeSystem={false}
              side="top"
            />
          </div>
        </footer>
      </div>
    </ProviderLeaveContext.Provider>
  );
}
