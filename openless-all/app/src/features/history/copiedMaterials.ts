import type { DictationSession, HistoryReference } from '../../api/contracts';

const ZH_DIGITS = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'] as const;

export function formatChineseNumeral(n: number): string {
  if (!Number.isInteger(n) || n <= 0) return String(n);
  if (n < 10) return ZH_DIGITS[n];
  if (n < 20) return `十${n === 10 ? '' : ZH_DIGITS[n - 10]}`;
  if (n < 100) {
    const tens = Math.floor(n / 10);
    const ones = n % 10;
    return `${ZH_DIGITS[tens]}十${ones === 0 ? '' : ZH_DIGITS[ones]}`;
  }
  return String(n);
}

type TranslateFn = (key: string, options?: Record<string, unknown>) => string;

export function formatHistoryImageLabel(
  imageIndex: number,
  locale: string,
  t: TranslateFn,
): string {
  const normalized = locale.toLowerCase();
  const displayIndex = normalized.startsWith('zh') ? formatChineseNumeral(imageIndex) : imageIndex;
  return t('history.copiedImageLabel', { index: displayIndex });
}

export function resolveImageIndex(
  reference: HistoryReference,
  allReferences: readonly HistoryReference[],
): number {
  if (reference.imageIndex != null && reference.imageIndex > 0) {
    return reference.imageIndex;
  }
  let count = 0;
  for (const item of allReferences) {
    if (item.kind === 'image') count += 1;
    if (item.sequence === reference.sequence) return Math.max(1, count);
  }
  return 1;
}

/**
 * Replaces raw local staging URLs embedded in `finalText` (e.g. `file:///.../copy1.png`)
 * with clean numbered image labels (e.g. `[图片一]`).
 */
export function formatHistoryTextWithReferences(
  text: string,
  references: readonly HistoryReference[] | undefined,
  locale: string,
  t: TranslateFn,
): string {
  if (!text || !references || references.length === 0) return text;
  let formatted = text;
  for (const ref of references) {
    if (ref.kind !== 'image' || !ref.renderedToken) continue;
    const label = `[${formatHistoryImageLabel(resolveImageIndex(ref, references), locale, t)}]`;
    formatted = formatted.split(ref.renderedToken).join(label);
  }
  return formatted;
}

export function matchesHistoryQuery(
  session: Pick<DictationSession, 'rawTranscript' | 'finalText' | 'references'>,
  lowerTerm: string,
): boolean {
  if (
    session.rawTranscript.toLowerCase().includes(lowerTerm) ||
    session.finalText.toLowerCase().includes(lowerTerm)
  ) {
    return true;
  }
  if (!session.references || session.references.length === 0) return false;
  return session.references.some((ref) =>
    [ref.text, ref.url, ref.name].some(
      (field) => typeof field === 'string' && field.toLowerCase().includes(lowerTerm),
    ),
  );
}
