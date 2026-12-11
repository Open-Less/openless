import {
  askErrorCode,
  askErrorLabel,
  hasSourcesOrSearch,
  searchNoteForTurn,
  statusFor,
  voiceQaErrorLabel,
  voiceQaStatusLabel,
  type AskClient,
  type AskEvent,
  type AskSnapshot,
  type AskSource,
  type AskSubmission,
  type AskTurn,
} from '../../ask-window/client';
import {
  applyEvent,
  connectAskFeed,
  resolveAutoExpandTurn,
  shouldAutoExpandChat,
} from '../../ask-window/feed';

function assertOk<T>(value: T, message = 'Expected truthy value'): asserts value is NonNullable<T> {
  if (!value) {
    throw new Error(message);
  }
}

function assertEqual<T>(actual: T, expected: T, message?: string) {
  if (actual !== expected) {
    throw new Error(
      `${message ?? 'Assertion failed'}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`,
    );
  }
}

function assertDeepEqual<T>(actual: T, expected: T, message?: string) {
  const actualJson = JSON.stringify(actual);
  const expectedJson = JSON.stringify(expected);
  if (actualJson !== expectedJson) {
    throw new Error(
      `${message ?? 'Deep equality failed'}: expected ${expectedJson}, got ${actualJson}`,
    );
  }
}

function makeSnapshot(overrides: Partial<AskSnapshot> = {}): AskSnapshot {
  return {
    conversationId: 'conv-voice-1',
    sequence: 0,
    activeTurnId: null,
    turns: [],
    attachments: [],
    turnReference: null,
    submission: null,
    ...overrides,
  };
}

function makeSubmission(overrides: Partial<AskSubmission> = {}): AskSubmission {
  return {
    currentTurnId: 'turn-1',
    route: null,
    status: 'queued',
    searchStatus: 'idle',
    sources: [],
    copyStatus: 'notNeeded',
    ...overrides,
  };
}

function makeTurn(overrides: Partial<AskTurn> = {}): AskTurn {
  return {
    turnId: 'turn-1',
    userMessage: { messageId: 'u-1', text: '北京今天天气怎么样？' },
    attachments: [],
    deepThinking: false,
    status: 'thinking',
    searchStatus: 'idle',
    sources: [],
    ...overrides,
  };
}

function mustApply(snapshot: AskSnapshot, event: AskEvent): AskSnapshot {
  const next = applyEvent(snapshot, event);
  assertOk(next, `Expected event ${event.type} (seq ${event.sequence}) to apply`);
  return next;
}

function flushMicrotasks(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

async function runTests() {
  // 1. feed.ts applyEvent: full Voice Q&A turn + web search + streaming + completion
  {
    let state = makeSnapshot({ conversationId: 'conv-1', sequence: 0 });

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 1,
      type: 'submitted',
      submission: makeSubmission({ currentTurnId: 't1', status: 'queued' }),
    });
    assertEqual(state.activeTurnId, 't1');
    assertEqual(state.submission?.currentTurnId, 't1');

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 2,
      type: 'routeResolved',
      turnId: 't1',
      route: 'answer',
    });
    assertEqual(state.submission?.route, 'answer');

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 3,
      type: 'turnAccepted',
      turn: makeTurn({ turnId: 't1', status: 'thinking', searchStatus: 'idle' }),
    });
    assertEqual(state.turns.length, 1);
    assertEqual(state.turns[0].turnId, 't1');

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 4,
      type: 'searchChanged',
      turnId: 't1',
      status: 'searching',
    });
    assertEqual(state.turns[0].searchStatus, 'searching');
    assertEqual(state.submission?.searchStatus, 'searching');

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 5,
      type: 'searchChanged',
      turnId: 't1',
      status: 'reading',
    });
    assertEqual(state.turns[0].searchStatus, 'reading');

    const source: AskSource = {
      sourceId: 'src-1',
      url: 'https://example.com/weather',
      title: 'Beijing Weather',
      snippet: 'Sunny 22°C',
      readStatus: 'read',
    };
    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 6,
      type: 'sourceChanged',
      turnId: 't1',
      source,
    });
    assertEqual(state.turns[0].sources.length, 1);
    assertEqual(state.turns[0].sources[0].title, 'Beijing Weather');

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 7,
      type: 'searchChanged',
      turnId: 't1',
      status: 'done',
    });
    assertEqual(state.turns[0].searchStatus, 'done');

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 8,
      type: 'answerDelta',
      turnId: 't1',
      messageId: 'a-1',
      text: '今天北京晴，',
    });
    assertEqual(state.turns[0].status, 'writing');
    assertEqual(state.turns[0].assistantMessage?.text, '今天北京晴，');

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 9,
      type: 'answerDelta',
      turnId: 't1',
      messageId: 'a-1',
      text: '气温 22°C。',
    });
    assertEqual(state.turns[0].assistantMessage?.text, '今天北京晴，气温 22°C。');

    state = mustApply(state, {
      conversationId: 'conv-1',
      sequence: 10,
      type: 'turnFinished',
      turnId: 't1',
      status: 'completed',
      text: '今天北京晴，气温 22°C。',
    });
    assertEqual(state.activeTurnId, null);
    assertEqual(state.turns[0].status, 'completed');
    assertEqual(state.turns[0].assistantMessage?.text, '今天北京晴，气温 22°C。');
  }

  // 2. feed.ts applyEvent: searchChanged disabled / error / no_results sets searchStatus & searchError
  for (const [status, error] of [
    ['disabled', { code: 'askSearchDisabled', message: 'disabled' }],
    ['error', { code: 'askToolFailed', message: 'search upstream error' }],
    ['no_results', undefined],
  ] as const) {
    const initial = makeSnapshot({
      conversationId: 'conv-search',
      sequence: 3,
      activeTurnId: 't-s',
      submission: makeSubmission({ currentTurnId: 't-s', route: 'answer', status: 'thinking' }),
      turns: [makeTurn({ turnId: 't-s', status: 'thinking', searchStatus: 'searching' })],
    });
    const next = mustApply(initial, {
      conversationId: 'conv-search',
      sequence: 4,
      type: 'searchChanged',
      turnId: 't-s',
      status,
      error,
    });
    assertEqual(next.turns[0].searchStatus, status);
    assertDeepEqual(next.turns[0].searchError, error);
    assertEqual(next.submission?.searchStatus, status);
    assertDeepEqual(next.submission?.searchError, error);
  }

  // 3. feed.ts applyEvent: stale events from a different conversationId are ignored
  {
    const initial = makeSnapshot({
      conversationId: 'conv-current',
      sequence: 2,
      activeTurnId: 't-cur',
      turns: [makeTurn({ turnId: 't-cur', status: 'thinking' })],
    });
    const unchanged = applyEvent(initial, {
      conversationId: 'conv-stale',
      sequence: 3,
      type: 'answerDelta',
      turnId: 't-cur',
      messageId: 'a-stale',
      text: 'stale leak',
    });
    assertEqual(unchanged, initial);
    assertEqual(unchanged?.turns[0].assistantMessage, undefined);
  }

  // 4. feed.ts connectAskFeed: cold-start safety (early out-of-order events buffered & drained after snapshot)
  //    plus session isolation (events from other conversationId discarded)
  {
    let emitEvent: ((event: AskEvent) => void) | undefined;
    let resolveSnapshot: ((snap: AskSnapshot) => void) | undefined;
    const published: (AskSnapshot | null)[] = [];
    const errors: unknown[] = [];

    const mockClient: Pick<AskClient, 'current' | 'snapshot' | 'events' | 'onEvent'> = {
      async onEvent(handler) {
        emitEvent = handler;
        return () => {
          emitEvent = undefined;
        };
      },
      async current() {
        return { conversationId: 'conv-cold' };
      },
      snapshot() {
        return new Promise<AskSnapshot>((resolve) => {
          resolveSnapshot = resolve;
        });
      },
      async events() {
        return { events: [], latestSequence: 3, truncated: false };
      },
    };

    const feed = connectAskFeed(
      mockClient,
      (snap) => published.push(snap),
      (err) => errors.push(err),
    );
    await flushMicrotasks();
    assertOk(emitEvent, 'onEvent listener should be registered before snapshot resolves');
    assertOk(resolveSnapshot, 'snapshot request should be in flight');

    // Emit out-of-order early events AND a stale event from another conversation before snapshot arrives
    emitEvent({
      conversationId: 'conv-other',
      sequence: 2,
      type: 'answerDelta',
      turnId: 't-cold',
      messageId: 'a-other',
      text: 'WRONG SESSION',
    });
    emitEvent({
      conversationId: 'conv-cold',
      sequence: 3,
      type: 'answerDelta',
      turnId: 't-cold',
      messageId: 'a-1',
      text: ' world',
    });
    emitEvent({
      conversationId: 'conv-cold',
      sequence: 2,
      type: 'answerDelta',
      turnId: 't-cold',
      messageId: 'a-1',
      text: 'hello',
    });

    resolveSnapshot(
      makeSnapshot({
        conversationId: 'conv-cold',
        sequence: 1,
        activeTurnId: 't-cold',
        submission: makeSubmission({ currentTurnId: 't-cold', route: 'answer', status: 'thinking' }),
        turns: [makeTurn({ turnId: 't-cold', status: 'thinking' })],
      }),
    );
    await flushMicrotasks();

    assertEqual(errors.length, 0);
    assertOk(published.length >= 1, 'feed should publish at least one snapshot');
    const latest = published[published.length - 1];
    assertOk(latest, 'latest published snapshot should be non-null');
    assertEqual(latest.sequence, 3);
    assertEqual(latest.turns[0].assistantMessage?.text, 'hello world');
    feed.disconnect();
  }

  // 5. client.ts askErrorCode & askErrorLabel in zh-CN, zh-TW, and en-US
  {
    const cases: Array<{
      token: string;
      expectedCode: string;
      zhContains: string;
      enContains: string;
    }> = [
      {
        token: 'empty_transcript',
        expectedCode: 'ASK-2010',
        zhContains: '未检测到语音内容',
        enContains: 'No speech detected',
      },
      {
        token: 'askEmptySpeech',
        expectedCode: 'ASK-2010',
        zhContains: '未检测到语音内容',
        enContains: 'No speech detected',
      },
      {
        token: 'askAsrFailed',
        expectedCode: 'ASK-2002',
        zhContains: '语音识别失败',
        enContains: 'Speech recognition failed',
      },
      {
        token: 'ask-voice',
        expectedCode: 'ASK-2002',
        zhContains: '语音识别失败',
        enContains: 'Speech recognition failed',
      },
      {
        token: 'askModelNotConfigured',
        expectedCode: 'ASK-1001',
        zhContains: '未配置问答模型或 API 密钥',
        enContains: 'Model or API key is not configured',
      },
      {
        token: 'not_configured',
        expectedCode: 'ASK-1001',
        zhContains: '未配置问答模型或 API 密钥',
        enContains: 'Model or API key is not configured',
      },
      {
        token: 'unauthorized',
        expectedCode: 'ASK-1004',
        zhContains: '401',
        enContains: 'unauthorized',
      },
      {
        token: 'auth_failed',
        expectedCode: 'ASK-1004',
        zhContains: '401',
        enContains: 'unauthorized',
      },
      {
        token: 'rate_limited',
        expectedCode: 'ASK-1005',
        zhContains: '429',
        enContains: 'Rate limited',
      },
      {
        token: 'timeout',
        expectedCode: 'ASK-1006',
        zhContains: '请求超时',
        enContains: 'timed out',
      },
      {
        token: 'network',
        expectedCode: 'ASK-1007',
        zhContains: '网络连接失败',
        enContains: 'Network connection failed',
      },
      {
        token: 'askSearchDisabled',
        expectedCode: 'ASK-1404',
        zhContains: '联网搜索未开启',
        enContains: 'Web search is disabled',
      },
      {
        token: 'askToolFailed',
        expectedCode: 'ASK-1403',
        zhContains: '联网搜索失败',
        enContains: 'Web search failed',
      },
    ];

    for (const item of cases) {
      const code = askErrorCode({ code: item.token, message: 'sk-secret-do-not-leak' });
      assertEqual(code, item.expectedCode, `code mapping for ${item.token}`);
      const zhLabel = askErrorLabel(code, 'zh-CN');
      const enLabel = askErrorLabel(code, 'en-US');
      assertOk(zhLabel.includes(item.zhContains), `zh-CN label for ${item.token}: ${zhLabel}`);
      assertOk(enLabel.includes(item.enContains), `en-US label for ${item.token}: ${enLabel}`);
      assertOk(!zhLabel.includes('sk-secret-do-not-leak'), 'must not leak raw message in zh');
      assertOk(!enLabel.includes('sk-secret-do-not-leak'), 'must not leak raw message in en');
      // Direct raw token lookup also works
      assertEqual(askErrorLabel(item.token, 'zh-CN'), zhLabel);
      assertEqual(askErrorLabel(item.token, 'en-US'), enLabel);
    }

    // Preserve REFERENCE_ERROR_CODES (ASK-1501..ASK-1505)
    assertEqual(askErrorCode({ code: 'askReferenceEmpty' }), 'ASK-1501');
    assertEqual(askErrorCode({ code: 'askReferenceLimit' }), 'ASK-1502');
    assertEqual(askErrorCode({ code: 'askReferenceNewConversationRequired' }), 'ASK-1503');
    assertEqual(askErrorCode({ code: 'askReferenceUnavailable' }), 'ASK-1504');
    assertEqual(askErrorCode({ code: 'askSessionChanged' }), 'ASK-1505');
    assertEqual(askErrorLabel('ASK-1501', 'en-US'), 'Enter a reference.');
    assertEqual(askErrorLabel('ASK-1501', 'zh-CN'), '请输入引用。');
    assertEqual(askErrorLabel('ASK-1505', 'en-US'), 'Session ended.');

    // Unknown error code fallback keeps ASK-xxxx suffix
    assertEqual(askErrorLabel('ASK-9999', 'en-US'), 'Something went wrong · ASK-9999');
    assertEqual(askErrorLabel('ASK-9999', 'zh-CN'), '出现了一点错误 · ASK-9999');

    // Voice Q&A error card empty speech guidance
    const emptyZh = voiceQaErrorLabel({ errorCode: 'empty_transcript' }, 'zh-CN');
    const emptyEn = voiceQaErrorLabel({ errorCode: 'empty_transcript' }, 'en-US');
    assertOk(emptyZh.includes('Fn + Space'), `emptyZh missing Fn + Space: ${emptyZh}`);
    assertOk(emptyEn.includes('Fn + Space'), `emptyEn missing Fn + Space: ${emptyEn}`);
  }

  // 6. shouldAutoExpandChat & resolveAutoExpandTurn
  {
    // Backend-submitted answer turn WITHOUT frontend receipt -> auto-expands!
    const voiceAnswerSnapshot = makeSnapshot({
      conversationId: 'conv-voice',
      activeTurnId: 'turn-voice-1',
      submission: makeSubmission({
        currentTurnId: 'turn-voice-1',
        route: 'answer',
        status: 'thinking',
      }),
    });
    assertEqual(
      resolveAutoExpandTurn({
        expanded: false,
        connected: true,
        snapshot: voiceAnswerSnapshot,
        receipt: undefined,
      }),
      'turn-voice-1',
    );
    assertEqual(
      shouldAutoExpandChat({
        expanded: false,
        connected: true,
        snapshot: voiceAnswerSnapshot,
        receipt: undefined,
      }),
      true,
    );

    // Backend-submitted selectionAnswer turn without receipt -> auto-expands!
    const selectionAnswerSnapshot = makeSnapshot({
      conversationId: 'conv-voice',
      activeTurnId: 'turn-sel-1',
      submission: makeSubmission({
        currentTurnId: 'turn-sel-1',
        route: 'selectionAnswer',
        status: 'thinking',
      }),
    });
    assertEqual(
      shouldAutoExpandChat({
        expanded: false,
        connected: true,
        snapshot: selectionAnswerSnapshot,
      }),
      true,
    );

    // Cold-start snapshot with existing turns (even if submission is null) -> auto-expands!
    const coldStartTurnsSnapshot = makeSnapshot({
      conversationId: 'conv-voice',
      turns: [makeTurn({ turnId: 'turn-existing', status: 'completed' })],
      submission: null,
    });
    assertEqual(
      resolveAutoExpandTurn({
        expanded: false,
        connected: true,
        snapshot: coldStartTurnsSnapshot,
      }),
      'turn-existing',
    );

    // Non-chat routes (write, edit, clarify) MUST NOT auto-expand
    for (const nonChatRoute of ['write', 'edit', 'clarify'] as const) {
      const nonChatSnapshot = makeSnapshot({
        conversationId: 'conv-edit',
        activeTurnId: 'turn-edit-1',
        submission: makeSubmission({
          currentTurnId: 'turn-edit-1',
          route: nonChatRoute,
          status: 'thinking',
        }),
      });
      assertEqual(
        shouldAutoExpandChat({
          expanded: false,
          connected: true,
          snapshot: nonChatSnapshot,
          receipt: { conversationId: 'conv-edit', turnId: 'turn-edit-1' },
        }),
        false,
        `route=${nonChatRoute} must not auto-expand`,
      );
    }

    // Duplicate expand guard & already-expanded guard
    assertEqual(
      shouldAutoExpandChat({
        expanded: false,
        connected: true,
        snapshot: voiceAnswerSnapshot,
        expandingTurnId: 'turn-voice-1',
      }),
      false,
    );
    assertEqual(
      shouldAutoExpandChat({
        expanded: true,
        connected: true,
        snapshot: voiceAnswerSnapshot,
      }),
      false,
    );
  }

  // 7. statusFor & voiceQaStatusLabel in zh-CN, zh-TW, en-US
  {
    assertEqual(voiceQaStatusLabel('recognizing', 'zh-CN'), '正在识别语音…');
    assertEqual(voiceQaStatusLabel('recognizing', 'zh-TW'), '正在辨識語音…');
    assertEqual(voiceQaStatusLabel('recognizing', 'en-US'), 'Recognizing speech…');
    assertEqual(voiceQaStatusLabel('submitting', 'zh-CN'), '正在提交问题…');
    assertEqual(voiceQaStatusLabel('submitting', 'zh-TW'), '正在提交問題…');
    assertEqual(voiceQaStatusLabel('submitting', 'en-US'), 'Submitting question…');

    assertDeepEqual(statusFor({ status: 'queued', searchStatus: 'idle' }, 'zh-CN'), {
      state: 'thinking',
      label: '正在思考…',
    });
    assertDeepEqual(statusFor({ status: 'thinking', searchStatus: 'idle' }, 'en-US'), {
      state: 'thinking',
      label: 'Working',
    });
    assertDeepEqual(
      statusFor({ status: 'thinking', searchStatus: 'idle', deepThinking: true }, 'zh-CN'),
      { state: 'thinking', label: '深度思考中…' },
    );
    assertDeepEqual(
      statusFor({ status: 'thinking', searchStatus: 'idle', deepThinking: true }, 'en-US'),
      { state: 'thinking', label: 'Thinking deeply' },
    );
    assertDeepEqual(statusFor({ status: 'thinking', searchStatus: 'searching' }, 'zh-CN'), {
      state: 'researching',
      label: '正在联网搜索…',
    });
    assertDeepEqual(statusFor({ status: 'thinking', searchStatus: 'searching' }, 'en-US'), {
      state: 'researching',
      label: 'Websearch · Searching…',
    });
    assertDeepEqual(statusFor({ status: 'thinking', searchStatus: 'reading' }, 'zh-CN'), {
      state: 'analyzing',
      label: '正在阅读来源…',
    });
    assertDeepEqual(statusFor({ status: 'thinking', searchStatus: 'reading' }, 'en-US'), {
      state: 'analyzing',
      label: 'Websearch · Reading sources…',
    });
    assertDeepEqual(statusFor({ status: 'writing', searchStatus: 'done' }, 'zh-CN'), {
      state: 'writing',
      label: '正在回答…',
    });
    assertDeepEqual(statusFor({ status: 'writing', searchStatus: 'done' }, 'en-US'), {
      state: 'writing',
      label: 'Writing',
    });
    assertDeepEqual(statusFor({ status: 'completed', searchStatus: 'done' }, 'zh-CN'), {
      state: 'done',
      label: '已完成',
    });
    assertDeepEqual(statusFor({ status: 'completed', searchStatus: 'done' }, 'en-US'), {
      state: 'done',
      label: 'Done',
    });
    assertDeepEqual(statusFor({ status: 'cancelled', searchStatus: 'cancelled' }, 'zh-CN'), {
      state: 'error',
      label: '已取消',
    });
    assertDeepEqual(statusFor({ status: 'cancelled', searchStatus: 'cancelled' }, 'en-US'), {
      state: 'error',
      label: 'Stopped · Incomplete',
    });
    assertDeepEqual(statusFor({ status: 'failed', searchStatus: 'error' }, 'zh-CN'), {
      state: 'error',
      label: '回答失败',
    });
    assertDeepEqual(statusFor({ status: 'failed', searchStatus: 'error' }, 'en-US'), {
      state: 'error',
      label: 'Failed',
    });
  }

  // 8. hasSourcesOrSearch & searchNoteForTurn
  {
    assertEqual(hasSourcesOrSearch({ searchStatus: 'idle', sources: [] }), false);
    assertEqual(hasSourcesOrSearch({ searchStatus: 'done', sources: [] }), true);
    assertEqual(hasSourcesOrSearch({ searchStatus: 'error', sources: [] }), true);
    assertEqual(
      hasSourcesOrSearch({
        searchStatus: 'idle',
        sources: [
          {
            sourceId: 's1',
            url: 'https://example.com',
            title: 'Example',
            readStatus: 'read',
          },
        ],
      }),
      true,
    );

    assertOk(searchNoteForTurn({ status: 'completed', searchStatus: 'disabled' }, 'zh-CN'));
    assertOk(searchNoteForTurn({ status: 'completed', searchStatus: 'error' }, 'en-US'));
    assertOk(searchNoteForTurn({ status: 'completed', searchStatus: 'no_results' }, 'zh-CN'));
    assertOk(searchNoteForTurn({ status: 'completed', searchStatus: 'snippet_only' }, 'en-US'));
    assertEqual(searchNoteForTurn({ status: 'completed', searchStatus: 'done' }, 'en-US'), null);
    assertEqual(searchNoteForTurn({ status: 'completed', searchStatus: 'idle' }, 'en-US'), null);
    assertEqual(
      searchNoteForTurn({ status: 'cancelled', searchStatus: 'error' }, 'en-US'),
      null,
    );
  }

  console.log('askWindowVoiceQa.test.ts passed');
}

await runTests();
