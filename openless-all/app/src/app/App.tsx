import { lazy, Suspense, useEffect, useState } from 'react';
import { TooltipProvider } from '../ui/overlays/Tooltip';
import { installEncryptedSyncUiBridge } from '../lib/encryptedSyncUiBridge';
import { markStartup } from '../lib/startupMetrics';
import { getRuntimeEnvironment } from '../runtime/environment';
import { requireBackendReady } from '../runtime/transport';
import { AppViewport } from '../ui/layout/AppViewport';
import { InteractionProvider } from '../ui/overlays/InteractionProvider';
import { CoreStartupScreen } from './CoreStartupScreen';

const MainWindow = lazy(() =>
  import('./MainWindow').then(({ MainWindow }) => ({ default: MainWindow })),
);
const GlobalDownloadProgress = lazy(() =>
  import('../features/downloads/GlobalDownloadProgress').then(({ GlobalDownloadProgress }) => ({
    default: GlobalDownloadProgress,
  })),
);

export function App({ languageError }: { languageError?: string }) {
  const { host } = getRuntimeEnvironment();
  const [ready, setReady] = useState(host === 'preview');
  const [failure, setFailure] = useState(languageError);

  useEffect(() => {
    if (host === 'preview' || languageError) return;
    let active = true;
    void requireBackendReady()
      .then(() => {
        if (!active) return;
        markStartup('backend');
        setReady(true);
        if (host === 'tauri') {
          void installEncryptedSyncUiBridge()
            .then(() => markStartup('sync'))
            .catch(() => {});
        }
      })
      .catch((error: unknown) => {
        if (active) setFailure(error instanceof Error ? error.message : String(error));
      });
    return () => {
      active = false;
    };
  }, [host, languageError]);

  return (
    <AppViewport scale>
      <InteractionProvider
        notificationAside={
          ready && !failure ? (
            <Suspense fallback={null}>
              <GlobalDownloadProgress />
            </Suspense>
          ) : null
        }
      >
        <TooltipProvider>
          <Suspense fallback={<CoreStartupScreen />}>
            {ready && !failure ? <MainWindow /> : <CoreStartupScreen error={failure} />}
          </Suspense>
        </TooltipProvider>
      </InteractionProvider>
    </AppViewport>
  );
}
