import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { DictationSession, StylePack } from '../../api/contracts';
import { applyQuickNoteRepolish } from '../../api/history';
import { repolish } from '../../api/style-packs';
import { copyTextToClipboard } from '../../api/files';
import { AssistantMarkdown } from '../../components/chat/markdown';
import { Button as Btn } from '../../ui/controls/Button';
import { CopyIconButton } from '../../ui/controls/CopyIconButton';
import { Select } from '../../ui/controls/Select';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import { Pill } from '../../ui/controls/Pill';
import {
  defaultPackId,
  packDisplayName,
  resolveRepolishRetryPackIdWithFallback,
} from '../../lib/history-repolish';
import { errorMessage, isTimeout, TRUNCATED_PILL_STYLE, useModeLabel } from './presentation';

interface RepolishResult {
  key: string;
  tabLabel: string;
  title: string;
  text: string;
}

export interface ActiveRepolishSummary {
  tabLabel: string;
  title: string;
  text: string;
}

/** Repolish panel: transiently re-runs LLM polish on a history entry's raw text. */
export function RepolishPanel({
  session,
  mobile,
  allPacks,
  packsError,
  persistOnApply,
  onActiveResultChange,
}: {
  session: DictationSession;
  mobile: boolean;
  /** **All** style packs loaded at the History top level (including disabled); null = loading. */
  allPacks: StylePack[] | null;
  packsError: string | null;
  persistOnApply: boolean;
  onActiveResultChange?: (result: ActiveRepolishSummary | null) => void;
}) {
  const { t } = useTranslation();
  const MODE_LABEL = useModeLabel();
  const [selectedPackId, setSelectedPackId] = useState<string>('');
  const [running, setRunning] = useState<'retry' | 'apply' | null>(null);
  const [applyingKey, setApplyingKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [results, setResults] = useState<RepolishResult[]>([]);
  const mountedRef = useRef(true);
  const runGenRef = useRef(0);
  const applyGenRef = useRef(0);
  const sessionIdRef = useRef(session.id);
  const canRun = session.rawTranscript.trim().length > 0;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      runGenRef.current += 1;
      applyGenRef.current += 1;
    };
  }, []);

  useEffect(() => {
    if (sessionIdRef.current !== session.id) {
      sessionIdRef.current = session.id;
      runGenRef.current += 1;
      applyGenRef.current += 1;
      setRunning(null);
      setApplyingKey(null);
      setError(null);
      setResults([]);
    }
  }, [session.id]);

  const packs = useMemo(() => (allPacks ? allPacks.filter((p) => p.enabled) : null), [allPacks]);

  useEffect(() => {
    if (!packs) return;
    setSelectedPackId((current) => {
      if (current && packs.some((p) => p.id === current)) return current;
      const original = resolveRepolishRetryPackIdWithFallback(session, allPacks, packs);
      if (original && packs.some((p) => p.id === original)) return original;
      return defaultPackId(packs);
    });
  }, [packs, allPacks, session]);

  useEffect(() => {
    const latest = results[0];
    onActiveResultChange?.(
      latest
        ? { tabLabel: latest.tabLabel, title: latest.title, text: latest.text }
        : null,
    );
  }, [results, onActiveResultChange]);

  const run = async (kind: 'retry' | 'apply') => {
    const packId =
      kind === 'apply'
        ? selectedPackId
        : resolveRepolishRetryPackIdWithFallback(session, allPacks, packs ?? []);
    if (!canRun || (kind === 'apply' && !packId)) return;
    const gen = ++runGenRef.current;
    const targetSessionId = session.id;
    setRunning(kind);
    setError(null);
    try {
      const text = await repolish(session.rawTranscript, session.mode, packId);
      if (!mountedRef.current || runGenRef.current !== gen || sessionIdRef.current !== targetSessionId)
        return;
      const pack = packId ? allPacks?.find((p) => p.id === packId) : undefined;
      const tabLabel = pack
        ? packDisplayName(pack, MODE_LABEL)
        : t('history.repolish.retryResultTitle');
      const result: RepolishResult = {
        key: packId ?? '__retry__',
        tabLabel,
        title: pack
          ? t('history.repolish.resultTitle', { name: tabLabel })
          : t('history.repolish.retryResultTitle'),
        text,
      };
      setResults((prev) => [result, ...prev.filter((r) => r.key !== result.key)]);
    } catch (err) {
      if (!mountedRef.current || runGenRef.current !== gen || sessionIdRef.current !== targetSessionId)
        return;
      console.error('[history] repolish failed', err);
      const msg = errorMessage(err);
      setError(
        isTimeout(msg) ? t('history.repolish.timeout') : t('history.repolish.failed', { err: msg }),
      );
    } finally {
      if (mountedRef.current && runGenRef.current === gen) setRunning(null);
    }
  };

  const applyResult = async (result: RepolishResult) => {
    if (!persistOnApply) return;
    const gen = ++applyGenRef.current;
    const targetSessionId = session.id;
    setApplyingKey(result.key);
    setError(null);
    try {
      await applyQuickNoteRepolish(
        targetSessionId,
        result.text,
        result.key === '__retry__' ? (session.stylePackId ?? undefined) : result.key,
      );
      if (!mountedRef.current || applyGenRef.current !== gen || sessionIdRef.current !== targetSessionId)
        return;
      setError(null);
    } catch (err) {
      if (!mountedRef.current || applyGenRef.current !== gen || sessionIdRef.current !== targetSessionId)
        return;
      setError(errorMessage(err));
    } finally {
      if (mountedRef.current && applyGenRef.current === gen) setApplyingKey(null);
    }
  };

  if (results.length === 0) {
    return (
      <div className="ol-history-tab-center">
        {!canRun ? (
          <EmptyState
            size="row"
            kind="first-use"
            title={t('emptyStates.firstUse.repolishNoTranscriptTitle')}
          />
        ) : (
          <div className="ol-history-repolish-launch">
            {packsError ? (
              <EmptyState
                size="row"
                kind="failed"
                title={t('emptyStates.failed.genericTitle')}
                details={packsError}
              />
            ) : packs && packs.length > 0 ? (
              <Select
                value={selectedPackId}
                onChange={setSelectedPackId}
                ariaLabel={t('history.repolish.pickStyle')}
                disabled={running !== null}
                options={packs.map((pack) => ({
                  value: pack.id,
                  label: packDisplayName(pack, MODE_LABEL),
                }))}
                style={{ maxWidth: mobile ? 180 : 220, minWidth: 140, height: 34, fontSize: 13 }}
              />
            ) : null}
            <Btn
              icon="sparkle"
              variant="secondary"
              size="md"
              disabled={running !== null || !canRun}
              onClick={() => void run(selectedPackId ? 'apply' : 'retry')}
            >
              {running !== null ? t('history.repolish.applying') : t('history.repolish.title')}
            </Btn>
          </div>
        )}
        {error && (() => {
          const friendly = toUserFacingError(error, 'generic');
          return (
            <div className="ol-history-tab-error">
              <EmptyState
                size="row"
                kind="failed"
                title={friendly.title}
                details={friendly.details}
              />
            </div>
          );
        })()}
      </div>
    );
  }

  return (
    <div className="ol-history-repolish-pane">
      {error && (() => {
        const friendly = toUserFacingError(error, 'generic');
        return (
          <div style={{ marginBottom: 10 }}>
            <EmptyState
              size="row"
              kind="failed"
              title={friendly.title}
              details={friendly.details}
            />
          </div>
        );
      })()}

      <div
        style={{
          display: 'grid',
          gridTemplateColumns: mobile || results.length === 1 ? '1fr' : '1fr 1fr',
          gap: 12,
        }}
      >
        {results.map((result) => (
          <HistoryResultCard
            key={result.key}
            title={result.title}
            text={result.text}
            applyLabel={persistOnApply ? t('quickNote.applyResult', 'Apply to note') : undefined}
            applying={applyingKey === result.key}
            onApply={persistOnApply ? () => void applyResult(result) : undefined}
          />
        ))}
      </div>
    </div>
  );
}

export function HistoryResultCard({
  title,
  text,
  applyLabel,
  applying = false,
  onApply,
}: {
  title: string;
  text: string;
  applyLabel?: string;
  applying?: boolean;
  onApply?: () => void;
}) {
  const { t } = useTranslation();
  const [copied, setCopied] = useState(false);

  const onCopy = async () => {
    try {
      await copyTextToClipboard(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch (error) {
      console.error('[history] failed to copy result', error);
    }
  };

  return (
    <div
      style={{
        minWidth: 0,
        padding: 14,
        border: '0.5px dashed var(--ol-line-strong)',
        borderRadius: 'var(--ol-r-md)',
        background: 'var(--ol-surface-2)',
      }}
    >
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 8,
          marginBottom: 10,
        }}
      >
        <span style={{ display: 'flex', minWidth: 0 }}>
          <Pill size="sm" tone="default" style={TRUNCATED_PILL_STYLE}>
            {title}
          </Pill>
        </span>
        {text.trim() && (
          <CopyIconButton copied={copied} onClick={() => void onCopy()} />
        )}
        {onApply && text.trim() && (
          <Btn variant="ghost" size="sm" disabled={applying} onClick={onApply}>
            {applying ? t('quickNote.applying', 'Applying…') : applyLabel}
          </Btn>
        )}
      </div>
      <div style={{ fontSize: 13, lineHeight: 1.7, color: 'var(--ol-ink-2)' }}>
        <AssistantMarkdown markdown={text.trim() || t('history.repolish.empty')} />
      </div>
    </div>
  );
}
