// GitHub login modal — the style marketplace and extension marketplace share one
// login UI. GitHub OAuth Device Flow: start on open → show the user code and wait
// for browser authorization → poll until authorized. All phases share one minHeight
// container so the window size stays constant — no more small-then-larger jump.

import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { HeadingText } from '../../ui/layout/HeadingText';
import { useTranslation } from 'react-i18next';
import { CircleCheckIcon, XIcon } from 'lucide-react';
import { Icon } from '../../components/Icon';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import {
  githubDeviceFlowCancel,
  githubDeviceFlowPoll,
  githubDeviceFlowStart,
  githubFlowExpiresAt,
  githubPollIntervalMs,
  githubSlowDownIntervalMs,
} from '../../api/marketplace';
import { copyTextToClipboard, openExternal } from '../../api/files';
import { isHarmonyHost, invokeHarmony } from '../../lib/harmonyBridge';
import { isMobile } from '../../runtime/platform';
import { Button as Btn } from '../../ui/controls/Button';
import { Modal } from '../../ui/overlays/Modal';
import './github-login-modal.css';

type Phase =
  | { kind: 'starting' }
  | {
      kind: 'pending';
      userCode: string;
      verificationUri: string;
      flowId: string;
      intervalMs: number;
      expiresAt: number;
    }
  | { kind: 'success'; login: string }
  | { kind: 'error'; message: string };

interface GithubLoginModalProps {
  onClose: () => void;
  /** Called on successful authorization (receives the GitHub login). */
  onSuccess: (login: string) => void;
  /** Exit animation driven by the caller's useExitMount. */
  closing?: boolean;
  overlayClassName?: string;
}

export function GithubLoginModal({
  onClose,
  onSuccess,
  closing = false,
  overlayClassName,
}: GithubLoginModalProps) {
  const { t } = useTranslation();
  const titleId = useId();
  const [phase, setPhase] = useState<Phase>({ kind: 'starting' });
  const [copied, setCopied] = useState(false);
  const cancelledRef = useRef(false);
  const beginGenerationRef = useRef(0);
  const activeFlowIdRef = useRef<string | undefined>(undefined);
  // Hold callbacks in refs so the poll effect depends only on phase and doesn't
  // restart on parent re-renders.
  const onSuccessRef = useRef(onSuccess);
  const onCloseRef = useRef(onClose);
  useEffect(() => {
    onSuccessRef.current = onSuccess;
    onCloseRef.current = onClose;
  });

  const cancelActiveFlow = useCallback(async () => {
    const flowId = activeFlowIdRef.current;
    activeFlowIdRef.current = undefined;
    try {
      await githubDeviceFlowCancel(flowId);
    } catch {
      /* best effort */
    }
  }, []);

  const begin = useCallback(async () => {
    const generation = ++beginGenerationRef.current;
    cancelledRef.current = false;
    setPhase({ kind: 'starting' });
    try {
      await cancelActiveFlow();
      if (cancelledRef.current || generation !== beginGenerationRef.current) return;
      const start = await githubDeviceFlowStart();
      if (cancelledRef.current || generation !== beginGenerationRef.current) {
        await githubDeviceFlowCancel(start.flowId).catch(() => undefined);
        return;
      }
      activeFlowIdRef.current = start.flowId;
      setPhase({
        kind: 'pending',
        userCode: start.userCode,
        verificationUri: start.verificationUri,
        flowId: start.flowId,
        intervalMs: githubPollIntervalMs(start.interval),
        expiresAt: githubFlowExpiresAt(Date.now(), start.expiresIn),
      });
      // Open the browser automatically; failure is non-fatal, the user can copy manually.
      try {
        await openExternal(start.verificationUri);
      } catch {
        /* manual fallback */
      }
    } catch (err) {
      if (cancelledRef.current) return;
      setPhase({ kind: 'error', message: err instanceof Error ? err.message : String(err) });
    }
  }, [cancelActiveFlow]);

  // Start the login immediately on open.
  useEffect(() => {
    void begin();
    return () => {
      cancelledRef.current = true;
      beginGenerationRef.current += 1;
      void cancelActiveFlow();
    };
  }, [begin, cancelActiveFlow]);

  // Poll the backend during the pending phase.
  useEffect(() => {
    if (phase.kind !== 'pending') return;
    let cancelled = false;
    let timer: number | null = null;
    let interval = phase.intervalMs;
    const { flowId, expiresAt } = phase;
    const tick = async () => {
      if (cancelled) return;
      if (Date.now() >= expiresAt) {
        await githubDeviceFlowCancel(flowId).catch(() => undefined);
        activeFlowIdRef.current = undefined;
        if (!cancelled) {
          setPhase({
            kind: 'error',
            message: t('marketplace.oauth.expiredError', {
              defaultValue: 'GitHub authorization expired. Start again.',
            }),
          });
        }
        return;
      }
      try {
        const res = await githubDeviceFlowPoll(flowId);
        if (cancelled) return;
        if (res.kind === 'authorized') {
          activeFlowIdRef.current = undefined;
          setPhase({ kind: 'success', login: res.login });
          onSuccessRef.current(res.login);
          window.setTimeout(() => {
            if (!cancelled) onCloseRef.current();
          }, 1200);
        } else if (res.kind === 'slowDown') {
          interval = githubSlowDownIntervalMs(interval);
          timer = window.setTimeout(tick, Math.min(interval, Math.max(0, expiresAt - Date.now())));
        } else if (res.kind === 'pending') {
          timer = window.setTimeout(tick, Math.min(interval, Math.max(0, expiresAt - Date.now())));
        } else {
          activeFlowIdRef.current = undefined;
          setPhase({ kind: 'error', message: res.message });
        }
      } catch (err) {
        if (cancelled) return;
        setPhase({ kind: 'error', message: err instanceof Error ? err.message : String(err) });
      }
    };
    timer = window.setTimeout(tick, interval);
    return () => {
      cancelled = true;
      if (timer != null) window.clearTimeout(timer);
    };
  }, [phase, t]);

  const close = () => {
    cancelledRef.current = true;
    beginGenerationRef.current += 1;
    void cancelActiveFlow().finally(onClose);
  };

  const copyCode = async () => {
    if (phase.kind !== 'pending') return;
    try {
      if (isHarmonyHost) {
        await invokeHarmony<void>('copy_text', { text: phase.userCode });
      } else if (isMobile()) {
        await navigator.clipboard.writeText(phase.userCode);
      } else {
        await copyTextToClipboard(phase.userCode);
      }
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      /* clipboard unavailable */
    }
  };

  return (
    <Modal
      onClose={close}
      zIndex={60}
      width="min(440px, 100%)"
      closing={closing}
      overlayClassName={overlayClassName}
      cardClassName="ol-structured-dialog ol-github-login-dialog"
      labelledBy={titleId}
    >
      <div className="ol-github-login-header">
        <div className="ol-github-login-brand">
          <span className="ol-github-login-mark" aria-hidden="true">
            <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" focusable="false">
              <path d="M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0 1 12 6.844a9.59 9.59 0 0 1 2.504.337c1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.02 10.02 0 0 0 22 12.017C22 6.484 17.522 2 12 2Z" />
            </svg>
          </span>
          <h2 id={titleId} className="ol-github-login-title">
            <HeadingText>{t('marketplace.oauth.title')}</HeadingText>
          </h2>
        </div>
        <Btn
          variant="secondary"
          size="sm"
          iconOnly
          className="ol-github-login-close"
          aria-label={t('common.close')}
          title={t('common.close')}
          onClick={close}
        >
          <XIcon size={15} strokeWidth={2} aria-hidden />
        </Btn>
      </div>

      {/* Fixed min height — shared by all phases, keeping the window size constant. */}
      <div className="ol-github-login-body">
        {phase.kind === 'starting' && (
          <div className="ol-github-login-starting" role="status">
            <span className="ol-github-login-dot" aria-hidden="true" />
            <span>{t('marketplace.oauth.generating')}</span>
          </div>
        )}

        {phase.kind === 'pending' && (
          <div className="ol-github-login-pending">
            <p className="ol-github-login-hint">
              {t('marketplace.oauth.browserHint', { uri: phase.verificationUri })}
            </p>
            <div className="ol-github-login-code-card">
              <span className="ol-github-login-code">{phase.userCode}</span>
              <Btn
                variant="secondary"
                size="sm"
                className="ol-github-login-copy-btn"
                data-copied={copied || undefined}
                onClick={() => void copyCode()}
              >
                <Icon name={copied ? 'check' : 'copy'} size={14} />
                <span>{copied ? t('marketplace.oauth.copied') : t('marketplace.oauth.copyBtn')}</span>
              </Btn>
            </div>
            <div className="ol-github-login-status-row" role="status" aria-live="polite">
              <span className="ol-github-login-status-pill">
                <span className="ol-github-login-dot" aria-hidden="true" />
                <span>{t('marketplace.oauth.waiting')}</span>
              </span>
            </div>
            <div className="ol-github-login-footer">
              <Btn variant="ghost" size="sm" onClick={close}>
                {t('marketplace.oauth.cancelBtn')}
              </Btn>
              <Btn
                variant="primary"
                size="sm"
                onClick={() => void openExternal(phase.verificationUri)}
              >
                <Icon name="external" size={14} />
                <span>{t('marketplace.oauth.openBrowserBtn')}</span>
              </Btn>
            </div>
          </div>
        )}

        {phase.kind === 'success' && (
          <div className="ol-github-login-success" role="status" aria-live="polite">
            <span className="ol-github-login-success-badge" aria-hidden="true">
              <CircleCheckIcon size={26} strokeWidth={2} />
            </span>
            <p className="ol-github-login-success-title">
              <HeadingText>{t('marketplace.oauth.successAs', { login: phase.login })}</HeadingText>
            </p>
            <span className="ol-github-login-account-handle ol-text-ellipsis">@{phase.login}</span>
          </div>
        )}

        {phase.kind === 'error' && (() => {
          const friendly = toUserFacingError(phase.message, 'marketplace');
          return (
            <div className="ol-github-login-error">
              <EmptyState
                size="card"
                kind="failed"
                icon={friendly.isOffline ? 'wifi-off' : 'circle-alert'}
                title={friendly.title}
                details={friendly.details}
              />
              <div className="ol-github-login-footer">
                <Btn variant="ghost" size="sm" onClick={close}>
                  {t('marketplace.oauth.closeBtn')}
                </Btn>
                <Btn variant="primary" size="sm" onClick={() => void begin()}>
                  {t('marketplace.oauth.retryBtn')}
                </Btn>
              </div>
            </div>
          );
        })()}
      </div>
    </Modal>
  );
}
