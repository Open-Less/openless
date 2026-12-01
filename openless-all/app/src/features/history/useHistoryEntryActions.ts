import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { DictationSession } from '../../api/contracts';
import type { Interaction } from '../../api/interaction';
import { copyTextToClipboard, selectDirectory, shareFiles } from '../../api/files';
import {
  deleteHistoryEntry,
  exportAudioRecording,
  readAudioRecording,
  retranscribeRecording,
} from '../../api/history';
import { historyStore } from '../../data/history';
import { useHotkeySettings } from '../../data/preferences';
import {
  canRetranscribeHistoryEntry,
  retranscriptionErrorKey,
} from '../../lib/history-retranscribe';
import { getRuntimeOS } from '../../runtime/environment';
import { audioBytes, recordingFileName } from './audio';
import { formatHistoryTextWithReferences } from './copiedMaterials';
import type { HistoryContentView } from './HistoryViewTabs';
import { errorMessage, historyTitle, isUserCancelled } from './presentation';

export function useHistoryEntryActions(
  item: DictationSession,
  quickNotesOnly: boolean,
  confirm: Interaction['confirm'],
  notify: Interaction['notify'],
) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage || i18n.language;
  const { prefs, updatePrefs } = useHotkeySettings();
  const [actionError, setActionError] = useState<string | null>(null);
  const [retranscribeError, setRetranscribeError] = useState<string | null>(null);
  const [audioMissing, setAudioMissing] = useState(false);
  const [retranscribing, setRetranscribing] = useState(false);
  const [retranscriptionResult, setRetranscriptionResult] = useState<{
    sessionId: string;
    text: string;
  } | null>(null);
  const [copiedView, setCopiedView] = useState<HistoryContentView | null>(null);
  const copyTimers = useRef(new Map<HistoryContentView, number>());
  const active = useRef(false);
  const writing = useRef(false);
  const transcribing = useRef(false);

  useEffect(() => {
    active.current = true;
    const timers = copyTimers.current;
    return () => {
      active.current = false;
      for (const timer of timers.values()) window.clearTimeout(timer);
      timers.clear();
    };
  }, []);

  const handleAudioMissing = useCallback(() => setAudioMissing(true), []);
  const reportAudioError = (
    error: unknown,
    translation: 'history.exportFailed',
  ) => {
    const message = errorMessage(error);
    if (isUserCancelled(message)) return;
    if (message.includes('not found')) {
      setAudioMissing(true);
      return;
    }
    setActionError(
      message === 'recording export failed'
        ? t('history.exportError')
        : t(translation, { err: message }),
    );
  };

  const onDelete = async () => {
    if (writing.current) return;
    writing.current = true;
    try {
      await confirm({
        title: t('common.delete'),
        description: t('history.confirmDeleteLocal'),
        confirmLabel: t('common.delete'),
        icon: 'trash',
        tone: 'danger',
        errorMessage: t('history.deleteFailed', { err: t('common.operationFailed') }),
        onConfirm: async () => {
          setActionError(null);
          await deleteHistoryEntry(item.id);
          await historyStore.refreshRecords();
          notify({
            message: t('history.deleted'),
            state: 'deleted',
          });
        },
      });
    } finally {
      writing.current = false;
    }
  };

  const onCopy = async (view: HistoryContentView, customText?: string) => {
    try {
      const text =
        view === 'repolish' || view === 'retranscribe'
          ? (customText ?? '')
          : view === 'raw' || !item.finalText.trim()
            ? item.rawTranscript
            : formatHistoryTextWithReferences(item.finalText, item.references, locale, t);
      if (!text.trim()) return;
      await copyTextToClipboard(text);
      if (!active.current) return;
      setActionError(null);
      setCopiedView(view);
      window.clearTimeout(copyTimers.current.get(view));
      copyTimers.current.set(
        view,
        window.setTimeout(() => {
          copyTimers.current.delete(view);
          setCopiedView((current) => (current === view ? null : current));
        }, 1500),
      );
    } catch (error) {
      setActionError(t('history.copyFailed', { err: errorMessage(error) }));
    }
  };

  const onExportAudio = async () => {
    if (!item.hasAudioRecording) return;
    try {
      await exportAudioRecording(item.id);
      setActionError(null);
    } catch (error) {
      reportAudioError(error, 'history.exportFailed');
    }
  };

  const onShareAudio = async () => {
    if (!item.hasAudioRecording) return;
    try {
      const bytes = audioBytes(await readAudioRecording(item.id));
      const file = new File([bytes], recordingFileName(item.id), { type: 'audio/wav' });
      if (!(await shareFiles(historyTitle(item, t), [file]))) await onExportAudio();
    } catch (error) {
      reportAudioError(error, 'history.exportFailed');
    }
  };

  const onChooseExportDirectory = async () => {
    if (!quickNotesOnly || !prefs || getRuntimeOS() === 'android') return;
    try {
      const picked = await selectDirectory({
        title: t('history.chooseSaveDirectory', 'Choose a transcript export directory'),
        prompt: {
          label: t('history.saveDirectoryPrompt', 'Enter a transcript export directory'),
          value: prefs.quickNoteExportDirectory,
        },
      });
      const directory = picked?.trim();
      if (!directory) return;
      await updatePrefs((current) => ({ ...current, quickNoteExportDirectory: directory }));
      setActionError(null);
    } catch (error) {
      setActionError(t('history.saveDirectoryFailed', { err: errorMessage(error) }));
    }
  };

  const onResetExportDirectory = async () => {
    if (!prefs?.quickNoteExportDirectory) return;
    try {
      await updatePrefs((current) => ({ ...current, quickNoteExportDirectory: '' }));
      setActionError(null);
    } catch (error) {
      setActionError(t('history.saveDirectoryFailed', { err: errorMessage(error) }));
    }
  };

  const onRetranscribe = async () => {
    if (!canRetranscribeHistoryEntry(item) || transcribing.current) return;
    transcribing.current = true;
    setRetranscribing(true);
    setRetranscriptionResult(null);
    setRetranscribeError(null);
    setActionError(null);
    try {
      const result = await retranscribeRecording(item.id);
      setRetranscriptionResult({ sessionId: item.id, text: result.text });
    } catch (error) {
      if (active.current) {
        const message = errorMessage(error);
        const reasonKey = retranscriptionErrorKey(message);
        if (reasonKey === 'history.retranscribeErrors.Missing') setAudioMissing(true);
        if (!isUserCancelled(message)) {
          const failureMessage = t('history.retranscribeFailed', { err: t(reasonKey) });
          setRetranscribeError(failureMessage);
          notify({
            state: 'failed',
            message: failureMessage,
          });
        }
      }
    } finally {
      transcribing.current = false;
      setRetranscribing(false);
    }
  };

  const clearRetranscription = useCallback(() => {
    setRetranscriptionResult(null);
    setRetranscribeError(null);
  }, []);

  return {
    actionError,
    retranscribeError,
    audioMissing,
    handleAudioMissing,
    retranscribing,
    retranscriptionResult,
    clearRetranscription,
    copiedView,
    onCopy,
    onDelete,
    onExportAudio,
    onShareAudio,
    onRetranscribe,
    onChooseExportDirectory,
    onResetExportDirectory,
  };
}
