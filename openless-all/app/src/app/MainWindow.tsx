import { lazy, Suspense } from 'react';
import { HotkeySettingsProvider } from '../data/preferences';
import { CoreStartupScreen } from './CoreStartupScreen';
import { useAndroidPanels } from './useAndroidPanels';
import { useMainStartup } from './startup';
import { Shell, VoiceEditPanel } from './destinations';
import './main-window.css';

const AutoUpdateGate = lazy(() =>
  import('../features/updates/AutoUpdateGate').then((module) => ({
    default: module.AutoUpdateGate,
  })),
);
const Onboarding = lazy(() =>
  import('../features/onboarding/Onboarding').then((module) => ({ default: module.Onboarding })),
);

export function MainWindow() {
  const { gate, caps, error, completeOnboarding } = useMainStartup();
  const { panel, close, didClose } = useAndroidPanels(caps?.platform === 'android');
  if (gate === 'checking' || gate === 'failed') return <CoreStartupScreen error={error} />;

  return (
    <HotkeySettingsProvider>
      <Suspense fallback={<CoreStartupScreen />}>
        {panel.kind === 'voice-edit' ? (
          <div key={panel.epoch} className="ol-embedded-panel">
            <VoiceEditPanel
              embedded
              closeError={panel.error}
              onRequestClose={() => didClose(panel)}
              onRequestDismiss={() => close(panel)}
            />
          </div>
        ) : gate === 'onboarding' ? (
          <div className="ol-onboarding-layer">
            <Onboarding onComplete={completeOnboarding} />
          </div>
        ) : (
          <div className="ol-main-arrival">
            <Shell />
          </div>
        )}
      </Suspense>
      {gate === 'ready' && caps?.supportsAutoUpdate && (
        <Suspense fallback={null}>
          <AutoUpdateGate />
        </Suspense>
      )}
    </HotkeySettingsProvider>
  );
}
