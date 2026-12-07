import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Check, Mic, RotateCcw, Square, X } from 'lucide-react';
import {
  captureVoiceEditField,
  revertVoiceEditField,
  cancelVoiceEditSession,
  cancelAndCloseVoiceEditSession,
  commitVoiceEditSession,
  finalizeVoiceEditDictation,
  finalizeVoiceEditInstruction,
  getVoiceEditState,
  startVoiceEditInstruction,
  startVoiceEditSession,
  type VoiceEditSnapshot,
} from '../../api/voice-edit';
import { ToolWindowHeader } from '../../components/ui/ToolWindowHeader';
import { useModalActive } from '../../ui/layout/AppViewport';
import { isLinuxHost } from '../../runtime/environment';
import { listenHostEvent } from '../../lib/hostEventBus';
import { getLinuxTextAccessStatus } from '../../api/permissions';
import { Button } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import './voice-edit-panel.css';

const isTerminal = (phase: VoiceEditSnapshot['phase']) =>
  phase === 'completed' || phase === 'cancelled' || phase === 'outcome_unknown';
const errorDetail = (reason: unknown) =>
  reason instanceof Error ? reason.message : String(reason);

export interface VoiceEditPanelProps {
  embedded?: boolean;
  active?: boolean;
  closeError?: string;
  onRequestClose?: () => void;
  onRequestDismiss?: () => Promise<boolean>;
}

export function VoiceEditPanel({
  embedded = false,
  active = true,
  closeError = '',
  onRequestClose,
  onRequestDismiss,
}: VoiceEditPanelProps) {
  const { t, i18n } = useTranslation();
  const modalActive = useModalActive();
  const linux = isLinuxHost();
  const [fullField, setFullField] = useState(false);
  const [reverted, setReverted] = useState(false);
  const selectionOnly = linux && !fullField;
  const [snapshot, setSnapshot] = useState<VoiceEditSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [closing, setClosing] = useState(false);
  const [error, setError] = useState('');
  const generation = useRef(0);
  const closingRef = useRef(false);
  const readInFlight = useRef<number>();
  const runningAction = useRef<number>();

  const refresh = useCallback(async () => {
    if (closingRef.current) return;
    const request = generation.current;
    if (readInFlight.current === request) return;
    readInFlight.current = request;
    try {
      const next = await getVoiceEditState();
      if (request === generation.current) setSnapshot(next);
    } catch (reason) {
      if (request === generation.current) setError(errorDetail(reason));
    } finally {
      if (readInFlight.current === request) readInFlight.current = undefined;
    }
  }, []);

  useEffect(() => {
    setBusy(false);
    if (!active) return;
    setSnapshot(null);
    const refreshCapabilities = () => {
      if (linux) void getLinuxTextAccessStatus().then((status) => setFullField(status.enabled)).catch(() => setFullField(false));
    };
    const unlisten = linux ? listenHostEvent('voice-edit:show', () => { refreshCapabilities(); void refresh(); }) : undefined;
    refreshCapabilities();
    void refresh();
    const unlistenState = linux ? listenHostEvent('voice-edit:state', () => void refresh()) : undefined;
    const unlistenSession = linux ? listenHostEvent('system:session-state', () => { refreshCapabilities(); void refresh(); }) : undefined;
    const timer = linux ? undefined : window.setInterval(() => void refresh(), 500);
    return () => {
      generation.current += 1;
      runningAction.current = undefined;
      closingRef.current = false;
      if (timer !== undefined) window.clearInterval(timer);
      unlisten?.();
      unlistenState?.();
      unlistenSession?.();
    };
  }, [active, refresh, linux]);

  useEffect(() => { setReverted(false); }, [snapshot?.sessionId]);

  useEffect(() => {
    if (closeError) setError(closeError);
  }, [closeError]);

  const run = async (action: () => Promise<VoiceEditSnapshot | null>) => {
    if (runningAction.current !== undefined || closingRef.current) return;
    const request = ++generation.current;
    runningAction.current = request;
    setBusy(true);
    setError('');
    try {
      const next = await action();
      if (request !== generation.current) return;
      if (next) setSnapshot(next);
      else await refresh();
    } catch (reason) {
      if (request === generation.current) {
        setError(errorDetail(reason));
        await refresh();
      }
    } finally {
      if (runningAction.current === request) runningAction.current = undefined;
      if (request === generation.current) setBusy(false);
    }
  };

  const runSession = (action: (sessionId: string) => Promise<VoiceEditSnapshot | null>) => {
    if (snapshot) return run(() => action(snapshot.sessionId));
  };

  const phase = snapshot?.phase;
  const context = snapshot?.context;
  const canCancel = Boolean(snapshot && !isTerminal(snapshot.phase) && !closing);
  const closePanel = useCallback(async () => {
    if (closingRef.current) return false;
    closingRef.current = true;
    const request = ++generation.current;
    runningAction.current = undefined;
    setClosing(true);
    setError('');
    try {
      if (embedded && onRequestDismiss) {
        if (!(await onRequestDismiss())) return false;
      } else {
        await cancelAndCloseVoiceEditSession(
          snapshot && !isTerminal(snapshot.phase) ? snapshot.sessionId : undefined,
        );
      }
      if (request === generation.current) onRequestClose?.();
      return true;
    } catch (reason) {
      if (request === generation.current) setError(errorDetail(reason));
      return false;
    } finally {
      if (request === generation.current) {
        closingRef.current = false;
        setClosing(false);
        setBusy(false);
      }
    }
  }, [embedded, onRequestClose, onRequestDismiss, snapshot]);

  useEffect(() => {
    if (!active || modalActive || (embedded && onRequestDismiss)) return;
    const onKeydown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.isComposing || event.defaultPrevented) return;
      event.preventDefault();
      void closePanel();
    };
    window.addEventListener('keydown', onKeydown);
    return () => window.removeEventListener('keydown', onKeydown);
  }, [active, closePanel, embedded, modalActive, onRequestDismiss]);

  return (
    <main className="ol-tool-window ol-voice-edit-window">
      <ToolWindowHeader
        icon={<Mic />}
        title={t('voiceEdit.title')}
        description={t('voiceEdit.description')}
        onClose={() => {
          void closePanel();
        }}
        closeLabel={t('common.close')}
        closeDisabled={closing}
      />
      <section className={`ol-voice-edit-content${embedded ? ' is-embedded' : ''}`}>
        {!snapshot || isTerminal(snapshot.phase) ? (
          <div className="ol-voice-edit-empty">
            <EmptyState
              size="page"
              kind="first-use"
              wireframe="voice-edit"
              title={t('emptyStates.firstUse.voiceEditTitle')}
              description={t(embedded ? 'voiceEdit.androidTargetHint' : 'emptyStates.firstUse.voiceEditDesc')}
              primaryAction={
                !embedded && !selectionOnly
                  ? {
                      label: t('emptyStates.firstUse.voiceEditStart'),
                      icon: 'mic',
                      disabled: busy || closing,
                      onClick: () => void run(() => startVoiceEditSession()),
                    }
                  : undefined
              }
            />
            {linux && fullField && (
              <Button variant="secondary" disabled={busy || closing} onClick={() => void run(captureVoiceEditField)}>
                {i18n.language.startsWith('zh') ? '读取并编辑当前字段' : 'Capture and edit the current field'}
              </Button>
            )}
          </div>
        ) : (
          <>
            <div className="ol-voice-edit-status">
              <span aria-live="polite">
                {t('voiceEdit.status', { phase: t(`voiceEdit.phase.${snapshot.phase}`, { defaultValue: 'Write outcome unknown' }) })}
              </span>
              <span>{t('voiceEdit.turns', { count: context?.turns.length ?? 0 })}</span>
            </div>
            {context?.draft ? (
              <div className="ol-voice-edit-card">
                <span className="ol-voice-edit-label">{t('voiceEdit.draft')}</span>
                <div>{context.draft}</div>
              </div>
            ) : null}
            {context?.preview && context.preview !== context.draft ? (
              <div className="ol-voice-edit-card is-preview">
                <span className="ol-voice-edit-label">{t('voiceEdit.preview')}</span>
                <div>{context.preview}</div>
              </div>
            ) : null}
            {context?.turns.length ? (
              <div className="ol-voice-edit-history">
                <span className="ol-voice-edit-label">{t('voiceEdit.history')}</span>
                {context.turns.map((turn, index) => (
                  <div className="ol-voice-edit-turn" key={`${snapshot.sessionId}-${index}`}>
                    <div>
                      <b>{t('voiceEdit.turn', { count: index + 1 })}</b>: {turn.instructionRaw}
                    </div>
                    {turn.instructionPolished !== turn.instructionRaw ? (
                      <div className="ol-voice-edit-turn-polished">
                        {t('voiceEdit.polishedInstruction', { text: turn.instructionPolished })}
                      </div>
                    ) : null}
                    <div className="ol-voice-edit-turn-preview">
                      {t('voiceEdit.turnPreview', { text: turn.previewAfter })}
                    </div>
                  </div>
                ))}
              </div>
            ) : null}
            <div className="ol-voice-edit-actions">
              {phase === 'dictating' ? (
                <Button
                  variant="primary"
                  className="ol-tool-button"
                  disabled={busy || closing}
                  onClick={() => void runSession(finalizeVoiceEditDictation)}
                >
                  <Square size={16} />
                  {t('voiceEdit.finishDraft')}
                </Button>
              ) : null}
              {phase === 'draft_ready' || phase === 'preview' ? (
                <Button
                  variant="secondary"
                  className="ol-tool-button"
                  disabled={busy || closing}
                  onClick={() => void runSession(startVoiceEditInstruction)}
                >
                  <Mic size={16} />
                  {t('voiceEdit.nextInstruction')}
                </Button>
              ) : null}
              {phase === 'editing' ? (
                <Button
                  variant="primary"
                  className="ol-tool-button"
                  disabled={busy || closing}
                  onClick={() => void runSession(finalizeVoiceEditInstruction)}
                >
                  <Square size={16} />
                  {t('voiceEdit.finishInstruction')}
                </Button>
              ) : null}
              {phase === 'draft_ready' || phase === 'preview' ? (
                <Button
                  variant="primary"
                  className="ol-tool-button"
                  disabled={busy || closing}
                  onClick={() => void runSession(commitVoiceEditSession)}
                >
                  <Check size={16} />
                  {t('voiceEdit.commit')}
                </Button>
              ) : null}
              {canCancel ? (
                <Button
                  variant="ghost"
                  className="ol-tool-button ol-voice-edit-cancel"
                  disabled={closing}
                  onClick={() => void runSession(cancelVoiceEditSession)}
                >
                  <X size={16} />
                  {t('common.cancel')}
                </Button>
              ) : null}
            </div>
          </>
        )}
        {error ? (
          <div className="ol-tool-error" role="alert">
            {t(`voiceEdit.errors.${error.split(':')[0]}`, { defaultValue: error })}
          </div>
        ) : null}
        {linux && fullField && snapshot?.phase === 'completed' && !reverted ? (
          <Button variant="secondary" disabled={busy || closing} onClick={() => void runSession(async (sessionId) => {
            const next = await revertVoiceEditField(sessionId);
            setReverted(true);
            return next;
          })}>
            <RotateCcw size={16} />
            {t('voiceEdit.undoField', { defaultValue: 'Undo field replacement' })}
          </Button>
        ) : null}
        {!embedded && !selectionOnly && snapshot && isTerminal(snapshot.phase) ? (
          <Button
            variant="secondary"
            className="ol-tool-button"
            disabled={busy || closing}
            onClick={() => void run(() => startVoiceEditSession())}
          >
            <RotateCcw size={16} />
            {t('voiceEdit.restart')}
          </Button>
        ) : null}
      </section>
    </main>
  );
}
