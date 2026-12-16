import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { DictationSession, StylePack } from '../../api/contracts';
import type { Interaction } from '../../api/interaction';
import { Hint } from '../../components/Tooltip';
import { AssistantMarkdown } from '../../components/chat/markdown';
import { canRetranscribeHistoryEntry } from '../../lib/history-retranscribe';
import { formatHistoryTime } from '../../lib/localeFormat';
import { useReducedMotion } from '../../lib/motion';
import { getRuntimeOS } from '../../runtime/environment';
import { isDesktop } from '../../lib/platform';
import { useHotkeySettings } from '../../data/preferences';
import { Button as Btn } from '../../ui/controls/Button';
import { CopyIconButton } from '../../ui/controls/CopyIconButton';
import { BackButton } from '../../ui/controls/BackButton';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import { Card } from '../../ui/layout/Card';
import { Pill } from '../../ui/controls/Pill';
import { AudioRecordingPlayer } from './AudioRecordingPlayer';
import { HistoryActionMenu } from './HistoryActionMenu';
import { HistoryCopiedMaterials } from './HistoryCopiedMaterials';
import {
  HistoryViewTabs,
  type HistoryContentView,
  type HistoryViewTabOption,
} from './HistoryViewTabs';
import { RepolishPanel, type ActiveRepolishSummary } from './RepolishPanel';
import { formatHistoryTextWithReferences } from './copiedMaterials';
import { formatDuration, formatStepDuration, historyTitle, TRUNCATED_PILL_STYLE } from './presentation';
import { hasSelectionOriginal } from './selectionOriginals';
import { useHistoryEntryActions } from './useHistoryEntryActions';
import { useHistoryLearning } from './HistoryLearning';
import './history.css';

interface Props {
  item: DictationSession;
  mobile: boolean;
  onBack: () => void;
  quickNotesOnly: boolean;
  styleLabel: (entry: DictationSession) => string;
  allPacks: StylePack[] | null;
  packsError: string | null;
  confirm: Interaction['confirm'];
  notify: Interaction['notify'];
  openDialog: Interaction['openDialog'];
}

export function HistoryDetail({
  item,
  mobile,
  onBack,
  quickNotesOnly,
  styleLabel,
  allPacks,
  packsError,
  confirm,
  notify,
  openDialog,
}: Props) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage || i18n.language;
  const os = getRuntimeOS();
  const { prefs } = useHotkeySettings();
  const vocabulary = prefs?.vocabularyLearningEnabled === true;
  const expression = prefs?.expressionLearningEnabled === true;
  const openHistoryLearning = useHistoryLearning(item.id, { vocabulary, expression });
  const canLearn =
    isDesktop() && !quickNotesOnly && item.source === 'voice' &&
    item.errorCode == null && !item.translationActive && item.polishSource !== 'translation' &&
    Boolean(item.finalText.trim()) && (vocabulary || expression);
  const [contentView, setContentView] = useState<HistoryContentView>(
    !item.finalText && ['selection_polish', 'selection_voice_edit'].includes(item.source ?? '')
      ? 'raw'
      : 'polished',
  );
  const contentScroll = useRef<HTMLDivElement>(null);
  const [repolishOpen, setRepolishOpen] = useState(false);
  const [repolishRunKey, setRepolishRunKey] = useState(0);
  const [repolishSummary, setRepolishSummary] = useState<ActiveRepolishSummary | null>(null);
  const [retranscribeOpen, setRetranscribeOpen] = useState(false);
  const [playbackRequest, setPlaybackRequest] = useState(0);
  const [audioLoading, setAudioLoading] = useState(false);
  const {
    audioMissing,
    handleAudioMissing,
    actionError,
    retranscribeError,
    retranscribing,
    retranscriptionResult,
    copiedView,
    onCopy,
    onExportAudio,
    onShareAudio,
    onRetranscribe,
    onDelete,
    onChooseExportDirectory,
    onResetExportDirectory,
  } = useHistoryEntryActions(item, quickNotesOnly, confirm, notify);

  const hasRaw = Boolean(item.rawTranscript);
  const hasAvailableAudio = item.hasAudioRecording === true && !audioMissing;
  const canRetranscribe = canRetranscribeHistoryEntry(item) && !audioMissing;
  const isFailedEmpty = Boolean(
    item.errorCode &&
      item.errorCode !== 'qaSession' &&
      !item.finalText.trim() &&
      !item.rawTranscript.trim(),
  );
  const failedStatusTitle = (() => {
    switch (item.errorCode) {
      case 'recordingFailed':
        return t('history.failedStatus.recordingFailed');
      case 'emptyTranscript':
        return t('history.failedStatus.emptyTranscript');
      case 'transcribeFailed':
        return t('history.failedStatus.transcribeFailed');
      case 'polishFailed':
        return t('history.failedStatus.polishFailed');
      case 'insertFailed':
      case 'insertTargetChanged':
      case 'insertOutcomeUnknown':
        return t('history.failedStatus.insertFailed');
      case 'cancelled':
        return t('quickNote.cancelledTitle', 'Recording cancelled');
      case 'recording':
        return t('quickNote.recording', 'Recording…');
      default:
        return historyTitle(item, t, locale);
    }
  })();
  const canShowRepolish =
    repolishOpen &&
    Boolean(item.rawTranscript.trim() || quickNotesOnly) &&
    item.errorCode !== 'qaSession';
  const retranscribeText =
    retranscriptionResult?.sessionId === item.id ? retranscriptionResult.text : '';
  const canShowRetranscribe =
    retranscribeOpen || retranscribing || retranscriptionResult?.sessionId === item.id;
  const hasAsr = Boolean(item.asrProvider || item.asrMs != null);
  const hasPolish = Boolean(item.llmProvider || item.llmModel || item.polishMs != null);
  const polishSummaryLabel = isFailedEmpty
    ? historyTitle(item, t, locale)
    : ['selection_polish', 'selection_voice_edit', 'voice_edit'].includes(item.source ?? '')
      ? styleLabel(item)
      : `${t('history.stepPolish')} · ${styleLabel(item)}`;

  const viewTabs: HistoryViewTabOption[] = [];
  if (canShowRepolish) {
    viewTabs.push({
      value: 'repolish',
      label: repolishSummary?.tabLabel || t('history.repolish.pendingTab', '待确定'),
      title: repolishSummary?.title || t('history.repolish.title'),
    });
  }
  viewTabs.push({
    value: 'polished',
    label: polishSummaryLabel,
    title: polishSummaryLabel,
  });
  if (hasRaw) {
    viewTabs.push({
      value: 'raw',
      label: t('history.rawLabel', '原文'),
    });
  }
  if (canShowRetranscribe) {
    viewTabs.push({
      value: 'retranscribe',
      label: t('history.retranscribeTab', '转录'),
      title: t('history.retranscribe'),
    });
  }

  const activeView: HistoryContentView = viewTabs.some((tab) => tab.value === contentView)
    ? contentView
    : 'polished';
  const showingRaw = activeView === 'raw';
  const copyingSelectionOriginal = showingRaw && hasSelectionOriginal(item);
  const copyLabel = copyingSelectionOriginal ? t('history.copyOriginal') : t('common.copy');
  const activeCopied = copiedView === activeView;
  const activeCustomCopyText =
    activeView === 'repolish'
      ? (repolishSummary?.text ?? '')
      : activeView === 'retranscribe'
        ? retranscribeText
        : undefined;
  const canCopyActive =
    activeView === 'repolish'
      ? Boolean(repolishSummary?.text.trim())
      : activeView === 'retranscribe'
        ? Boolean(retranscribeText.trim())
        : activeView === 'raw'
          ? Boolean(item.rawTranscript.trim())
          : Boolean((item.finalText || item.rawTranscript).trim());

  useLayoutEffect(() => {
    if (contentScroll.current) contentScroll.current.scrollTop = 0;
  }, [activeView]);

  return (
    <Card
      padding={16}
      className="ol-history-detail-card ol-col-8"
      data-mobile={mobile || undefined}
    >
      {mobile && (
        <div style={{ marginBottom: 10, flexShrink: 0 }}>
          <BackButton onClick={onBack} label={t('history.backToList')} showLabel />
        </div>
      )}
      <div className="ol-history-detail-header">
        <div className="ol-history-detail-meta">
          <span className="ol-history-detail-time">
            {formatHistoryTime(item.createdAt, locale)}
          </span>
          <span style={{ display: 'flex', minWidth: 0 }}>
            <Pill size="sm" tone="outline" style={TRUNCATED_PILL_STYLE}>
              {styleLabel(item)}
            </Pill>
          </span>
          {item.pipelineMode === 'multimodal' && (
            <Pill size="sm" tone="blue">
              {t('history.multimodalPipeline')}
            </Pill>
          )}
          {/* "Recorded" prefix: distinct from the recognize/polish timings below —
              recording time happens before the key release and must not be summed with
              the pipeline steps (user feedback: "times don't add up"). */}
          <span className="ol-history-detail-recorded">
            {t('history.recorded', {
              duration: formatDuration(item.durationMs, t, locale),
            })}
          </span>
        </div>
        <HistoryActionMenu
          hasAudioRecording={hasAvailableAudio}
          audioLoading={audioLoading}
          showShare={os === 'android'}
          canRetranscribe={canRetranscribe}
          retranscribing={retranscribing}
          canRepolish={Boolean(item.rawTranscript.trim() || quickNotesOnly)}
          showSaveDirectory={quickNotesOnly && os !== 'android'}
          exportDirectory={prefs?.quickNoteExportDirectory ?? ''}
          onPlay={() => setPlaybackRequest((request) => request + 1)}
          onExport={() => void onExportAudio()}
          onShare={() => void onShareAudio()}
          onRetranscribe={() => {
            setRetranscribeOpen(true);
            setContentView('retranscribe');
            void onRetranscribe();
          }}
          onDelete={onDelete}
          onRepolish={() => {
            setRepolishOpen(true);
            setRepolishSummary(null);
            setRepolishRunKey((key) => key + 1);
            setContentView('repolish');
          }}
          onLearn={canLearn ? () => void openHistoryLearning() : undefined}
          onChooseSaveDirectory={() => void onChooseExportDirectory()}
          onResetSaveDirectory={() => void onResetExportDirectory()}
        />
      </div>
      {/* The key must carry a component prefix: RepolishPanel below is a sibling at the
          same level; if both used bare `item.id` the level would have duplicate keys.
          React only warns (no error), but reconcile fails to match the old fiber — every
          entry switch leaves a stale playback control in the DOM, and a long-open window
          can stack up a whole column of them. */}
      {actionError && (() => {
        const mapped = toUserFacingError(actionError, 'history');
        return (
          <EmptyState
            size="card"
            kind="failed"
            icon={mapped.isOffline ? 'wifi-off' : 'circle-alert'}
            title={mapped.title}
            details={mapped.details}
          />
        );
      })()}
      {item.hasAudioRecording && !audioMissing && (
        <div className="ol-history-detail-aux">
          <AudioRecordingPlayer
            sessionId={item.id}
            onMissing={handleAudioMissing}
            playRequest={playbackRequest}
            onLoadingChange={setAudioLoading}
            key={`audio-${item.id}`}
          />
        </div>
      )}
      {(hasAsr || hasPolish) && (
        <div
          className="ol-history-pipeline-row"
          data-single={hasAsr !== hasPolish ? 'true' : undefined}
        >
          {hasAsr && (
            <PipelineStepChip
              label={<Hint content={t('history.stepAsrHint')}>{t('history.stepAsr')}</Hint>}
              value={[item.asrProvider, item.asrModel].filter(Boolean).join(' · ')}
              duration={item.asrMs != null ? formatStepDuration(item.asrMs, t, locale) : ''}
            />
          )}
          {hasPolish && (
            <PipelineStepChip
              label={t('history.stepPolish')}
              value={[item.llmProvider, item.llmModel].filter(Boolean).join(' · ')}
              duration={item.polishMs != null ? formatStepDuration(item.polishMs, t, locale) : ''}
            />
          )}
        </div>
      )}
      <div className="ol-history-content-frame">
        <div className="ol-history-content-header">
          {viewTabs.length > 1 ? (
            <HistoryViewTabs
              label={t('history.showRaw', '查看原文')}
              value={activeView}
              onChange={setContentView}
              options={viewTabs}
            />
          ) : (
            <span style={{ display: 'flex', minWidth: 0 }}>
              <Pill size="sm" tone="blue" style={TRUNCATED_PILL_STYLE}>
                {polishSummaryLabel}
              </Pill>
            </span>
          )}
        </div>
        <div
          ref={contentScroll}
          className="ol-history-content-scroll ol-thinscroll"
          role={activeView === 'retranscribe' ? 'region' : undefined}
          aria-label={activeView === 'retranscribe' ? t('history.retranscribe') : undefined}
          tabIndex={0}
        >
          {/* Keep RepolishPanel mounted while open so switching horizontally to compare
              with Polished/Raw preserves its selected style and result. The `repolish-` key
              prefix distinguishes it from AudioRecordingPlayer's `audio-` key above. */}
          {canShowRepolish && (
            <div
              className="ol-history-content-pane ol-history-content-pane--fill"
              hidden={activeView !== 'repolish'}
            >
              <RepolishPanel
                session={item}
                mobile={mobile}
                allPacks={allPacks}
                packsError={packsError}
                persistOnApply={quickNotesOnly}
                onActiveResultChange={setRepolishSummary}
                key={`repolish-${item.id}-${repolishRunKey}`}
              />
            </div>
          )}
          {activeView === 'raw' && (
            <div className="ol-history-content-pane ol-history-content-pane--raw">
              <p className="ol-history-raw-text">{item.rawTranscript || t('history.rawEmpty')}</p>
            </div>
          )}
          {activeView === 'polished' && (
            isFailedEmpty ? (
              <div className="ol-history-content-pane ol-history-content-pane--fill">
                <div className="ol-history-tab-center">
                  <EmptyState
                    size="page"
                    kind={
                      item.errorCode === 'cancelled' || item.errorCode === 'recording'
                        ? 'first-use'
                        : 'failed'
                    }
                    icon={
                      item.errorCode === 'cancelled' || item.errorCode === 'recording'
                        ? 'mic'
                        : 'circle-alert'
                    }
                    title={failedStatusTitle}
                    description={
                      hasAvailableAudio && canRetranscribe
                        ? t('history.audioRetranscribeHint')
                        : hasAvailableAudio
                          ? t('history.audioPlayableHint')
                          : item.errorCode === 'recording'
                            ? undefined
                            : t('history.audioUnavailableHint')
                    }
                    primaryAction={
                      canRetranscribe
                        ? {
                            label: retranscribing
                              ? t('history.retranscribing')
                              : t('history.retranscribe'),
                            variant: 'blue',
                            retry: true,
                            loading: retranscribing,
                            onClick: () => {
                              setRetranscribeOpen(true);
                              setContentView('retranscribe');
                              void onRetranscribe();
                            },
                          }
                        : hasAvailableAudio
                          ? {
                              label: audioLoading
                                ? t('history.audioLoading')
                                : t('history.playRecording'),
                              icon: 'play',
                              disabled: audioLoading,
                              onClick: () => setPlaybackRequest((request) => request + 1),
                            }
                          : undefined
                    }
                    secondaryAction={
                      canRetranscribe && hasAvailableAudio
                        ? {
                            label: audioLoading
                              ? t('history.audioLoading')
                              : t('history.playRecording'),
                            icon: 'play',
                            disabled: audioLoading,
                            onClick: () => setPlaybackRequest((request) => request + 1),
                          }
                        : undefined
                    }
                  />
                </div>
              </div>
            ) : (
              <div className="ol-history-content-pane">
                <AssistantMarkdown
                  markdown={
                    formatHistoryTextWithReferences(
                      item.finalText ||
                        item.rawTranscript ||
                        t('quickNote.noTranscript', 'No transcript yet.'),
                      item.references,
                      locale,
                      t,
                    )
                  }
                />
              </div>
            )
          )}
          {activeView === 'retranscribe' && (
            <div className="ol-history-content-pane ol-history-content-pane--fill">
              {retranscribing ? (
                <div className="ol-history-tab-center">
                  <span className="ol-history-retranscribe-status">
                    {t('history.retranscribing')}
                  </span>
                </div>
              ) : retranscribeText ? (
                <div className="ol-history-retranscribe-pane">
                  <AssistantMarkdown
                    markdown={retranscribeText.trim() || t('history.repolish.empty')}
                  />
                </div>
              ) : (
                <div className="ol-history-tab-center">
                  {(retranscribeError || audioMissing) && (
                    <div className="ol-history-tab-error">
                      <EmptyState
                        size="row"
                        kind="failed"
                        title={
                          retranscribeError ||
                          t('history.retranscribeFailed', {
                            err: t('history.retranscribeErrors.Missing'),
                          })
                        }
                      />
                    </div>
                  )}
                  {canRetranscribe && (
                    <Btn
                      icon="refresh"
                      variant="primary"
                      size="md"
                      onClick={() => void onRetranscribe()}
                    >
                      {t('history.retranscribe')}
                    </Btn>
                  )}
                </div>
              )}
            </div>
          )}
          {(activeView === 'polished' || activeView === 'raw') &&
            item.references &&
            item.references.length > 0 && (
              <HistoryCopiedMaterials
                sessionId={item.id}
                references={item.references}
                locale={locale}
                confirm={confirm}
                notify={notify}
                openDialog={openDialog}
              />
            )}
        </div>
        <div className="ol-history-content-footer">
          <CopyIconButton
            className="ol-history-copy-btn"
            copied={activeCopied}
            disabled={!canCopyActive}
            label={copyLabel}
            onClick={() => void onCopy(activeView, activeCustomCopyText)}
          />
        </div>
      </div>
    </Card>
  );
}

function PipelineStepChip({
  label,
  value,
  duration,
}: {
  label: ReactNode;
  value: string;
  duration: string;
}) {
  return (
    <div className="ol-history-pipeline-chip">
      <span className="ol-history-pipeline-label">{label}</span>
      <OverflowMarqueeText text={value || '—'} />
      {duration && <span className="ol-history-pipeline-duration">{duration}</span>}
    </div>
  );
}

function OverflowMarqueeText({ text }: { text: string }) {
  const reduced = useReducedMotion();
  const viewportRef = useRef<HTMLSpanElement>(null);
  const stripRef = useRef<HTMLSpanElement>(null);
  const textRef = useRef<HTMLSpanElement>(null);
  const [paused, setPaused] = useState(false);

  useLayoutEffect(() => {
    const viewport = viewportRef.current;
    const track = stripRef.current;
    const measureNode = textRef.current;
    if (!viewport || !track || !measureNode || reduced || typeof track.animate !== 'function') {
      if (viewport) delete viewport.dataset.scrolling;
      return;
    }

    let animation: Animation | undefined;
    let lastWidth = -1;
    let lastViewport = -1;
    const reset = () => {
      animation?.cancel();
      animation = undefined;
      delete viewport.dataset.scrolling;
    };
    const sync = () => {
      const textWidth = measureNode.offsetWidth;
      const boxWidth = viewport.clientWidth;
      if (textWidth <= boxWidth + 1 || boxWidth === 0) {
        lastWidth = -1;
        lastViewport = -1;
        reset();
        return;
      }
      if (textWidth === lastWidth && boxWidth === lastViewport && animation) return;
      lastWidth = textWidth;
      lastViewport = boxWidth;
      animation?.cancel();
      viewport.dataset.scrolling = '';
      const gap = parseFloat(getComputedStyle(track).columnGap) || 0;
      const sign = getComputedStyle(viewport).direction === 'rtl' ? 1 : -1;
      const end = `translateX(calc(${sign * 50}% + ${(sign * gap) / 2}px))`;
      animation = track.animate([{ transform: 'translateX(0px)' }, { transform: end }], {
        duration: Math.max(3200, ((textWidth + gap) / 42) * 1000),
        iterations: Infinity,
        easing: 'linear',
      });
      if (paused) animation.pause();
    };
    sync();
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(sync) : undefined;
    observer?.observe(viewport);
    observer?.observe(measureNode);
    return () => {
      observer?.disconnect();
      reset();
    };
  }, [text, reduced]);

  useLayoutEffect(() => {
    const track = stripRef.current;
    if (!track || typeof track.getAnimations !== 'function') return;
    for (const animation of track.getAnimations()) {
      if (paused) animation.pause();
      else animation.play();
    }
  }, [paused]);

  return (
    <span
      ref={viewportRef}
      className="ol-history-marquee"
      title={text}
      onPointerEnter={() => setPaused(true)}
      onPointerLeave={() => setPaused(false)}
    >
      <span ref={stripRef} className="ol-history-marquee-strip">
        <span ref={textRef} className="ol-history-marquee-text">
          {text}
        </span>
        <span className="ol-history-marquee-copy" aria-hidden="true" data-text={text} />
      </span>
    </span>
  );
}
