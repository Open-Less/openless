import type { AskReferenceInvalidated, AskTurnReference, AskTurnReferenceReply } from '../src/api/ask-turn-reference';
import { askReferenceLabels } from '../src/i18n/askTurnReference';

export type AskError = { code: string; message: string; reason?: string };
export type AttachmentKind = 'image' | 'pdf' | 'selection';

export type AttachmentInfo = {
  attachmentId: string;
  kind: AttachmentKind;
  displayName: string;
  state: 'processing' | 'ready' | 'error';
  pageCount?: number;
  sourceApp?: string;
  preview?:
    | { kind: 'image'; width: number; height: number; thumbnailAvailable: boolean }
    | { kind: 'selection'; text: string; hasMore: boolean };
  error?: AskError;
};

export type AttachmentPreview =
  | { kind: 'image'; mimeType: 'image/jpeg' | 'image/png'; dataBase64: string }
  | { kind: 'selection'; text: string };

export type SearchStatus =
  'idle' | 'disabled' | 'unsupported' | 'rejected' | 'snippet_only' | 'searching' | 'reading' | 'done' | 'no_results' | 'error' | 'cancelled';

export type AskSource = {
  sourceId: string;
  url: string;
  title: string;
  snippet?: string;
  providers?: string[];
  readStatus: 'not_attempted' | 'reading' | 'read' | 'not_relevant' | 'blocked' | 'failed' | 'cancelled';
};

export type AskOptions = {
  deepThinking: boolean;
};

export type SubmitAsk = {
  conversationId: string;
  clientRequestId: string;
  text: string;
  attachmentIds: string[];
  options: AskOptions;
};

export type AskFocus = { focusEpoch: number; focusRequest: number };

export type AskEditor = {
  conversationId: string;
  mountId: string;
  editorId: string;
  revision: number;
  editable: boolean;
  selectionStart: number;
  selectionEnd: number;
};

export type WorkingStatus = 'queued' | 'thinking' | 'writing' | 'compacting' | 'polishing';
export type TerminalStatus = 'completed' | 'cancelled' | 'failed';
export type AskMessage = { messageId: string; text: string };
export type AskRoute = 'answer' | 'selectionAnswer' | 'write' | 'edit' | 'clarify';

export type AskTool = {
  toolCallId: string;
  name: string;
  status: 'running' | 'completed' | 'failed' | 'cancelled';
  error?: AskError;
};

export type AskTurn = {
  clientRequestId?: string;
  tools?: AskTool[];
  turnId: string;
  userMessage: AskMessage;
  assistantMessage?: AskMessage;
  attachments: Pick<AttachmentInfo, 'attachmentId' | 'kind' | 'displayName'>[];
  deepThinking: boolean;
  status: WorkingStatus | TerminalStatus;
  searchStatus: SearchStatus;
  searchError?: AskError;
  sources: AskSource[];
  error?: AskError;
};

export type AskSnapshot = {
  conversationId: string;
  sequence: number;
  activeTurnId: string | null;
  turns: AskTurn[];
  attachments: AttachmentInfo[];
  turnReference: AskTurnReference | null;
  submission?: AskSubmission | null;
};

export type AskSubmission = {
  clientRequestId?: string;
  tools?: AskTool[];
  currentTurnId: string;
  route?: AskRoute | null;
  status: WorkingStatus | TerminalStatus;
  searchStatus: SearchStatus;
  searchError?: AskError | null;
  sources: AskSource[];
  resultText?: string | null;
  delivery?: 'pending' | 'written' | 'retained' | 'unknown' | null;
  copyStatus: 'notNeeded' | 'pending' | 'copied' | 'failed';
  error?: AskError | null;
};

export type AskEvent = { conversationId: string; clientRequestId?: string; sequence: number } & (
  | { type: 'submitted'; submission: AskSubmission; attachmentIds?: string[] }
  | { type: 'routeResolved'; turnId: string; route: AskRoute }
  | { type: 'delivery'; submission: AskSubmission }
  | { type: 'turnAccepted'; turn: AskTurn }
  | { type: 'answerDelta'; turnId: string; messageId: string; text: string }
  | { type: 'turnStatus'; turnId: string; status: WorkingStatus }
  | {
      type: 'searchChanged';
      turnId: string;
      toolCallId?: string;
      status: SearchStatus;
      sources?: AskSource[];
      error?: AskError;
    }
  | ({ type: 'toolChanged'; turnId: string } & AskTool)
  | { type: 'sourceChanged'; turnId: string; source: AskSource }
  | { type: 'usageChanged'; turnId: string }
  | { type: 'turnFinished'; turnId: string; status: TerminalStatus; text?: string | null; error?: AskError }
  | { type: 'attachmentChanged'; attachment: AttachmentInfo }
  | { type: 'attachmentRemoved'; attachmentId: string }
);

export type AskReplay = { events: AskEvent[]; latestSequence: number; truncated: boolean };
export type AskTheme = 'light' | 'dark' | 'system';

export type VoiceQaPhase = 'idle' | 'recognizing' | 'submitting' | 'error';

export type VoiceQaState = {
  phase: VoiceQaPhase;
  recordingId?: string;
  conversationId?: string | null;
  errorCode?: string;
  errorMessage?: string;
};

export type AskWindowEvent =
  | ({ type: 'activated' | 'sessionChanged'; conversationId?: string | null } & Partial<AskFocus>)
  | { type: 'hidden' }
  | { type: 'themeChanged'; themeMode: AskTheme }
  | { type: 'notice'; error: AskError }
  | { type: 'voiceQaState'; voiceQa: VoiceQaState }
  | ({ type: 'referenceInvalidated' } & AskReferenceInvalidated);
export type AskVoiceEvent = Omit<AskEditor, 'editable'> & {
  recordingId: string;
  focusEpoch: number;
} & ({ type: 'started' } | { type: 'cancelled' } | {
  type: 'failed'; stage: 'start' | 'processing';
} | { type: 'transcribed'; text: string });

export interface AskClient {
  current(): Promise<
    Partial<AskFocus> & {
      conversationId: string | null;
      themeMode?: AskTheme;
      platform?: string;
      notice?: AskError | null;
      voiceQa?: VoiceQaState | null;
    }
  >;
  newConversation(): Promise<{ conversationId: string }>;
  setTurnReference(conversationId: string, text: string): Promise<AskTurnReferenceReply>;
  revokeTurnReference(conversationId: string): Promise<void>;
  endConversation(conversationId: string): Promise<void>;
  snapshot(conversationId: string): Promise<AskSnapshot>;
  events(conversationId: string, afterSequence: number): Promise<AskReplay>;
  submit(request: SubmitAsk): Promise<{ turnId: string }>;
  cancel(conversationId: string, turnId: string): Promise<void>;
  addAttachment(conversationId: string): Promise<AttachmentInfo | null>;
  addDroppedImage(
    conversationId: string,
    displayName: string,
    dataBase64: string,
  ): Promise<AttachmentInfo>;
  removeAttachment(conversationId: string, attachmentId: string): Promise<void>;
  getAttachmentPreview(
    conversationId: string,
    attachmentId: string,
  ): Promise<AttachmentPreview | null>;
  openSource(conversationId: string, turnId: string, sourceId: string): Promise<void>;
  hide(): Promise<void>;
  cancelVoiceQa?(): Promise<void>;
  expandChat?(conversationId: string, turnId: string): Promise<void>;
  resizeWindow?(height: number): Promise<void>;
  syncEditor?(focus: AskFocus, editor: AskEditor): Promise<boolean>;
  acknowledgeVoice?(recordingId: string): Promise<boolean>;
  onEvent(handler: (event: AskEvent) => void): Promise<() => void>;
  onWindowEvent(handler: (event: AskWindowEvent) => void): Promise<() => void>;
  onVoiceEvent(handler: (event: AskVoiceEvent) => void): Promise<() => void>;
}

const REFERENCE_ERROR_CODES = {
  askReferenceEmpty: 'ASK-1501',
  askReferenceLimit: 'ASK-1502',
  askReferenceNewConversationRequired: 'ASK-1503',
  askReferenceUnavailable: 'ASK-1504',
  askSessionChanged: 'ASK-1505',
} as const;

const ERROR_CODES: Record<string, string> = {
  ...REFERENCE_ERROR_CODES,
  not_configured: 'ASK-1001',
  askModelNotConfigured: 'ASK-1001',
  busy: 'ASK-1002',
  invalid_argument: 'ASK-1003',
  unauthorized: 'ASK-1004',
  auth_failed: 'ASK-1004',
  rate_limited: 'ASK-1005',
  timeout: 'ASK-1006',
  network: 'ASK-1007',
  askImageUnsupported: 'ASK-1101',
  askDraftUnusable: 'ASK-1102',
  askAnswerUnusable: 'ASK-1102',
  askDraftReviewUnavailable: 'ASK-1103',
  askAnswerReviewUnavailable: 'ASK-1103',
  askDraftSearchUnavailable: 'ASK-1104',
  askSelectionUnavailable: 'ASK-1105',
  askSelectionRequired: 'ASK-1105',
  askIntentInvalid: 'ASK-1201',
  askIntentToolUnsupported: 'ASK-1202',
  askIntentTimeout: 'ASK-1203',
  askEntrySettingsUnavailable: 'ASK-1204',
  askIntentClarificationRequired: 'ASK-1205',
  askEmptyAnswer: 'ASK-1102',
  askEmptyModelOutput: 'ASK-1102',
  askContextLimit: 'ASK-1301',
  askCompactNotSmaller: 'ASK-1301',
  askContextDenied: 'ASK-1302',
  permission_denied: 'ASK-1302',
  askContextUnavailable: 'ASK-1303',
  askContextFailed: 'ASK-1303',
  askToolTimeout: 'ASK-1401',
  askToolLimit: 'ASK-1402',
  askToolFailed: 'ASK-1403',
  askSearchDisabled: 'ASK-1404',
  askPageBlocked: 'ASK-1405',
  askPageReadFailed: 'ASK-1405',
  askReleaseInvalidRepository: 'ASK-1406',
  askReleaseInvalidResponse: 'ASK-1406',
  askReleaseNetworkError: 'ASK-1406',
  askReleaseNotFound: 'ASK-1406',
  askReleaseRateLimited: 'ASK-1406',
  askReleaseRequestFailed: 'ASK-1406',
  askReleaseTooLarge: 'ASK-1406',
  'ask-connection': 'ASK-2001',
  'ask-voice': 'ASK-2002',
  askAsrFailed: 'ASK-2002',
  'ask-attachment': 'ASK-2003',
  'ask-source': 'ASK-2004',
  'ask-stop': 'ASK-2005',
  'ask-hide': 'ASK-2006',
  'ask-expand': 'ASK-2007',
  'ask-copy': 'ASK-2008',
  'ask-delivery': 'ASK-2009',
  empty_transcript: 'ASK-2010',
  askEmptySpeech: 'ASK-2010',
};

type LocalizedTriple = {
  zhHans: string;
  zhHant: string;
  en: string;
};

function pickLocalized(triple: LocalizedTriple, locale: string): string {
  if (/^zh-(TW|HK|MO|Hant)\b/i.test(locale)) return triple.zhHant;
  if (/^zh\b/i.test(locale)) return triple.zhHans;
  return triple.en;
}

const KNOWN_ERROR_LABELS: Record<string, LocalizedTriple> = {
  'ASK-1001': {
    zhHans: '未配置问答模型或 API 密钥',
    zhHant: '未設定問答模型或 API 金鑰',
    en: 'Model or API key is not configured',
  },
  'ASK-1004': {
    zhHans: 'API 密钥无效或无权限 (401)',
    zhHant: 'API 金鑰無效或無權限 (401)',
    en: 'API key is invalid or unauthorized',
  },
  'ASK-1005': {
    zhHans: '请求过于频繁，请稍后重试 (429)',
    zhHant: '請求過於頻繁，請稍後重試 (429)',
    en: 'Rate limited, please try again later',
  },
  'ASK-1006': {
    zhHans: '请求超时，请检查网络后重试',
    zhHant: '請求逾時，請檢查網路後重試',
    en: 'Request timed out',
  },
  'ASK-1007': {
    zhHans: '网络连接失败，请检查网络',
    zhHant: '網路連線失敗，請檢查網路',
    en: 'Network connection failed',
  },
  'ASK-1401': {
    zhHans: '联网搜索超时，未能验证实时信息',
    zhHant: '聯網搜尋逾時，未能驗證即時資訊',
    en: 'Web search timed out',
  },
  'ASK-1403': {
    zhHans: '联网搜索失败，无法验证实时信息',
    zhHant: '聯網搜尋失敗，無法驗證即時資訊',
    en: 'Web search failed to verify live information',
  },
  'ASK-1404': {
    zhHans: '联网搜索未开启，无法获取实时信息',
    zhHant: '聯網搜尋未開啟，無法取得即時資訊',
    en: 'Web search is disabled',
  },
  'ASK-2002': {
    zhHans: '语音识别失败，请检查录音或语音服务配置',
    zhHant: '語音辨識失敗，請檢查錄音或語音服務設定',
    en: 'Speech recognition failed',
  },
  'ASK-2010': {
    zhHans: '未检测到语音内容',
    zhHant: '未偵測到語音內容',
    en: 'No speech detected',
  },
};

function inferErrorCode(token: string): string | undefined {
  if (/empty[\s_-]?(transcript|speech)|no[\s_-]?speech/i.test(token)) return 'ASK-2010';
  if (/not[\s_-]?configured|missing[\s_-]?api[\s_-]?key/i.test(token)) return 'ASK-1001';
  if (/\b401\b|unauthoriz|invalid[\s_-]?api[\s_-]?key|auth[\s_-]?fail/i.test(token)) return 'ASK-1004';
  if (/\b429\b|rate[\s_-]?limit|too many requests/i.test(token)) return 'ASK-1005';
  if (/\btimeout\b|timed[\s_-]?out|deadline exceeded/i.test(token)) return 'ASK-1006';
  if (/\bnetwork\b|econnrefused|enotfound|\bdns\b|connection[\s_-]?(failed|reset|refused)|offline/i.test(token)) {
    return 'ASK-1007';
  }
  return undefined;
}

export function askErrorCode(error: unknown, operation?: string): string {
  if (typeof error === 'string') {
    if (Object.hasOwn(ERROR_CODES, error)) return ERROR_CODES[error];
    const inferred = inferErrorCode(error);
    if (inferred) return inferred;
  } else if (typeof error === 'object' && error !== null) {
    const { reason, code, message } = error as Partial<AskError>;
    for (const token of [reason, code, message]) {
      if (typeof token === 'string' && Object.hasOwn(ERROR_CODES, token)) return ERROR_CODES[token];
    }
    for (const token of [reason, code, message]) {
      if (typeof token === 'string') {
        const inferred = inferErrorCode(token);
        if (inferred) return inferred;
      }
    }
  }
  return (operation && ERROR_CODES[operation]) || 'ASK-0000';
}

export function askErrorLabel(code: string, locale = askLocale()): string {
  const resolved = Object.hasOwn(ERROR_CODES, code) ? ERROR_CODES[code] : code;
  const referenceError = Object.entries(REFERENCE_ERROR_CODES).find(([, value]) => value === resolved);
  if (referenceError) return askReferenceLabels(locale)[referenceError[0] as keyof typeof REFERENCE_ERROR_CODES];
  if (Object.hasOwn(KNOWN_ERROR_LABELS, resolved)) {
    return pickLocalized(KNOWN_ERROR_LABELS[resolved], locale);
  }
  const label = /^zh-(TW|HK|Hant)\b/i.test(locale) ? '出現了一點錯誤'
    : /^zh\b/i.test(locale) ? '出现了一点错误'
    : /^de\b/i.test(locale) ? 'Ein Fehler ist aufgetreten'
    : 'Something went wrong';
  return `${label} · ${resolved}`;
}

export function voiceQaStatusLabel(
  phase: Extract<VoiceQaPhase, 'recognizing' | 'submitting'>,
  locale = askLocale(),
): string {
  if (phase === 'recognizing') {
    return pickLocalized(
      { zhHans: '正在识别语音…', zhHant: '正在辨識語音…', en: 'Recognizing speech…' },
      locale,
    );
  }
  return pickLocalized(
    { zhHans: '正在提交问题…', zhHant: '正在提交問題…', en: 'Submitting question…' },
    locale,
  );
}

export function voiceQaErrorLabel(
  voiceQa: Pick<VoiceQaState, 'errorCode' | 'errorMessage'>,
  locale = askLocale(),
): string {
  const code = askErrorCode(
    { code: voiceQa.errorCode, message: voiceQa.errorMessage },
    'ask-voice',
  );
  if (code === 'ASK-2010') {
    return pickLocalized(
      {
        zhHans: '未检测到语音内容，请按 Fn + Space 重新提问',
        zhHant: '未偵測到語音內容，請按 Fn + Space 重新提問',
        en: 'No speech detected. Press Fn + Space to try again.',
      },
      locale,
    );
  }
  return askErrorLabel(code, locale);
}

export type TurnStatusState =
  | 'thinking'
  | 'researching'
  | 'analyzing'
  | 'writing'
  | 'done'
  | 'error';

export function searchStatusLabel(status: SearchStatus, locale = askLocale()): string {
  const labels: Record<SearchStatus, LocalizedTriple> = {
    idle: { zhHans: '未联网搜索', zhHant: '未聯網搜尋', en: 'Not searched' },
    disabled: { zhHans: '联网搜索未开启', zhHant: '聯網搜尋未開啟', en: 'Web Search is off' },
    unsupported: {
      zhHans: '当前模型不支持联网搜索',
      zhHant: '目前模型不支援聯網搜尋',
      en: 'Search is unsupported by this model',
    },
    rejected: {
      zhHans: '联网搜索请求被拒绝',
      zhHant: '聯網搜尋請求遭拒絕',
      en: 'Search call was not accepted',
    },
    snippet_only: {
      zhHans: '仅获取到搜索摘要',
      zhHant: '僅取得搜尋摘要',
      en: 'Only unverified snippets',
    },
    searching: {
      zhHans: '正在联网搜索…',
      zhHant: '正在聯網搜尋…',
      en: 'Websearch · Searching…',
    },
    reading: {
      zhHans: '正在阅读来源…',
      zhHant: '正在閱讀來源…',
      en: 'Websearch · Reading sources…',
    },
    done: { zhHans: '联网搜索完成', zhHant: '聯網搜尋完成', en: 'Search complete' },
    no_results: { zhHans: '未找到相关结果', zhHant: '未找到相關結果', en: 'No results' },
    error: { zhHans: '联网搜索失败', zhHant: '聯網搜尋失敗', en: 'Search failed' },
    cancelled: { zhHans: '搜索已停止', zhHant: '搜尋已停止', en: 'Search stopped' },
  };
  return pickLocalized(labels[status], locale);
}

export function sourceReadLabel(
  status: AskSource['readStatus'],
  locale = askLocale(),
): string {
  const labels: Record<AskSource['readStatus'], LocalizedTriple> = {
    not_attempted: { zhHans: '未打开', zhHant: '未開啟', en: 'Not opened' },
    reading: { zhHans: '阅读中', zhHant: '閱讀中', en: 'Reading' },
    read: { zhHans: '已阅读', zhHant: '已閱讀', en: 'Read' },
    not_relevant: { zhHans: '不相关', zhHant: '不相關', en: 'Not relevant' },
    blocked: { zhHans: '网页受限', zhHant: '網頁受限', en: 'Page blocked' },
    failed: { zhHans: '无法读取', zhHant: '無法讀取', en: 'Could not read' },
    cancelled: { zhHans: '已停止阅读', zhHant: '已停止閱讀', en: 'Reading stopped' },
  };
  return pickLocalized(labels[status], locale);
}

export function statusFor(
  turn: Pick<AskTurn, 'status' | 'searchStatus'> & { deepThinking?: boolean },
  locale = askLocale(),
): { state: TurnStatusState; label: string } {
  if (turn.status === 'failed') {
    return {
      state: 'error',
      label: pickLocalized({ zhHans: '回答失败', zhHant: '回答失敗', en: 'Failed' }, locale),
    };
  }
  if (turn.status === 'cancelled') {
    return {
      state: 'error',
      label: pickLocalized(
        { zhHans: '已取消', zhHant: '已取消', en: 'Stopped · Incomplete' },
        locale,
      ),
    };
  }
  if (turn.status === 'completed') {
    return {
      state: 'done',
      label: pickLocalized({ zhHans: '已完成', zhHant: '已完成', en: 'Done' }, locale),
    };
  }
  if (turn.searchStatus === 'searching') {
    return { state: 'researching', label: searchStatusLabel('searching', locale) };
  }
  if (turn.searchStatus === 'reading') {
    return { state: 'analyzing', label: searchStatusLabel('reading', locale) };
  }
  if (turn.status === 'writing') {
    return {
      state: 'writing',
      label: pickLocalized({ zhHans: '正在回答…', zhHant: '正在回答…', en: 'Writing' }, locale),
    };
  }
  if (turn.status === 'thinking' && turn.deepThinking) {
    return {
      state: 'thinking',
      label: pickLocalized(
        { zhHans: '深度思考中…', zhHant: '深度思考中…', en: 'Thinking deeply' },
        locale,
      ),
    };
  }
  return {
    state: 'thinking',
    label: pickLocalized({ zhHans: '正在思考…', zhHant: '正在思考…', en: 'Working' }, locale),
  };
}

export function hasSourcesOrSearch(turn: Pick<AskTurn, 'searchStatus' | 'sources'>): boolean {
  return turn.searchStatus !== 'idle' || turn.sources.length > 0;
}

export function searchNoteForTurn(
  turn: Pick<AskTurn, 'status' | 'searchStatus' | 'searchError'>,
  locale = askLocale(),
): string | null {
  if (turn.status === 'cancelled') return null;
  switch (turn.searchStatus) {
    case 'disabled':
      return pickLocalized(
        {
          zhHans: '联网搜索未开启，未能验证实时信息',
          zhHant: '聯網搜尋未開啟，未能驗證即時資訊',
          en: 'Web search is disabled; real-time information could not be verified.',
        },
        locale,
      );
    case 'error':
      return pickLocalized(
        {
          zhHans: '联网搜索失败，未能验证实时信息',
          zhHant: '聯網搜尋失敗，未能驗證即時資訊',
          en: 'Live web search was unavailable; real-time information could not be verified.',
        },
        locale,
      );
    case 'no_results':
      return pickLocalized(
        {
          zhHans: '联网搜索未找到相关结果，未能验证实时信息',
          zhHant: '聯網搜尋未找到相關結果，未能驗證即時資訊',
          en: 'Web search found no results; real-time information could not be verified.',
        },
        locale,
      );
    case 'snippet_only':
      return pickLocalized(
        {
          zhHans: '仅获取到搜索摘要，未能验证网页全文',
          zhHant: '僅取得搜尋摘要，未能驗證網頁全文',
          en: 'Only search snippets were available; full pages could not be verified.',
        },
        locale,
      );
    default:
      return null;
  }
}

export function errorMessage(error: unknown, _fallback?: string): string {
  return askErrorLabel(askErrorCode(error));
}

export function isAskReferenceUnavailable(error: unknown) {
  return askErrorCode(error) === REFERENCE_ERROR_CODES.askReferenceUnavailable;
}

export function requiresNewAskConversation(error: unknown) {
  return askErrorCode(error) === REFERENCE_ERROR_CODES.askReferenceNewConversationRequired;
}

export function askLocale() {
  let language = typeof navigator !== 'undefined' && navigator.language ? navigator.language : 'en-US';
  try {
    if (typeof window !== 'undefined') {
      const saved = window.localStorage.getItem('ol.locale');
      if (saved && saved !== 'system') language = saved;
    }
  } catch {}
  return language;
}

export function askIdleLabel(locale = askLocale()) {
  if (/^zh-(TW|HK|Hant)\b/i.test(locale)) return '問任何問題';
  const language = locale.toLowerCase().split('-')[0];
  return ({
    zh: '问任何问题', ja: '何でも聞いてください', ko: '무엇이든 물어보세요',
    de: 'Frag mich alles', es: 'Pregunta lo que quieras', fr: 'Posez toutes vos questions',
  } as Record<string, string>)[language] ?? 'Ask anything';
}

export function submissionErrorMessage(error?: AskError | null) {
  return error ? errorMessage(error) : undefined;
}

export function newRequestId(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) =>
    byte.toString(16).padStart(2, '0'),
  ).join('');
}

export function requestFingerprint({
  text,
  attachmentIds,
  options,
}: Omit<SubmitAsk, 'clientRequestId'>) {
  return JSON.stringify([text, attachmentIds, options.deepThinking]);
}
