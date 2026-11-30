import { lazy, Suspense } from 'react';
import { HotkeySettingsProvider } from '../data/preferences';
import { useReducedMotion } from '../lib/motion';
import { DESKTOP_GUIDE_TUTORIAL } from '../features/onboarding/tutorialManifest';
import { deferPostGuidePrompts } from '../lib/desktopOnboarding';
import { isTauriHost, type OS } from '../runtime/environment';
import { CoreStartupScreen } from './CoreStartupScreen';
import { MainWindowFirstFrame } from './MainWindowFirstFrame';
import { useAndroidPanels } from './useAndroidPanels';
import { useMainStartup } from './startup';
import { useMainWindowHotkeys } from './windowHotkeys';
import { Shell, VoiceEditPanel } from './destinations';
import './main-window.css';

const AutoUpdateGate = lazy(() =>
  import('../features/updates/AutoUpdateGate').then((module) => ({
    default: module.AutoUpdateGate,
  })),
);
const TutorialPlayer = lazy(() =>
  import('../features/onboarding/TutorialPlayer').then((module) => ({
    default: module.TutorialPlayer,
  })),
);
const Onboarding = lazy(() =>
  import('../features/onboarding/Onboarding').then((module) => ({ default: module.Onboarding })),
);

export function MainWindow({ os, previewOnboarding }: { os: OS; previewOnboarding: boolean }) {
  const { gate, caps, error, onboardingHandoff, tutorialOnly, completeOnboarding } = useMainStartup(
    os,
    previewOnboarding,
    useReducedMotion(),
  );
  const { panel, close, didClose } = useAndroidPanels(caps?.platform === 'android');
  useMainWindowHotkeys(os);
  if (gate === 'checking' || gate === 'failed') {
    return (
      <>
        <CoreStartupScreen error={error} />
        {gate === 'failed' && <MainWindowFirstFrame os={os} />}
      </>
    );
  }

  return (
    <HotkeySettingsProvider>
      <Suspense fallback={<CoreStartupScreen />}>
        <MainWindowFirstFrame os={os} />
        {panel.kind === 'voice-edit' ? (
          <div key={panel.epoch} className="ol-embedded-panel">
            <VoiceEditPanel
              embedded
              closeError={panel.error}
              onRequestClose={() => didClose(panel)}
              onRequestDismiss={() => close(panel)}
            />
          </div>
        ) : (
          <div style={{ width: '100%', height: '100%', minWidth: 0, position: 'relative' }}>
            {gate === 'ready' && (
              <div
                className={os === 'mac' && isTauriHost() ? 'ol-main-presented' : 'ol-main-arrival'}
              >
                <Shell os={os} />
              </div>
            )}
            {(gate === 'onboarding' || onboardingHandoff) && (
              <div
                className="ol-onboarding-layer"
                data-leaving={onboardingHandoff || undefined}
                aria-hidden={onboardingHandoff || undefined}
                ref={(element) => {
                  if (element) element.inert = onboardingHandoff;
                }}
              >
                {tutorialOnly ? (
                  <TutorialPlayer
                    tutorial={DESKTOP_GUIDE_TUTORIAL}
                    onComplete={async () => {
                      deferPostGuidePrompts();
                      await completeOnboarding();
                    }}
                  />
                ) : (
                  <Onboarding onComplete={completeOnboarding} />
                )}
              </div>
            )}
          </div>
        )}
      </Suspense>
      {gate === 'ready' && caps?.supportsAutoUpdate === true && (
        <Suspense fallback={null}>
          <AutoUpdateGate />
        </Suspense>
      )}
    </HotkeySettingsProvider>
  );
}
