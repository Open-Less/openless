import { AskNotice } from './notices';
import { motionCurve, motionDuration } from '../src/lib/motionTiming';
import { AiStatus } from '@/components/ui/ai-status';
import {
  AlertCircle,
  ArrowDown,
  ArrowUpRight,
  BookOpen,
  Check,
  Copy,
  Info,
  RotateCcw,
} from 'lucide-react';
import { AnimatePresence, motion, useReducedMotion } from 'motion/react';
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import {
  askErrorCode,
  askErrorLabel,
  askLocale,
  hasSourcesOrSearch,
  searchNoteForTurn,
  searchStatusLabel,
  sourceReadLabel,
  statusFor,
  type AskClient,
  type AskSubmission,
  type AskTurn,
  type AskTool,
} from './client';

export { hasSourcesOrSearch, searchNoteForTurn, statusFor } from './client';

const FADE =
  'linear-gradient(to bottom, transparent 0, rgba(0,0,0,0.04) 20px, rgba(0,0,0,0.15) 48px, rgba(0,0,0,0.35) 80px, rgba(0,0,0,0.6) 112px, rgba(0,0,0,0.85) 144px, black 176px, black calc(100% - 28px), transparent 100%)';

async function copyTextToClipboard(text: string): Promise<boolean> {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fall through to legacy selection copy fallback.
    }
  }
  if (typeof document === 'undefined') return false;
  try {
    const textarea = document.createElement('textarea');
    textarea.value = text;
    textarea.setAttribute('readonly', '');
    textarea.style.position = 'fixed';
    textarea.style.opacity = '0';
    textarea.style.pointerEvents = 'none';
    document.body.appendChild(textarea);
    textarea.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(textarea);
    return ok;
  } catch {
    return false;
  }
}

function conversationActionLabels(locale: string) {
  if (/^zh-(TW|HK|MO|Hant)\b/i.test(locale)) {
    return {
      copy: '複製',
      copied: '已複製',
      retry: '重試',
      jump: '跳到最新訊息',
    };
  }
  if (/^zh\b/i.test(locale)) {
    return {
      copy: '复制',
      copied: '已复制',
      retry: '重试',
      jump: '跳到最新消息',
    };
  }
  return {
    copy: 'Copy',
    copied: 'Copied',
    retry: 'Retry',
    jump: 'Jump to latest',
  };
}

function ToolActivity({ tools }: { tools?: AskTool[] }) {
  if (!tools?.length) return null;
  const chinese = /^zh\b/i.test(askLocale());
  const labels = chinese
    ? { running: '进行中', completed: '已完成', failed: '失败', cancelled: '已取消' }
    : { running: 'Running', completed: 'Completed', failed: 'Failed', cancelled: 'Cancelled' };
  const names: Record<string, string> = chinese
    ? { web_search: '联网搜索', calculator: '精确计算', read_context: '读取环境', read_page: '阅读网页', github_releases: '查询发布版本' }
    : { web_search: 'Web search', calculator: 'Calculate', read_context: 'Read context', read_page: 'Read page', github_releases: 'GitHub releases' };
  return <ul className="ask-tool-activity" aria-label={chinese ? '工具' : 'Tools'}>
    {tools.map((tool) => <li key={tool.toolCallId} data-tool-call-id={tool.toolCallId} data-status={tool.status}>
      <span>{names[tool.name] ?? tool.name}</span><span>{labels[tool.status]}</span>
    </li>)}
  </ul>;
}

export function ConversationLayout({
  expanded,
  turns,
  children,
  showSources,
  latestQuestion,
  onRetry,
  retryDisabled = false,
}: {
  expanded: boolean;
  turns: AskTurn[];
  children: ReactNode;
  showSources: (turnId: string) => void;
  latestQuestion?: string;
  onRetry?: (questionText: string) => void;
  retryDisabled?: boolean;
}) {
  const threadRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const copyTimer = useRef<number>();
  const [copiedTurnId, setCopiedTurnId] = useState<string>();
  const [jumpVisible, setJumpVisible] = useState(false);
  const reduced = useReducedMotion();
  const locale = askLocale();
  const labels = conversationActionLabels(locale);

  useEffect(() => {
    return () => {
      if (copyTimer.current !== undefined) window.clearTimeout(copyTimer.current);
    };
  }, []);

  const handleCopyAnswer = useCallback((turnId: string, text: string) => {
    void copyTextToClipboard(text).then((copied) => {
      if (!copied) return;
      setCopiedTurnId(turnId);
      if (copyTimer.current !== undefined) window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => {
        setCopiedTurnId((current) => (current === turnId ? undefined : current));
        copyTimer.current = undefined;
      }, 2000);
    });
  }, []);

  const refreshScroll = useCallback(() => {
    const thread = threadRef.current;
    if (!thread) return;
    if (follow.current) thread.scrollTop = thread.scrollHeight;
    setJumpVisible(!follow.current && thread.scrollHeight - thread.clientHeight - thread.scrollTop > 24);
  }, []);

  useLayoutEffect(() => {
    if (!expanded) {
      setJumpVisible(false);
      return;
    }
    follow.current = true;
    refreshScroll();
  }, [expanded, latestQuestion, refreshScroll]);

  const hasTurns = turns.length > 0;
  useEffect(() => {
    const thread = threadRef.current;
    const list = listRef.current;
    if (!expanded || !hasTurns || !thread || !list) return;
    const observer = new ResizeObserver(refreshScroll);
    observer.observe(thread);
    observer.observe(list);
    refreshScroll();
    return () => observer.disconnect();
  }, [expanded, hasTurns, refreshScroll]);

  return (
    <main className={expanded ? 'transcript-surface' : 'composer-surface'}>
      <div className="ask-layout-column">
        {expanded && turns.length > 0 && (
          <div
            ref={threadRef}
            className="ask-thread -mx-2 min-h-0 flex-1 overflow-y-auto px-2 pb-8 [scrollbar-width:none]"
            style={{ maskImage: FADE, WebkitMaskImage: FADE }}
            onScroll={(event) => {
              const thread = event.currentTarget;
              const atBottom = thread.scrollHeight - thread.scrollTop - thread.clientHeight <= 24;
              follow.current = atBottom;
              setJumpVisible(!atBottom);
            }}
          >
            <div ref={listRef} className="flex min-h-full flex-col justify-end gap-8 pt-40">
              {turns.map((turn) => {
                const { state, label } = statusFor(turn, locale);
                const answerText = turn.assistantMessage?.text ?? '';
                const canCopy = answerText.trim().length > 0 && turn.status !== 'writing';
                const canRetry =
                  Boolean(onRetry) &&
                  (turn.status === 'failed' || turn.status === 'cancelled') &&
                  turn.userMessage.text.trim().length > 0;
                const searchNote = searchNoteForTurn(turn, locale);
                const turnErrorText =
                  turn.status === 'failed'
                    ? askErrorLabel(askErrorCode(turn.error ?? turn.searchError), locale)
                    : null;
                const hasActions = turn.sources.length > 0 || canCopy || canRetry;
                const isCopied = copiedTurnId === turn.turnId;
                return (
                  <motion.article
                    key={turn.turnId}
                    initial={{ opacity: 0, y: reduced ? 0 : 12, filter: reduced ? 'none' : 'blur(4px)' }}
                    animate={{ opacity: 1, y: 0, filter: 'blur(0px)' }}
                    transition={{ duration: (reduced ? motionDuration.reduced : motionDuration.md) / 1000, ease: motionCurve.out }}
                    className="flex flex-col gap-3"
                  >
                    <div
                      className="flex flex-col items-end gap-1.5"
                      data-message-id={turn.userMessage.messageId}
                    >
                      <div className="user-bubble max-w-[80%] rounded-[20px] px-4 py-2.5 font-runde text-[15px] leading-6 whitespace-pre-wrap break-words">
                        {turn.userMessage.text && <p>{turn.userMessage.text}</p>}
                        {turn.attachments.length > 0 && (
                          <ul className="sent-attachments" aria-label="Sent attachments">
                            {turn.attachments.map((attachment) => (
                              <li key={attachment.attachmentId}>{attachment.displayName}</li>
                            ))}
                          </ul>
                        )}
                      </div>
                    </div>
                    <div className="flex flex-col gap-1.5">
                      <div style={{ minHeight: 24 }}>
                        <AiStatus state={state} label={label} />
                      </div>
                      <ToolActivity tools={turn.tools} />
                      <AnimatePresence initial={false}>
                        {turn.assistantMessage?.text && (
                          <motion.p
                            key={turn.assistantMessage.messageId}
                            data-message-id={turn.assistantMessage.messageId}
                            initial={reduced ? { opacity: 0 } : { opacity: 0, height: 0 }}
                            animate={{ opacity: 1, height: 'auto' }}
                            transition={{ duration: (reduced ? motionDuration.reduced : motionDuration.md) / 1000, ease: motionCurve.out }}
                            className="assistant-text font-runde text-[15px] leading-6 whitespace-pre-wrap break-words"
                          >
                            {turn.assistantMessage.text}
                          </motion.p>
                        )}
                      </AnimatePresence>

                      {turnErrorText && (
                        <div className="turn-error-callout" role="alert">
                          <AlertCircle size={14} aria-hidden="true" />
                          <span>{turnErrorText}</span>
                        </div>
                      )}

                      {searchNote && (
                        <p className="turn-search-note" role="status">
                          <Info size={13} aria-hidden="true" />
                          <span>{searchNote}</span>
                        </p>
                      )}

                      {hasActions && (
                        <div className="turn-actions">
                          {turn.sources.length > 0 && (
                            <button
                              className="text-button turn-sources"
                              type="button"
                              onClick={() => showSources(turn.turnId)}
                            >
                              {turn.sources.some((source) => source.readStatus === 'read')
                                ? `${turn.sources.filter((source) => source.readStatus === 'read').length} sources`
                                : 'Sources'}
                            </button>
                          )}
                          {canCopy && (
                            <button
                              type="button"
                              className="turn-action-btn"
                              data-copied={isCopied || undefined}
                              aria-label={isCopied ? labels.copied : labels.copy}
                              onClick={() => handleCopyAnswer(turn.turnId, answerText)}
                            >
                              {isCopied ? (
                                <Check size={13} aria-hidden="true" />
                              ) : (
                                <Copy size={13} aria-hidden="true" />
                              )}
                              <span>{isCopied ? labels.copied : labels.copy}</span>
                            </button>
                          )}
                          {canRetry && onRetry && (
                            <button
                              type="button"
                              className="turn-action-btn"
                              disabled={retryDisabled}
                              aria-label={labels.retry}
                              onClick={() => onRetry(turn.userMessage.text)}
                            >
                              <RotateCcw size={13} aria-hidden="true" />
                              <span>{labels.retry}</span>
                            </button>
                          )}
                        </div>
                      )}
                    </div>
                  </motion.article>
                );
              })}
            </div>
          </div>
        )}

        <div className="composer-content">
          {expanded && jumpVisible && (
            <button className="ask-jump-latest" type="button" onClick={(event) => {
              follow.current = true;
              event.currentTarget.parentElement
                ?.querySelector<HTMLTextAreaElement>('[data-slot="prompt-box-input"]')
                ?.focus({ preventScroll: true });
              refreshScroll();
            }}>
              <ArrowDown aria-hidden="true" size={14} />
              {labels.jump}
            </button>
          )}
          {children}
        </div>
      </div>
    </main>
  );
}

export function SubmissionResult({
  submission,
  active,
}: {
  submission: AskSubmission;
  active: boolean;
}) {
  const text = submission.resultText;
  const { state, label } = statusFor(submission, askLocale());
  const delivery =
    submission.delivery === 'written'
      ? submission.route === 'edit'
        ? 'Replaced in the original editor.'
        : 'Inserted in the original editor.'
      : submission.delivery === 'unknown'
        ? 'Check the original editor before pasting.'
        : submission.delivery === 'retained' && !submission.error
          ? 'Kept here because Ask could not write to the original editor.'
          : undefined;
  return (
    <section className="submission-result" aria-label="Ask result">
      {active && <AiStatus state={state} label={label} />}
      <AskNotice message={submission.copyStatus === 'failed' ? 'copy' : undefined} severity="warning" operation="ask-copy" />
      {delivery && <p role="status">{delivery}</p>}
      {submission.copyStatus === 'copied' && <p role="status">Copied to the clipboard.</p>}
      {!active && submission.status === 'cancelled' && <p role="status">Request stopped.</p>}
      {text && (submission.route === 'clarify' ? (
        <p className="result-text">{text}</p>
      ) : (
        <textarea key={submission.currentTurnId} className="result-text retained-result"
          aria-label="Retained result" defaultValue={text} rows={2} />
      ))}
    </section>
  );
}

export function Sources({
  client,
  conversationId,
  turns,
  openedTurnId,
  show,
  close,
}: {
  client: Pick<AskClient, 'openSource'>;
  conversationId: string;
  turns: Pick<AskTurn, 'turnId' | 'searchStatus' | 'sources'>[];
  openedTurnId: string | undefined;
  show: (turnId: string) => void;
  close: () => void;
}) {
  const locale = askLocale();
  const searched = turns.filter(hasSourcesOrSearch);
  const open = searched.find((turn) => turn.turnId === openedTurnId);
  const turn = open ?? searched[searched.length - 1];
  const [failure, setFailure] = useState<{ turnId: string; message: unknown }>();
  if (!turn) return null;
  const readable = turn.sources.filter((source) => source.readStatus === 'read').length;
  return (
    <div className="sources">
      <button
        className="sources-toggle"
        type="button"
        aria-expanded={Boolean(open)}
        aria-controls={open ? 'ask-sources' : undefined}
        onClick={() => {
          if (open) close();
          else show(turn.turnId);
        }}
      >
        <BookOpen size={15} aria-hidden="true" />
        Sources{readable ? ` · ${readable}` : ''}
      </button>
      {open && (
        <section id="ask-sources" aria-label="Web search sources" className="source-panel">
          <p role="status">{searchStatusLabel(open.searchStatus, locale)}</p>
          <AskNotice
            severity="warning"
            operation="ask-source"
            message={failure?.turnId === open.turnId ? failure.message : undefined}
          />
          <ul>
            {open.sources.map((source) => (
              <li key={source.sourceId}>
                <button
                  type="button"
                  className="source-item"
                  onClick={() => {
                    setFailure(undefined);
                    void client
                      .openSource(conversationId, open.turnId, source.sourceId)
                      .catch((cause) => {
                        setFailure({
                          turnId: open.turnId,
                          message: cause,
                        });
                      });
                  }}
                >
                  <strong>
                    {source.title || source.url} <ArrowUpRight size={13} aria-hidden="true" />
                  </strong>
                  <small>{source.url}</small>
                  {source.snippet && <span>{source.snippet}</span>}
                  <small>{sourceReadLabel(source.readStatus, locale)}</small>
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
