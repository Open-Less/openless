import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CorrectionRule, CorrectionRuleMode } from '../../api/contracts';
import { createDeletionBatch, IncompleteDeletion } from '../../api/deletion-batch';
import {
  addCorrectionRule,
  listCorrectionRules,
  removeCorrectionRule,
  setCorrectionRuleEnabled,
} from '../../api/corrections';
import { listenVocabularyChanges } from '../../api/vocabulary-events';
import { useInteraction } from '../../ui/overlays/InteractionProvider';

const numberToken = '{num}';
function supportedRule(pattern: string, replacement: string, mode: CorrectionRuleMode) {
  if (!pattern) return false;
  if (mode === 'regex') return true;
  const [prefix, suffix, ...more] = pattern.split(numberToken);
  if (more.length || (suffix === undefined && replacement.includes(numberToken))) return false;
  return suffix === undefined || Boolean(prefix || suffix);
}

const errorMessage = (error: unknown) => (error instanceof Error ? error.message : String(error));

export function useCorrectionRules() {
  const { t } = useTranslation();
  const { confirm, notify } = useInteraction('corrections');
  const [rules, setRules] = useState<CorrectionRule[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [onlyLearnedRules, setOnlyLearnedRules] = useState(false);
  const [rulePatternDraft, setRulePatternDraft] = useState('');
  const [ruleReplacementDraft, setRuleReplacementDraft] = useState('');
  const [ruleMode, setRuleMode] = useState<CorrectionRuleMode>('literal');
  const ruleModeRef = useRef(ruleMode);
  ruleModeRef.current = ruleMode;
  const writing = useRef(false);
  const writeGeneration = useRef(0);
  const deleteRequest = useRef(false);
  const request = useRef(0);
  const refresh = useCallback(
    async (withNotice = false) => {
      const id = ++request.current;
      try {
        const snapshot = await listCorrectionRules();
        if (id !== request.current) return;
        setRules(snapshot);
        setError(null);
        if (withNotice) {
          notify({ message: t('common.refreshed'), state: 'saved' });
        }
      } catch (error) {
        if (id !== request.current) return;
        setError(errorMessage(error));
        if (withNotice)
          notify({ message: t('common.operationFailed'), state: 'failed', durationMs: 3500 });
      } finally {
        if (id === request.current) setLoading(false);
      }
    },
    [notify, t],
  );
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | undefined;
    void listenVocabularyChanges(() => {
      if (!disposed && !writing.current) void refreshRef.current();
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else stop = unlisten;
      })
      .catch((error) => console.warn('[corrections] update listener failed', error))
      .finally(() => {
        if (!disposed) void refreshRef.current();
      });
    return () => {
      disposed = true;
      request.current++;
      stop?.();
    };
  }, []);

  const write = async (command: () => Promise<void>, success = t('common.saved')) => {
    if (writing.current) return;
    writing.current = true;
    const generation = ++writeGeneration.current;
    request.current++;
    setBusy(true);
    setError(null);
    let failure: string | null = null;
    try {
      await command();
      notify({ message: success, state: 'saved' });
    } catch (error) {
      failure = errorMessage(error);
      setError(failure);
    } finally {
      writing.current = false;
      setBusy(false);
      await refresh();
      if (failure && generation === writeGeneration.current) setError(failure);
    }
  };

  const onAddCorrectionRule = () => {
    const patternDraftAtSubmit = rulePatternDraft;
    const replacementDraftAtSubmit = ruleReplacementDraft;
    const mode = ruleMode;
    const pattern = mode === 'regex' ? patternDraftAtSubmit : patternDraftAtSubmit.trim();
    const replacement = mode === 'regex'
      ? replacementDraftAtSubmit
      : replacementDraftAtSubmit.trim();
    if (!pattern) return;
    if (!supportedRule(pattern, replacement, mode)) {
      setError(t('vocab.corrections.invalid'));
      return;
    }
    return write(async () => {
      await addCorrectionRule(pattern, replacement, mode);
      if (ruleModeRef.current !== mode) return;
      setRulePatternDraft((current: string) => (current === patternDraftAtSubmit ? '' : current));
      setRuleReplacementDraft((current: string) => (current === replacementDraftAtSubmit ? '' : current));
    });
  };

  const removeRules = async (targets: CorrectionRule[], allLearned: boolean) => {
    if (!targets.length || writing.current || deleteRequest.current) return;
    deleteRequest.current = true;
    const remove = createDeletionBatch(targets.map(({ id }) => id), removeCorrectionRule);
    try {
      await confirm({
        title: allLearned ? t('vocab.corrections.removeAllLearned') : t('vocab.corrections.removeAria'),
        description: t('vocab.corrections.deleteScope', {
          target: allLearned
            ? t('vocab.corrections.deleteLearnedTarget', { count: targets.length })
            : `${targets[0].pattern} → ${targets[0].replacement}`,
        }),
        confirmLabel: t('common.delete'),
        tone: 'danger',
        errorMessage: (error) => error instanceof IncompleteDeletion
          ? t('vocab.corrections.deleteIncomplete', { count: error.remaining })
          : t('common.operationFailed'),
        onConfirm: async () => {
          if (writing.current) throw new Error('A correction write is in progress');
          writing.current = true;
          writeGeneration.current++;
          request.current++;
          setBusy(true);
          setError(null);
          try {
            await remove((removed) => setRules((current) => current.filter(({ id }) => !removed.has(id))));
            notify({ state: 'deleted', message: t('vocab.corrections.deleted') });
          } finally {
            writing.current = false;
            setBusy(false);
            await refresh();
          }
        },
      });
    } finally {
      deleteRequest.current = false;
    }
  };

  const onRemoveCorrectionRule = (rule: CorrectionRule) => removeRules([rule], false);

  const onToggleCorrectionRule = (rule: CorrectionRule) =>
    write(() => setCorrectionRuleEnabled(rule.id, !rule.enabled));

  const learned = rules.filter((rule) => rule.source === 'learned');
  const onRemoveAllLearnedRules = () => removeRules(learned, true);
  return {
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
    learnedRuleCount: learned.length,
    visibleRules: onlyLearnedRules ? learned : rules,
  };
}
