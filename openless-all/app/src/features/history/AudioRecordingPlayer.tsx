import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { readAudioRecording } from '../../api/history';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import { errorMessage } from './presentation';
import { audioBytes } from './audio';

/** Lazy-loads a session WAV into a Blob URL for native audio playback. */
export function AudioRecordingPlayer({
  sessionId,
  onMissing,
  playRequest = 0,
  onLoadingChange,
}: {
  sessionId: string;
  onMissing?: () => void;
  playRequest?: number;
  onLoadingChange?: (loading: boolean) => void;
}) {
  const { t } = useTranslation();
  const [blobUrl, setBlobUrl] = useState<string | null>(null);
  const [status, setStatus] = useState<'idle' | 'loading' | 'ready' | 'error'>('idle');
  const [errorText, setErrorText] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const blobUrlRef = useRef<string | null>(null);
  const requestSeqRef = useRef(0);
  const onLoadingChangeRef = useRef(onLoadingChange);
  const onMissingRef = useRef(onMissing);
  onLoadingChangeRef.current = onLoadingChange;
  onMissingRef.current = onMissing;
  const initialPlayRequestRef = useRef(playRequest);

  const clearBlobUrl = useCallback(() => {
    if (blobUrlRef.current) {
      URL.revokeObjectURL(blobUrlRef.current);
      blobUrlRef.current = null;
    }
    setBlobUrl(null);
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      requestSeqRef.current += 1;
      onLoadingChangeRef.current?.(false);
      if (blobUrlRef.current) {
        URL.revokeObjectURL(blobUrlRef.current);
        blobUrlRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    requestSeqRef.current += 1;
    clearBlobUrl();
    setStatus('idle');
    setErrorText(null);
  }, [clearBlobUrl, sessionId]);

  const load = useCallback(async () => {
    const req = ++requestSeqRef.current;
    setStatus('loading');
    setErrorText(null);
    onLoadingChangeRef.current?.(true);
    try {
      const dataUrl = await readAudioRecording(sessionId);
      if (!mountedRef.current || requestSeqRef.current !== req) return;
      const blob = new Blob([audioBytes(dataUrl)], { type: 'audio/wav' });
      const url = URL.createObjectURL(blob);
      if (!mountedRef.current || requestSeqRef.current !== req) {
        URL.revokeObjectURL(url);
        return;
      }
      if (blobUrlRef.current) URL.revokeObjectURL(blobUrlRef.current);
      blobUrlRef.current = url;
      setBlobUrl(url);
      setStatus('ready');
    } catch (error) {
      if (!mountedRef.current || requestSeqRef.current !== req) return;
      console.error('[history] load recording failed', error);
      const msg = errorMessage(error);
      if (msg.includes('recording not found') || msg.includes('not found')) {
        onMissingRef.current?.();
        return;
      }
      setStatus('error');
      setErrorText(msg);
    } finally {
      if (mountedRef.current && requestSeqRef.current === req) {
        onLoadingChangeRef.current?.(false);
      }
    }
  }, [sessionId]);

  useEffect(() => {
    if (playRequest <= initialPlayRequestRef.current) return;
    void load();
  }, [load, playRequest]);

  if (status === 'ready' && blobUrl) {
    return (
      <div style={{ marginBottom: 14 }}>
        <audio
          src={blobUrl}
          controls
          preload="auto"
          autoPlay
          style={{ width: '100%' }}
          onError={(e) => {
            if (!mountedRef.current) return;
            const a = e.currentTarget;
            const code = a.error?.code ?? -1;
            const detail = a.error?.message ?? `${code}`;
            console.error('[history] <audio> decode/play failed', { code, detail });
            clearBlobUrl();
            setStatus('error');
            setErrorText(detail);
          }}
        />
      </div>
    );
  }
  if (status === 'loading') {
    return (
      <div
        role="status"
        style={{ marginBottom: 14, fontSize: 12, color: 'var(--ol-ink-4)' }}
      >
        {t('history.audioLoading')}
      </div>
    );
  }
  if (status === 'error') {
    const friendly = toUserFacingError(errorText, 'audio');
    return (
      <div style={{ marginBottom: 14 }}>
        <EmptyState
          size="row"
          kind="failed"
          title={friendly.title}
          details={friendly.details}
          primaryAction={{
            label: t('emptyStates.tryAgain'),
            onClick: () => void load(),
            retry: true,
          }}
        />
      </div>
    );
  }
  return null;
}
