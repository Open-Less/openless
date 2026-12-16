// Floating per-item vocabulary suggestion card shown at bottom-right.

import { Icon } from '../../components/Icon';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useReducedMotion } from '../../lib/motion';
import { acceptPendingCorrection, rejectPendingCorrection } from '../../api/vocabulary';
import type { PendingCorrection } from '../../api/contracts';
import { Button } from '../../ui/controls/Button';

interface VocabSuggestionCardProps {
  suggestions: PendingCorrection[];
}

export function VocabSuggestionCard({ suggestions }: VocabSuggestionCardProps) {
  const { t } = useTranslation();
  const reduced = useReducedMotion();
  const [resolved, setResolved] = useState<Set<string>>(new Set());
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    const active = suggestions.filter((suggestion) => !resolved.has(suggestion.id));
    if (active.length === 0) return;
    if (timerRef.current) clearTimeout(timerRef.current);
    const earliest = Math.min(...active.map((s) => s.expiresAtMs));
    timerRef.current = window.setTimeout(
      () => {
        const expired = active.filter((s) => s.expiresAtMs <= Date.now());
        setResolved((previous) => new Set([...previous, ...expired.map((s) => s.id)]));
        for (const suggestion of active) {
          if (suggestion.expiresAtMs <= Date.now()) {
            void rejectPendingCorrection(suggestion.id).catch(() => {});
          }
        }
      },
      Math.max(0, earliest - Date.now()),
    );
    return () => {
      if (timerRef.current) clearTimeout(timerRef.current);
    };
  }, [suggestions, resolved]);

  const visible = suggestions.filter((s) => !resolved.has(s.id));
  if (visible.length === 0) return null;
  const fromObservedEdit = visible.every((suggestion) => suggestion.observationId != null);

  const resolve = async (id: string, commit: (id: string) => Promise<void>) => {
    setResolved((prev) => new Set(prev).add(id));
    try {
      await commit(id);
    } catch (error) {
      if (error === 'learningSourceExpired') {
        void rejectPendingCorrection(id).catch(() => {});
        return;
      }
      setResolved((prev) => {
        const next = new Set(prev);
        next.delete(id);
        return next;
      });
    }
  };

  return (
    <div
      style={{
        width: '100%',
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        justifyContent: 'flex-end',
        padding: 12,
        pointerEvents: 'auto',
        boxSizing: 'border-box',
        animation: reduced
          ? 'ol-opacity-in var(--duration-reduced) var(--ease-out) both'
          : 'capsule-in var(--duration-md) var(--ease-out) both',
      }}
    >
      <div
        style={{
          borderRadius: 'var(--ol-r-xl)',
          padding: 12,
          background: 'var(--ol-capsule-pill-bg)',
          backdropFilter: 'blur(20px)',
          WebkitBackdropFilter: 'blur(20px)',
          border: '1px solid var(--ol-capsule-pill-border)',
          boxShadow: 'var(--ol-capsule-pill-shadow), var(--ol-capsule-pill-inset)',
          color: 'var(--ol-capsule-btn-ink)',
          fontFamily: 'var(--ol-font-sans)',
          overflow: 'hidden',
        }}
      >
        <div
          style={{
            fontSize: 11,
            opacity: 0.55,
            marginBottom: 10,
            letterSpacing: 0.2,
          }}
        >
          {t(fromObservedEdit ? 'historyLearning.observed' : 'vocabCard.title')}
        </div>

        <div style={{ display: 'grid', gap: 8 }}>
          {visible.map((s) => (
            <VocabCorrectionRow
              key={s.id}
              suggestion={s}
              onAccept={() => void resolve(s.id, acceptPendingCorrection)}
              onReject={() => void resolve(s.id, rejectPendingCorrection)}
            />
          ))}
        </div>
      </div>
    </div>
  );
}

export function VocabCorrectionRow({
  suggestion,
  onAccept,
  onReject,
  disabled,
  inline = false,
}: {
  suggestion: Pick<PendingCorrection, 'pattern' | 'replacement'>;
  onAccept: () => void;
  onReject: () => void;
  disabled?: boolean;
  inline?: boolean;
}) {
  const { t } = useTranslation();
  const { pattern, replacement } = suggestion;
  return (
    <div
      style={{
        display: 'flex',
        alignItems: 'center',
        gap: 8,
        minWidth: 0,
        minHeight: 28,
        flexWrap: inline ? 'wrap' : undefined,
      }}
    >
      <span
        style={{
          flex: inline ? '1 1 12ch' : 1,
          minWidth: 0,
          fontSize: 12.5,
          fontFamily: 'var(--ol-font-mono)',
          whiteSpace: inline ? 'pre-wrap' : 'nowrap',
          overflowWrap: inline ? 'anywhere' : undefined,
          overflow: inline ? undefined : 'hidden',
          textOverflow: 'ellipsis',
        }}
        title={`${pattern} → ${replacement}`}
      >
        <span style={{ opacity: inline ? 0.65 : 0.4 }}>{pattern}</span>
        <span style={{ opacity: inline ? 0.55 : 0.3, margin: '0 5px' }}>→</span>
        {replacement}
      </span>
      <span style={{ display: 'inline-flex', gap: 8 }}>
        <CardButton kind="accept" label={t(inline ? 'historyLearning.acceptWord' : 'vocabCard.accept')}
          onClick={onAccept} inline={inline} disabled={disabled} />
        <CardButton kind="reject" label={t(inline ? 'historyLearning.ignoreWord' : 'vocabCard.reject')}
          onClick={onReject} inline={inline} disabled={disabled} />
      </span>
    </div>
  );
}

function CardButton({
  kind,
  label,
  onClick,
  inline,
  disabled,
}: {
  kind: 'accept' | 'reject';
  label: string;
  onClick: () => void;
  inline: boolean;
  disabled?: boolean;
}) {
  return (
    <Button
      variant={kind === 'accept' ? 'primary' : 'secondary'}
      size="sm"
      iconOnly
      onClick={onClick}
      disabled={disabled}
      onMouseDown={inline ? undefined : (event) => {
        event.preventDefault();
        event.stopPropagation();
      }}
      aria-label={label}
      title={label}
    >
      <Icon name={kind === 'accept' ? 'check' : 'close'} size={13} strokeWidth={2.2} />
    </Button>
  );
}
