import { useEffect, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { PlatformCapabilities } from '../../api/contracts';
import { getPlatformCapabilities } from '../../runtime/platform';
import { DesktopOnboarding } from './DesktopOnboarding';
import { Button } from '../../ui/controls/Button';

interface OnboardingProps {
  onComplete: () => void | Promise<void>;
}

export function Onboarding({ onComplete }: OnboardingProps) {
  const { t } = useTranslation();
  const [platformCaps, setPlatformCaps] = useState<PlatformCapabilities | null>(null);

  const [readError, setReadError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let active = true;
    void getPlatformCapabilities().then(
      (capabilities) => {
        if (active) setPlatformCaps(capabilities);
      },
      () => {
        if (active) setReadError(true);
      },
    );
    return () => {
      active = false;
    };
  }, [attempt]);

  if (!platformCaps) {
    return readError ? (
      <OnboardingSurface>
        <p role="alert">{t('desktopGuide.saveError')}</p>
        <Button
          variant="secondary"
          onClick={() => {
            setReadError(false);
            setAttempt((value) => value + 1);
          }}
        >
          {t('common.refresh')}
        </Button>
      </OnboardingSurface>
    ) : (
      <OnboardingLoading label={t('common.loading')} />
    );
  }

  return <DesktopOnboarding onComplete={onComplete} />;
}

function OnboardingLoading({ label }: { label: string }) {
  return (
    <div
      style={{
        flex: 1,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        fontFamily: 'var(--ol-font-sans)',
        color: 'var(--ol-ink-3)',
        fontSize: 13,
      }}
    >
      {label}
    </div>
  );
}

function OnboardingSurface({ children }: { children: ReactNode }) {
  return (
    <div
      style={{
        flex: 1,
        height: '100%',
        minHeight: 0,
        overflow: 'auto',
        display: 'flex',
        alignItems: 'flex-start',
        justifyContent: 'center',
        padding:
          'calc(18px + env(safe-area-inset-top, 0px)) 16px calc(18px + env(safe-area-inset-bottom, 0px))',
        boxSizing: 'border-box',
        fontFamily: 'var(--ol-font-sans)',
      }}
    >
      {children}
    </div>
  );
}
