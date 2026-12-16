import { useEffect, useState } from 'react';
import { checkMicrophonePermission } from '../api/permissions';
import { withStartupDeadline } from '../lib/startupProbe';
import { isTauriHost, isPreviewHost } from '../runtime/environment';
import { getPlatformCapabilities, type PlatformCapabilities } from '../runtime/platform';

export const ANDROID_COMPLETION_KEY = 'openless.androidSetupWizardComplete';
export const REOPEN_ONBOARDING_EVENT = 'openless:reopen-onboarding';

type StartupGate = 'checking' | 'onboarding' | 'ready' | 'failed';

export function useMainStartup() {
  const [gate, setGate] = useState<StartupGate>(() =>
    isTauriHost()
      ? 'checking'
      : isPreviewHost() && new URLSearchParams(location.search).has('onboarding')
        ? 'onboarding'
        : 'ready',
  );
  const [caps, setCaps] = useState<PlatformCapabilities | null>(null);
  const [error, setError] = useState<string>();

  useEffect(() => {
    if (!isTauriHost()) return;
    const probe = new AbortController();
    const { signal } = probe;
    const start = async () => {
      const next = await getPlatformCapabilities();
      if (signal.aborted) return;
      setCaps(next);
      if (localStorage.getItem(ANDROID_COMPLETION_KEY) !== '1') {
        setGate('onboarding');
        return;
      }
      const permission = await withStartupDeadline(checkMicrophonePermission(), signal).catch(
        () => 'unknown',
      );
      if (!signal.aborted)
        setGate(permission === 'denied' || permission === 'restricted' ? 'onboarding' : 'ready');
    };
    void start().catch((reason: unknown) => {
      if (signal.aborted) return;
      setError(reason instanceof Error ? reason.message : String(reason));
      setGate('failed');
    });
    const reopen = () => {
      probe.abort();
      localStorage.removeItem(ANDROID_COMPLETION_KEY);
      setGate('onboarding');
    };
    window.addEventListener(REOPEN_ONBOARDING_EVENT, reopen);
    return () => {
      probe.abort();
      window.removeEventListener(REOPEN_ONBOARDING_EVENT, reopen);
    };
  }, []);
  const completeOnboarding = () => {
    if (isTauriHost()) localStorage.setItem(ANDROID_COMPLETION_KEY, '1');
    setGate('ready');
  };
  return { gate, caps, error, completeOnboarding };
}
