import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isPreviewHost, isLinuxHost } from '../../runtime/environment';
import {
  listenMicrophoneLevelChanges,
  startMicrophoneLevelMonitor,
  stopMicrophoneLevelMonitor,
  renewLinuxMicrophoneLevelMonitor,
} from '../../api/input';
import type { MicrophoneDevice } from '../../api/contracts';
import { SelectLite, type SelectOption } from '../../components/ui/SelectLite';
import { useMobileLayout } from '../../lib/useMobileLayout';

interface MicrophoneSelectProps {
  devices: MicrophoneDevice[];
  /** Currently effective device name; '' = system default. */
  selectedName: string;
  onSelect: (name: string) => void;
  onOpen?: () => void;
}

export function MicrophoneSelect({
  devices,
  selectedName,
  onSelect,
  onOpen,
}: MicrophoneSelectProps) {
  const { t } = useTranslation();
  const mobile = useMobileLayout();
  const [open, setOpen] = useState(false);
  const [level, setLevel] = useState(0);
  const monitorQueueRef = useRef<Promise<void>>(Promise.resolve());

  const enqueueMonitorTask = useCallback((task: () => Promise<void>) => {
    const next = monitorQueueRef.current.catch(() => undefined).then(task);
    monitorQueueRef.current = next.catch(() => undefined);
    return next;
  }, []);

  useEffect(() => {
    if (!open) {
      setLevel(0);
      return;
    }
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    let timer: number | undefined;
    let renew: number | undefined;
    const dismiss = () => setOpen(false);
    const visibility = () => {
      if (document.visibilityState === 'hidden') dismiss();
    };
    window.addEventListener('blur', dismiss);
    document.addEventListener('visibilitychange', visibility);

    async function start() {
      await enqueueMonitorTask(async () => {
        try {
          if (cancelled) return;
          if (!isPreviewHost()) {
            const stopListening = await listenMicrophoneLevelChanges((nextLevel) => {
              if (!cancelled) setLevel(Math.max(0, Math.min(1, nextLevel)));
            });
            if (cancelled) {
              stopListening();
              return;
            }
            unlisten = stopListening;
            await startMicrophoneLevelMonitor(selectedName);
            if (!cancelled && isLinuxHost())
              renew = window.setInterval(() => {
                void renewLinuxMicrophoneLevelMonitor()
                  .then((alive) => {
                    if (!alive) dismiss();
                  })
                  .catch(dismiss);
              }, 1000);
            if (cancelled) {
              unlisten?.();
              unlisten = undefined;
              await stopMicrophoneLevelMonitor();
            }
          } else {
            const tick = window.setInterval(() => {
              setLevel(0.25 + Math.random() * 0.55);
            }, 120);
            if (cancelled) {
              window.clearInterval(tick);
              return;
            }
            unlisten = () => window.clearInterval(tick);
          }
        } catch (err) {
          console.warn('[settings] microphone level monitor failed', err);
        }
      });
    }

    timer = window.setTimeout(() => {
      void start();
    }, 140);
    return () => {
      cancelled = true;
      if (renew !== undefined) window.clearInterval(renew);
      window.removeEventListener('blur', dismiss);
      document.removeEventListener('visibilitychange', visibility);
      if (timer !== undefined) window.clearTimeout(timer);
      void enqueueMonitorTask(async () => {
        unlisten?.();
        unlisten = undefined;
        await stopMicrophoneLevelMonitor();
      });
    };
  }, [enqueueMonitorTask, open, selectedName]);

  const options = useMemo<SelectOption[]>(() => {
    const meter = <LevelMeter level={level} />;
    return [
      {
        value: '',
        label: t('settings.recording.microphoneDefault'),
        trailing: selectedName === '' ? meter : undefined,
      },
      ...devices.map((device) => ({
        value: device.name,
        label: device.name,
        trailing: selectedName === device.name ? meter : undefined,
      })),
    ];
  }, [devices, level, selectedName, t]);

  return (
    <SelectLite
      value={selectedName}
      onChange={onSelect}
      options={options}
      ariaLabel={t('settings.recording.microphoneLabel')}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) onOpen?.();
      }}
      style={{ width: mobile ? '100%' : 200, maxWidth: '100%', minWidth: 0 }}
    />
  );
}

function LevelMeter({ level }: { level: number }) {
  const amplified = Math.min(1, Math.max(0, level * 4.5));
  const bars = [0.4, 0.7, 1, 0.7, 0.4];
  return (
    <span
      style={{ display: 'inline-flex', alignItems: 'center', gap: 3, height: 14, flexShrink: 0 }}
    >
      {bars.map((weight, index) => {
        const intensity = Math.min(1, amplified * (0.85 + weight * 0.35));
        const height = 4 + intensity * (10 * weight);
        return (
          <span
            key={`${weight}-${index}`}
            style={{
              width: 3,
              height,
              borderRadius: 'var(--ol-radius)',
              background: intensity > 0.08 ? 'var(--ol-blue)' : 'rgba(0,0,0,0.14)',
              opacity: 0.4 + intensity * 0.6,
              transition: 'height 70ms linear, opacity 90ms ease, background 120ms ease',
            }}
          />
        );
      })}
    </span>
  );
}
