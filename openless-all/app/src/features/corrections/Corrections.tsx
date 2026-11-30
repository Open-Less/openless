import { useRef } from 'react';
import { TextField } from '../../ui/controls/TextField';
import { useTranslation } from 'react-i18next';
import type { CorrectionRule } from '../../api/contracts';
import { Icon } from '../../components/Icon';
import { useMobileLayout } from '../../lib/useMobileLayout';
import { toUserFacingError } from '../../lib/userFacingError';
import { Button as Btn } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { Card } from '../../ui/layout/Card';
import { PageHeader } from '../../ui/layout/PageHeader';
import { useCorrectionRules } from './useCorrectionRules';

export function Corrections() {
  const { t } = useTranslation();
  const mobile = useMobileLayout();
  const patternInputRef = useRef<HTMLInputElement>(null);
  const {
    loading,
    busy,
    error,
    refresh,
    onlyLearnedRules,
    setOnlyLearnedRules,
    rulePatternDraft,
    setRulePatternDraft,
    ruleReplacementDraft,
    setRuleReplacementDraft,
    ruleMode,
    setRuleMode,
    onAddCorrectionRule,
    onRemoveCorrectionRule,
    onToggleCorrectionRule,
    onRemoveAllLearnedRules,
    learnedRuleCount,
    visibleRules,
  } = useCorrectionRules();

  return (
    <>
      <PageHeader title={t('vocab.corrections.title')} desc={t('vocab.corrections.tip')} />

      <Card>
        <div style={{ display: 'grid', gap: 10 }}>
          <div
            className="ol-grid-12"
            data-columns={mobile ? '1' : undefined}
            style={{ alignItems: 'center' }}
          >
            <TextField
              ref={patternInputRef}
              className="ol-col-5"
              value={rulePatternDraft}
              onChange={(e) => setRulePatternDraft(e.target.value)}
              placeholder={t(
                ruleMode === 'regex'
                  ? 'vocab.corrections.regexPatternPlaceholder'
                  : 'vocab.corrections.patternPlaceholder',
              )}
            />
            {!mobile && (
              <span
                className="ol-col-1"
                aria-hidden
                style={{ color: 'var(--ol-ink-4)', fontSize: 12, textAlign: 'center' }}
              >
                →
              </span>
            )}
            <TextField
              className="ol-col-4"
              value={ruleReplacementDraft}
              onChange={(e) => setRuleReplacementDraft(e.target.value)}
              placeholder={t(
                ruleMode === 'regex'
                  ? 'vocab.corrections.regexReplacementPlaceholder'
                  : 'vocab.corrections.replacementPlaceholder',
              )}
            />
            <Btn
              size="sm"
              variant="primary"
              className="ol-correction-add ol-col-2"
              onClick={() => void onAddCorrectionRule()}
              disabled={busy}
              style={mobile ? { justifySelf: 'start' } : undefined}
            >
              {t('common.add')}
            </Btn>
          </div>
          <label
            style={{
              display: 'inline-flex',
              alignItems: 'center',
              gap: 6,
              fontSize: 12,
              color: 'var(--ol-ink-3)',
            }}
          >
            <input
              type="checkbox"
              checked={ruleMode === 'regex'}
              onChange={(e) => setRuleMode(e.target.checked ? 'regex' : 'literal')}
            />
            {t('vocab.corrections.regexMode')}
            <span style={{ color: 'var(--ol-ink-4)' }}>
              {t('vocab.corrections.regexModeHint')}
            </span>
          </label>
          {learnedRuleCount > 0 && (
            <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
              <label
                style={{
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: 6,
                  fontSize: 12,
                  color: 'var(--ol-ink-3)',
                }}
              >
                <input
                  type="checkbox"
                  checked={onlyLearnedRules}
                  onChange={(e) => setOnlyLearnedRules(e.target.checked)}
                />
                {t('vocab.corrections.onlyLearned', { count: learnedRuleCount })}
              </label>
              <Btn size="sm" disabled={busy} onClick={() => void onRemoveAllLearnedRules()}>
                {t('vocab.corrections.removeAllLearned')}
              </Btn>
            </div>
          )}
          {error && (() => {
            const friendly = toUserFacingError(error, 'corrections');
            return (
              <EmptyState
                size="card"
                kind="failed"
                icon="circle-alert"
                title={friendly.title}
                details={friendly.details}
                primaryAction={{
                  label: t('emptyStates.tryAgain'),
                  onClick: () => void refresh(true),
                  retry: true,
                  loading,
                }}
              />
            );
          })()}
          <div
            style={{
              display: 'flex',
              flexWrap: 'wrap',
              gap: 8,
              minHeight: visibleRules.length ? undefined : 20,
            }}
          >
            {loading && (
              <div
                role="status"
                aria-busy="true"
                aria-label={t('common.loading')}
                style={{ display: 'flex', gap: 8, width: '100%' }}
              >
                <div className="ol-skeleton" aria-hidden="true" style={{ width: 120, height: 32, borderRadius: 'var(--ol-radius)' }} />
                <div className="ol-skeleton" aria-hidden="true" style={{ width: 148, height: 32, borderRadius: 'var(--ol-radius)' }} />
              </div>
            )}
            {!loading && !error && visibleRules.length === 0 && (
              <EmptyState
                size="card"
                kind="first-use"
                icon="arrow-left-right"
                title={t('emptyStates.firstUse.correctionsTitle')}
                primaryAction={{
                  label: t('emptyStates.firstUse.correctionsAdd'),
                  onClick: () => patternInputRef.current?.focus(),
                }}
              />
            )}
            {visibleRules.map((rule) => (
              <CorrectionRuleChip
                key={rule.id}
                rule={rule}
                onToggle={() => void onToggleCorrectionRule(rule)}
                onRemove={() => void onRemoveCorrectionRule(rule)}
              />
            ))}
          </div>
        </div>
      </Card>
    </>
  );
}

interface CorrectionRuleChipProps {
  rule: CorrectionRule;
  onToggle: () => void;
  onRemove: () => void;
}

function CorrectionRuleChip({ rule, onToggle, onRemove }: CorrectionRuleChipProps) {
  const { t } = useTranslation();
  const enabled = rule.enabled;
  return (
    <span
      style={{
        display: 'inline-flex',
        alignItems: 'center',
        gap: 6,
        padding: '5px 8px 5px 10px',
        borderRadius: 'var(--ol-radius)',
        border: '0.5px solid var(--ol-line-strong)',
        background: enabled ? 'var(--ol-surface)' : 'var(--ol-surface-2)',
        opacity: enabled ? 1 : 0.55,
        fontSize: 12,
        fontFamily: 'var(--ol-font-mono)',
      }}
    >
      <Btn
        variant="ghost"
        size="sm"
        onClick={onToggle}
        title={enabled ? t('vocab.corrections.tipDisabled') : t('vocab.corrections.tipEnabled')}
        style={{ fontFamily: 'inherit', paddingInline: 6 }}
      >
        {rule.pattern} → {rule.replacement}
      </Btn>
      {rule.mode === 'regex' && (
        <span
          title={t('vocab.corrections.regexModeHint')}
          style={{
            padding: '1px 5px',
            borderRadius: 'var(--ol-radius)',
            fontSize: 10,
            background: 'var(--ol-blue-soft)',
            color: 'var(--ol-ink-3)',
            fontFamily: 'inherit',
            letterSpacing: 0.2,
          }}
        >
          {t('vocab.corrections.regexBadge')}
        </span>
      )}
      {rule.source === 'learned' && (
        <span
          title={t('vocab.corrections.learnedTip')}
          style={{
            padding: '1px 5px',
            borderRadius: 'var(--ol-radius)',
            fontSize: 10,
            background: 'var(--ol-blue-soft)',
            color: 'var(--ol-ink-3)',
            fontFamily: 'inherit',
            letterSpacing: 0.2,
          }}
        >
          {t('vocab.corrections.learnedBadge')}
        </span>
      )}
      <Btn
        variant="ghost"
        size="sm"
        iconOnly
        onClick={onRemove}
        aria-label={t('vocab.corrections.removeAria')}
      >
        <Icon name="close" size={12} />
      </Btn>
    </span>
  );
}
