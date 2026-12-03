import { useTranslation } from 'react-i18next';
import type { DictationSession, PolishMode, StylePack } from '../../api/contracts';
import { formatLocaleDecimal, formatLocaleNumber } from '../../lib/localeFormat';
import { packDisplayName } from '../../lib/history-repolish';
import { formatHistoryTextWithReferences } from './copiedMaterials';

export function useModeLabel(): Record<PolishMode, string> {
  const { t } = useTranslation();
  return {
    raw: t('style.modes.raw.name'),
    light: t('style.modes.light.name'),
    structured: t('style.modes.structured.name'),
    formal: t('style.modes.formal.name'),
  };
}

export const TRUNCATED_PILL_STYLE = {
  minWidth: 0,
  maxWidth: '100%',
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  display: 'block',
  flexShrink: 1,
} as const;

// Resolve display label from stylePackId, falling back to mode name.
export function styleLabelFor(
  session: Pick<DictationSession, 'source' | 'stylePackId' | 'mode'>,
  allPacks: StylePack[] | null,
  modeLabel: Record<PolishMode, string>,
  t: ReturnType<typeof useTranslation>['t'],
): string {
  const pack = session.stylePackId
    ? allPacks?.find((candidate) => candidate.id === session.stylePackId)
    : undefined;
  if (session.source === 'selection_polish') {
    return pack
      ? t('history.selectionPolishStyle', { style: packDisplayName(pack, modeLabel) })
      : t('history.selectionPolish');
  }
  if (session.source === 'selection_voice_edit') return t('history.selectionVoiceEdit');
  if (session.source === 'voice_edit') return t('history.voiceEdit');
  return pack ? packDisplayName(pack, modeLabel) : modeLabel[session.mode];
}

export function historyTitle(
  session: DictationSession,
  t: ReturnType<typeof useTranslation>['t'],
  locale = 'zh-CN',
): string {
  const raw = (session.finalText || session.rawTranscript).trim();
  const text = formatHistoryTextWithReferences(raw, session.references, locale, t);
  if (text) return text.split(/\r?\n/, 1)[0];
  if (session.errorCode === 'recording') return t('quickNote.recording', 'Recording…');
  if (session.errorCode === 'cancelled') {
    return t('quickNote.cancelledTitle', 'Recording cancelled');
  }
  if (session.errorCode) return t('quickNote.failedTitle', 'Recording needs attention');
  return t('quickNote.emptyTitle', 'Untitled recording');
}

/** Match exact whole-string timeout error messages. */
export function isTimeout(message: string): boolean {
  const trimmed = message.trim();
  return /^(timeout|timed out|request timed out)$/i.test(trimmed) || trimmed.includes('超时');
}

export function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

export function isUserCancelled(message: string): boolean {
  const normalized = message.trim().toLowerCase();
  return (
    normalized === 'cancelled' ||
    normalized === 'canceled' ||
    normalized === 'user cancelled' ||
    normalized === 'user canceled'
  );
}

const NBSP = '\u00A0';

function bindNumericUnit(text: string): string {
  return text.replace(/(\d)\s+([^\d\s])/g, `$1${NBSP}$2`);
}

export function formatStepDuration(
  ms: number,
  t: ReturnType<typeof useTranslation>['t'],
  locale: string,
): string {
  if (ms < 1000)
    return bindNumericUnit(
      t('common.durationMillis', { value: formatLocaleNumber(Math.round(ms), locale) }),
    );
  return formatDuration(ms, t, locale);
}

export function formatDuration(
  ms: number | null,
  t: ReturnType<typeof useTranslation>['t'],
  locale: string,
): string {
  if (ms == null || ms <= 0) return '—';
  const sec = ms / 1000;
  if (sec < 60)
    return bindNumericUnit(
      t('common.durationSeconds', { value: formatLocaleDecimal(sec, locale) }),
    );
  return bindNumericUnit(
    t('common.durationMinutes', { value: formatLocaleDecimal(sec / 60, locale) }),
  );
}
