import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { runInNewContext } from 'node:vm';

const source = await readFile(new URL('../../shared/assets/remote-input/app.js', import.meta.url), 'utf8');
const html = await readFile(new URL('../../shared/assets/remote-input/index.html', import.meta.url), 'utf8');

function fakeElement() {
  const classes = new Set();
  return {
    attrs: {},
    listeners: {},
    style: {},
    hidden: false,
    checked: true,
    value: '',
    textContent: '',
    setAttribute(name, value) {
      this.attrs[name] = String(value);
    },
    classList: {
      add: (...names) => names.forEach((name) => classes.add(name)),
      remove: (...names) => names.forEach((name) => classes.delete(name)),
      toggle: (name, enabled) => (enabled ? classes.add(name) : classes.delete(name)),
      contains: (name) => classes.has(name),
    },
    addEventListener(type, listener) {
      this.listeners[type] = listener;
    },
    querySelectorAll() {
      return [];
    },
    focus() {},
    select() {},
    remove() { this.parentNode?.removeChild(this); },
  };
}

const fixtureRecoveryKey = '40112233-4455-4677-8899-aabbccddeeff';
async function openRemotePage(options = {}) {
  const {
    defaultMode,
    savedMode,
    savedWakeLock,
    savedRecovery,
    savedPin,
    autoAuth = true,
    lang = 'zh-CN',
    wakeLockMode = 'supported',
    storageSetThrows = false,
  } = options;
  const savedPaired = Object.hasOwn(options, 'savedPaired')
    ? options.savedPaired
    : savedPin === undefined
      ? '1'
      : undefined;
  const elements = new Map();
  const documentListeners = {};
  const sent = [];
  const sockets = [];
  let socket;
  let worklet;
  let audioContext;
  const windowListeners = {};
  const wakeLocks = [];
  const tracks = [];
  const wakeResolvers = [];
  let wakeRequests = 0;
  const timers = new Map();
  let now = 0;
  let timerId = 0;
  const flush = async () => {
    for (let i = 0; i < 12; i += 1) await Promise.resolve();
  };

  const element = (id) => {
    if (!elements.has(id)) elements.set(id, fakeElement());
    return elements.get(id);
  };
  const storage = (entries = []) => {
    const values = new Map(entries);
    return {
      getItem: (key) => values.get(key) ?? null,
      setItem: (key, value) => {
        if (storageSetThrows) throw new Error('quota exceeded');
        values.set(key, String(value));
      },
      removeItem: (key) => values.delete(key),
    };
  };

  class FakeWebSocket {
    constructor() {
      this.readyState = 1;
      socket = this;
      sockets.push(this);
    }
    send(value) {
      sent.push(value);
    }
    close() {
      this.readyState = 3;
    }
  }

  class FakeAudioWorkletNode {
    constructor() {
      this.port = { onmessage: null };
      worklet = this;
    }
    connect() {}
    disconnect() {}
  }

  class FakeAudioContext {
    constructor() {
      audioContext = this;
      this.state = 'running';
      this.sampleRate = 48_000;
      this.audioWorklet = { addModule: () => Promise.resolve() };
    }
    resume() {
      this.state = 'running';
      return Promise.resolve();
    }
    suspend() {
      this.state = 'suspended';
    }
    createMediaStreamSource() {
      return { connect() {}, disconnect() {} };
    }
  }

  const document = {
    hidden: false,
    title: '',
    body: {
      children: new Set(),
      appendChild(child) { child.parentNode = this; this.children.add(child); },
      removeChild(child) { child.parentNode = null; this.children.delete(child); },
    },
    getElementById: element,
    querySelectorAll: () => [],
    createElement: fakeElement,
    addEventListener(type, listener) {
      documentListeners[type] = listener;
    },
    removeEventListener() {},
    execCommand() {},
  };
  const context = {
    ArrayBuffer,
    Blob,
    DataView,
    Error,
    Math,
    Promise,
    Uint8Array,
    URL: { createObjectURL: () => 'blob:worklet' },
    AudioContext: FakeAudioContext,
    AudioWorkletNode: FakeAudioWorkletNode,
    WebSocket: FakeWebSocket,
    clearTimeout: (id) => timers.delete(id),
    console,
    document,
    isNaN,
    localStorage: storage([
      ...(savedPin === undefined ? [] : [['ol_remote_pin', savedPin]]),
      ...(savedPaired === undefined ? [] : [['ol_remote_paired', savedPaired]]),
      ...(savedMode === undefined ? [] : [['ol_remote_mode', savedMode]]),
      ...(savedWakeLock === undefined ? [] : [['ol_remote_wake_lock', savedWakeLock]]),
      ...(savedRecovery === undefined
        ? []
        : [
            [
              'ol_remote_recovery_session',
              JSON.stringify({ sessionId: savedRecovery, key: fixtureRecoveryKey }),
            ],
          ]),
    ]),
    location: { host: 'localhost:8443', origin: 'https://localhost:8443', reload() {} },
    navigator: {
      language: lang,
      clipboard: options.clipboard,
      wakeLock:
        wakeLockMode === 'unsupported'
          ? undefined
          : {
              request: (type) => {
                assert.equal(type, 'screen');
                wakeRequests++;
                if (wakeLockMode === 'rejected') return Promise.reject(new Error('system denied'));
                const sentinel = {
                  released: false,
                  releaseCount: 0,
                  listener: null,
                  addEventListener(type, listener) {
                    assert.equal(type, 'release');
                    this.listener = listener;
                  },
                  release() {
                    this.released = true;
                    this.releaseCount++;
                    this.listener?.();
                    return Promise.resolve();
                  },
                };
                wakeLocks.push(sentinel);
                return wakeLockMode === 'deferred'
                  ? new Promise((resolve) => wakeResolvers.push(() => resolve(sentinel)))
                  : Promise.resolve(sentinel);
              },
            },
      mediaDevices: {
        getUserMedia: () => {
          const track = {
            stopped: false,
            stop() {
              this.stopped = true;
            },
          };
          tracks.push(track);
          return Promise.resolve({ getTracks: () => [track] });
        },
      },
    },
    performance: { now: () => 100 },
    sessionStorage: storage([['ol_reloaded_once', '1']]),
    setTimeout: (callback, delay) => {
      const id = ++timerId;
      timers.set(id, { callback, at: now + delay });
      return id;
    },
    addEventListener: (type, listener) => {
      windowListeners[type] = listener;
    },
  };
  context.window = context;
  const injectedScript = html
    .match(/<script>([\s\S]*?)<\/script>/)[1]
    .replaceAll('%%OL_LANG%%', lang)
    .replaceAll('%%OL_DEFAULT_MODE%%', defaultMode ?? '');
  runInNewContext(injectedScript, context, { filename: 'remote-server/assets/index.html' });
  runInNewContext(source, context, { filename: 'remote-server/assets/app.js' });

  if (autoAuth) {
    assert.ok(socket, 'paired browser must open a WebSocket on load');
    socket.onopen();
    socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: true }) });
  }

  return {
    document,
    documentListeners,
    element,
    sent,
    get socket() {
      return socket;
    },
    get socketCount() {
      return sockets.length;
    },
    get audioContext() {
      return audioContext;
    },
    get wakeRequests() {
      return wakeRequests;
    },
    wakeLocks,
    tracks,
    wakeResolvers,
    windowListeners,
    flush,
    async advance(ms) {
      now += ms;
      for (const [id, timer] of [...timers]) {
        if (timer.at <= now && timers.delete(id)) timer.callback();
      }
      await flush();
    },
    storage: context.localStorage,
    async start() {
      if (element('btn-record').style.touchAction === 'none') {
        element('btn-record').listeners.pointerdown({ preventDefault() {} });
      } else {
        element('btn-record').listeners.click();
      }
      await flush();
      assert.ok(worklet?.port.onmessage, 'audio capture must be running');
    },
    pcm(bytes) {
      worklet.port.onmessage({ data: Uint8Array.from(bytes).buffer });
    },
  };
}

for (const [defaultMode, savedMode, expected] of [
  ['hold', undefined, 'hold'],
  ['toggle', undefined, 'toggle'],
  ['hold', 'toggle', 'toggle'],
  ['toggle', 'hold', 'hold'],
  ['hold', 'invalid', 'hold'],
  ['invalid', undefined, 'toggle'],
  [undefined, undefined, 'toggle'],
]) {
  const page = await openRemotePage({ defaultMode, savedMode });
  assert.equal(
    page.element('btn-record').style.touchAction,
    expected === 'hold' ? 'none' : 'manipulation',
    `PC default ${defaultMode}, phone choice ${savedMode} must use ${expected}`,
  );
  assert.equal(
    page.storage.getItem('ol_remote_mode'),
    savedMode ?? null,
    'inheriting a PC default must not create a phone override',
  );
}

{
  const page = await openRemotePage({ defaultMode: 'hold' });
  page.element('mode-switch').listeners.click({
    target: { closest: () => ({ getAttribute: () => 'toggle' }) },
  });
  assert.equal(page.storage.getItem('ol_remote_mode'), 'toggle');
  assert.equal(page.element('btn-record').style.touchAction, 'manipulation');
}

const binaryFrames = (sent) => sent.filter((value) => value instanceof ArrayBuffer);
const payload = (frame) => Array.from(new Uint8Array(frame, 28));
const sequence = (frame) => {
  const view = new DataView(frame);
  return view.getUint32(20, false) * 0x100000000 + view.getUint32(24, false);
};

{
  const page = await openRemotePage();
  await page.start();
  page.pcm([1, 0, 2, 0]);
  page.pcm([3, 0]);
  assert.equal(binaryFrames(page.sent).length, 0, 'PCM must wait for the start ACK');
  assert.equal(page.element('status-text').textContent, '后端准备中…');

  page.socket.onmessage({
    data: JSON.stringify({ type: 'started', sessionId: '00112233-4455-6677-8899-aabbccddeeff' }),
  });
  const frames = binaryFrames(page.sent);
  assert.deepEqual(frames.map(sequence), [0, 1]);
  assert.deepEqual(frames.map(payload), [
    [1, 0, 2, 0],
    [3, 0],
  ]);
}

{
  const page = await openRemotePage();
  await page.start();
  page.pcm([4, 0, 5, 0]);
  page.element('btn-record').listeners.click();
  assert.equal(binaryFrames(page.sent).length, 0);
  assert.equal(
    page.sent.some((value) => typeof value === 'string' && JSON.parse(value).type === 'stop'),
    false,
  );

  page.socket.onmessage({
    data: JSON.stringify({ type: 'started', sessionId: '10112233-4455-6677-8899-aabbccddeeff' }),
  });
  const frameIndex = page.sent.findIndex((value) => value instanceof ArrayBuffer);
  const stopIndex = page.sent.findIndex(
    (value) => typeof value === 'string' && JSON.parse(value).type === 'stop',
  );
  assert.ok(frameIndex >= 0 && stopIndex > frameIndex, 'queued PCM must be sent before stop');
  assert.deepEqual(payload(page.sent[frameIndex]), [4, 0, 5, 0]);
  assert.equal(page.element('status-text').textContent, '识别中');
  page.socket.onmessage({ data: JSON.stringify({ type: 'status', kind: 'error' }) });
}

for (const terminal of ['cancel', 'busy', 'disconnect']) {
  const page = await openRemotePage();
  await page.start();
  page.pcm([6, 0]);
  if (terminal === 'cancel') {
    page.element('mode-switch').listeners.click({
      target: { closest: () => ({ getAttribute: () => 'hold' }) },
    });
  } else if (terminal === 'busy') {
    page.socket.onmessage({ data: JSON.stringify({ type: 'busy', reason: 'test' }) });
  } else {
    page.socket.onclose();
  }
  page.socket.onmessage({
    data: JSON.stringify({ type: 'started', sessionId: '20112233-4455-6677-8899-aabbccddeeff' }),
  });
  assert.equal(binaryFrames(page.sent).length, 0, `${terminal} must discard queued PCM`);
  if (terminal === 'busy') {
    page.socket.onmessage({ data: JSON.stringify({ type: 'status', kind: 'error' }) });
  }
}

{
  const page = await openRemotePage();
  await page.start();
  page.pcm(new Uint8Array(64 * 1024));
  page.pcm(new Uint8Array(64 * 1024));
  assert.equal(page.element('status-text').textContent, '后端准备中…');
  page.pcm([0, 0]);
  assert.match(page.element('status-text').textContent, /音频缓存已满/);
  assert.ok(
    page.sent.some((value) => typeof value === 'string' && JSON.parse(value).type === 'cancel'),
  );
  assert.equal(binaryFrames(page.sent).length, 0);
}

const controls = (page, type) =>
  page.sent
    .filter((value) => typeof value === 'string')
    .map((value) => JSON.parse(value))
    .filter((value) => value.type === type);
const recordingId = '30112233-4455-4677-8899-aabbccddeeff';
const acknowledge = (page) =>
  page.socket.onmessage({
    data: JSON.stringify({
      type: 'started',
      sessionId: recordingId,
      recoveryKey: fixtureRecoveryKey,
    }),
  });

for (const defaultMode of ['toggle', 'hold']) {
  const page = await openRemotePage({ defaultMode });
  assert.equal(page.element('wake-lock-switch').checked, true);
  assert.equal(page.storage.getItem('ol_remote_wake_lock'), null);
  await page.start();
  acknowledge(page);
  for (let second = 0; second < 120; second++) page.pcm(new Uint8Array(32_000).fill(second));
  page.document.hidden = true;
  page.documentListeners.visibilitychange();
  page.windowListeners.pagehide();
  assert.equal(controls(page, 'stop').length, 1);
  assert.equal(controls(page, 'cancel').length, 0);
  assert.equal(
    binaryFrames(page.sent).reduce((bytes, frame) => bytes + frame.byteLength - 28, 0),
    120 * 32_000,
  );
  assert.equal(JSON.parse(page.sent.at(-1)).type, 'stop');
  assert.equal(page.wakeLocks[0].released, true);
  assert.deepEqual(JSON.parse(page.storage.getItem('ol_remote_recovery_session')), {
    sessionId: recordingId,
    key: fixtureRecoveryKey,
  });
  page.document.hidden = false;
  page.documentListeners.visibilitychange();
  assert.equal(controls(page, 'start').length, 1, '恢复前台不会自动打开麦克风');
  assert.equal(page.wakeRequests, 1);
}

{
  const page = await openRemotePage();
  await page.start();
  page.pcm([7, 0, 8, 0]);
  page.document.hidden = true;
  page.documentListeners.visibilitychange();
  assert.equal(controls(page, 'cancel').length, 0);
  acknowledge(page);
  assert.deepEqual(payload(binaryFrames(page.sent)[0]), [7, 0, 8, 0]);
  assert.equal(JSON.parse(page.sent.at(-1)).type, 'stop', 'ACK 迟到时保留首段音频并按序结束');
}

{
  const page = await openRemotePage({ savedWakeLock: '0' });
  assert.equal(page.element('wake-lock-switch').checked, false);
  await page.start();
  assert.equal(page.wakeRequests, 0);
  const toggle = page.element('wake-lock-switch');
  toggle.checked = true;
  toggle.listeners.change();
  await page.flush();
  assert.equal(page.wakeRequests, 1);
  assert.equal(page.storage.getItem('ol_remote_wake_lock'), '1');
  toggle.checked = false;
  toggle.listeners.change();
  assert.equal(page.wakeLocks[0].releaseCount, 1);
  assert.equal(page.storage.getItem('ol_remote_wake_lock'), '0');
}

for (const wakeLockMode of ['unsupported', 'rejected']) {
  const page = await openRemotePage({ wakeLockMode });
  await page.start();
  assert.equal(controls(page, 'start').length, 1, '保持亮屏失败不阻止录音');
  assert.match(page.element('wake-lock-hint').textContent, /未允许/);
  acknowledge(page);
  page.audioContext.state = 'interrupted';
  page.audioContext.onstatechange();
  assert.equal(controls(page, 'stop').length, 1);
  assert.equal(controls(page, 'cancel').length, 0);
}

{
  const page = await openRemotePage();
  await page.start();
  acknowledge(page);
  page.tracks[0].onended();
  assert.equal(controls(page, 'stop').length, 1);
  assert.equal(page.tracks[0].stopped, true);
  page.socket.onmessage({ data: JSON.stringify({ type: 'status', kind: 'done' }) });
  await page.start();
  assert.equal(page.tracks.length, 2, '系统中断后的下一次录音必须重新获取麦克风');
  assert.equal(page.tracks[1].stopped, false);
}

{
  const page = await openRemotePage({ wakeLockMode: 'deferred' });
  await page.start();
  acknowledge(page);
  page.element('btn-record').listeners.click();
  page.wakeResolvers[0]();
  await page.flush();
  assert.equal(page.wakeLocks[0].releaseCount, 1, '录音结束后迟到的请求必须释放');
}

{
  const page = await openRemotePage();
  await page.start();
  await page.wakeLocks[0].release();
  assert.match(page.element('wake-lock-hint').textContent, /未允许/);
  assert.equal(page.wakeRequests, 1, '系统释放后不能循环申请');
  acknowledge(page);
  page.socket.readyState = 3;
  page.socket.onclose();
  page.documentListeners.visibilitychange();
  page.socket.onopen();
  page.socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: true }) });
  assert.equal(controls(page, 'recover').at(-1).sessionId, recordingId);
  assert.equal(controls(page, 'recover').at(-1).recoveryKey, fixtureRecoveryKey);
  page.socket.onmessage({
    data: JSON.stringify({
      type: 'recovery',
      sessionId: recordingId,
      recovery: { kind: 'pending' },
    }),
  });
  assert.equal(page.element('btn-record').disabled, true);
  await page.advance(1500);
  assert.equal(controls(page, 'recover').length, 2);
  page.socket.onmessage({
    data: JSON.stringify({
      type: 'recovery',
      sessionId: recordingId,
      recovery: { kind: 'completed', text: '保留下来的两分钟录音' },
    }),
  });
  assert.equal(page.element('result-text').textContent, '保留下来的两分钟录音');
  assert.equal(page.element('btn-record').disabled, false);
}

{
  const page = await openRemotePage({ savedRecovery: recordingId });
  const oldSocket = page.socket;
  await page.advance(8000);
  assert.notEqual(page.socket, oldSocket, '半开连接恢复超时后重新认证');
  assert.equal(oldSocket.readyState, 3);
  page.socket.onopen();
  assert.deepEqual(JSON.parse(page.sent.at(-1)), {
    type: 'hello',
    pin: '',
    prefer: 'toggle',
  });
}

for (const recovery of [{ kind: 'failed', hasAudioRecording: true }, { kind: 'unavailable' }]) {
  const page = await openRemotePage({ savedRecovery: recordingId });
  page.socket.onmessage({
    data: JSON.stringify({ type: 'recovery', sessionId: recordingId, recovery }),
  });
  assert.match(page.element('status-text').textContent, /历史记录/);
  assert.equal(page.element('btn-record').disabled, false);
  if (recovery.kind === 'unavailable')
    assert.equal(page.storage.getItem('ol_remote_recovery_session'), null);
}

{
  // Legacy plaintext ol_remote_pin is deleted immediately and migrated to non-sensitive paired marker.
  const page = await openRemotePage({ savedPin: '123456', savedPaired: undefined, autoAuth: false });
  assert.equal(page.storage.getItem('ol_remote_pin'), null);
  assert.equal(page.storage.getItem('ol_remote_paired'), '1');
  assert.equal(page.element('pin-input').value, '');
  assert.equal(page.socketCount, 1);
  page.socket.onopen();
  assert.deepEqual(JSON.parse(page.sent.at(-1)), { type: 'hello', pin: '', prefer: 'toggle' });
  page.socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: true }) });
  assert.equal(page.element('screen-rec').classList.contains('active'), true);
  assert.equal(page.storage.getItem('ol_remote_pin'), null);
  assert.equal(page.storage.getItem('ol_remote_paired'), '1');
}

{
  // Corrupt legacy ol_remote_pin is removed without marking the browser paired or connecting.
  const page = await openRemotePage({ savedPin: 'invalid', savedPaired: undefined, autoAuth: false });
  assert.equal(page.storage.getItem('ol_remote_pin'), null);
  assert.equal(page.storage.getItem('ol_remote_paired'), null);
  assert.equal(page.socketCount, 0);
  assert.equal(page.element('screen-pin').classList.contains('active'), true);
}

{
  // Explicit pairing sends the 6-digit short code once, never persists it, and reconnects with empty pin.
  const page = await openRemotePage({ savedPaired: undefined, autoAuth: false });
  assert.equal(page.socketCount, 0);
  assert.equal(page.element('screen-pin').classList.contains('active'), true);
  page.element('pin-input').value = '654321';
  page.element('btn-connect').listeners.click();
  assert.equal(page.socketCount, 1);
  page.socket.onopen();
  assert.deepEqual(JSON.parse(page.sent.at(-1)), {
    type: 'hello',
    pin: '654321',
    prefer: 'toggle',
  });
  page.socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: true }) });
  assert.equal(page.storage.getItem('ol_remote_pin'), null);
  assert.equal(page.storage.getItem('ol_remote_paired'), '1');
  assert.equal(page.element('pin-input').value, '');
  assert.equal(page.element('screen-rec').classList.contains('active'), true);

  page.socket.onclose();
  assert.equal(page.element('screen-offline').classList.contains('active'), true);
  page.element('btn-reconnect').listeners.click();
  assert.equal(page.socketCount, 2);
  page.socket.onopen();
  assert.deepEqual(JSON.parse(page.sent.at(-1)), { type: 'hello', pin: '', prefer: 'toggle' });
  assert.equal(page.element('pin-input').value, '');

  page.socket.readyState = 3;
  page.socket.onclose();
  page.document.hidden = false;
  page.documentListeners.visibilitychange();
  assert.equal(page.socketCount, 3);
  page.socket.onopen();
  assert.deepEqual(JSON.parse(page.sent.at(-1)), { type: 'hello', pin: '', prefer: 'toggle' });
}

{
  // Rejected/expired cookie reconnect clears paired marker, recovery session, and stops auto-retry.
  const page = await openRemotePage({
    savedPaired: '1',
    savedRecovery: recordingId,
    autoAuth: false,
  });
  page.socket.onopen();
  assert.deepEqual(JSON.parse(page.sent.at(-1)), { type: 'hello', pin: '', prefer: 'toggle' });
  page.socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: false, reason: 'bad-pin' }) });
  assert.equal(page.element('screen-pin').classList.contains('active'), true);
  assert.equal(page.element('screen-rec').classList.contains('active'), false);
  assert.equal(page.element('screen-offline').classList.contains('active'), false);
  assert.equal(page.storage.getItem('ol_remote_paired'), null);
  assert.equal(page.storage.getItem('ol_remote_pin'), null);
  assert.equal(page.storage.getItem('ol_remote_recovery_session'), null);
  assert.equal(page.element('pin-input').value, '');
  assert.equal(page.element('pin-error').hidden, false);
  assert.match(page.element('pin-error').textContent, /过期|被拒绝/);
  assert.equal(page.element('btn-connect').disabled, false);
  assert.equal(page.element('btn-connect').textContent, '连接');

  page.document.hidden = false;
  page.documentListeners.visibilitychange();
  assert.equal(page.socketCount, 1, 'rejected cookie must not trigger reconnect loop');
}

{
  // Explicit bad/expired code and lockout return to pairing input without retaining plaintext or manual reset prompts.
  const page = await openRemotePage({ savedPaired: undefined, autoAuth: false });
  page.element('pin-input').value = '987654';
  page.element('btn-connect').listeners.click();
  page.socket.onopen();
  page.socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: false, reason: 'bad-pin' }) });
  assert.equal(page.element('pin-input').value, '');
  assert.equal(page.storage.getItem('ol_remote_pin'), null);
  assert.equal(page.element('screen-pin').classList.contains('active'), true);
  assert.match(page.element('pin-error').textContent, /最新/);

  page.element('pin-input').value = '111222';
  page.element('btn-connect').listeners.click();
  page.socket.onopen();
  page.socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: false, reason: 'locked' }) });
  assert.equal(page.element('pin-input').value, '');
  assert.equal(page.storage.getItem('ol_remote_pin'), null);
  assert.equal(page.element('screen-pin').classList.contains('active'), true);
  assert.match(page.element('pin-error').textContent, /暂时锁定|自动更换/);
  assert.doesNotMatch(page.element('pin-error').textContent, /重新生成|重置/);
}

{
  // Network/TLS failure keeps the non-sensitive paired marker for retry, while clearing explicit PIN input on timeout.
  const pairedPage = await openRemotePage({ savedPaired: '1', autoAuth: false });
  pairedPage.socket.readyState = 3;
  pairedPage.socket.onclose();
  assert.equal(pairedPage.element('screen-pin').classList.contains('active'), true);
  assert.equal(pairedPage.storage.getItem('ol_remote_paired'), '1');
  pairedPage.document.hidden = false;
  pairedPage.documentListeners.visibilitychange();
  assert.equal(pairedPage.socketCount, 2);
  pairedPage.socket.onopen();
  assert.deepEqual(JSON.parse(pairedPage.sent.at(-1)), {
    type: 'hello',
    pin: '',
    prefer: 'toggle',
  });

  const explicitPage = await openRemotePage({ savedPaired: undefined, autoAuth: false });
  explicitPage.element('pin-input').value = '444555';
  explicitPage.element('btn-connect').listeners.click();
  await explicitPage.advance(12000);
  assert.equal(explicitPage.element('pin-input').value, '');
  assert.equal(explicitPage.element('screen-pin').classList.contains('active'), true);
  assert.equal(explicitPage.element('btn-connect').disabled, false);
}

{
  // Storage write failure falls back to in-memory paired state without storing plaintext.
  const page = await openRemotePage({
    savedPin: '123456',
    savedPaired: undefined,
    storageSetThrows: true,
    autoAuth: false,
  });
  assert.equal(page.storage.getItem('ol_remote_pin'), null);
  assert.equal(page.socketCount, 1);
  page.socket.onopen();
  assert.deepEqual(JSON.parse(page.sent.at(-1)), { type: 'hello', pin: '', prefer: 'toggle' });
}

{
  // Contract checks: no legacy PIN storage API, no manual regenerate/reset/reload hints across 8 locales.
  assert.doesNotMatch(source, /\b(readPin|writePin|clearPin|lastPin|PIN_KEY)\b/);
  assert.doesNotMatch(html, /Safari\s*刷新/);

  const guide = await readFile(new URL('../../docs/guides/remote-input.md', import.meta.url), 'utf8');
  assert.doesNotMatch(guide, /刷新手机页面|重置配对码/);

  for (const lang of ['zh-CN', 'zh-TW', 'en', 'es', 'fr', 'de', 'ja', 'ko']) {
    const raw = await readFile(new URL(`../../shared/locales/${lang}.json`, import.meta.url), 'utf8');
    const parsed = JSON.parse(raw);
    assert.equal(
      Object.prototype.hasOwnProperty.call(parsed.settings.remoteInput, 'regeneratePin'),
      false,
      `${lang}.json must remove settings.remoteInput.regeneratePin`,
    );
    assert.doesNotMatch(
      parsed.settings.remoteInput.securityHint,
      /重新生成|重新產生|regenerate|generar de nuevo|régénérer|neu erstellen|再生成|재생성/i,
      `${lang}.json securityHint must not instruct manual regeneration`,
    );
  }

  for (const [lang, expectedExpired] of [
    ['zh-CN', /过期|被拒绝/],
    ['zh-TW', /過期|遭拒/],
    ['en', /expired|rejected/i],
    ['es', /caducado|rechazado/i],
    ['fr', /expiré|refusé/i],
    ['de', /abgelaufen|abgelehnt/i],
    ['ja', /期限切れ|拒否/],
    ['ko', /만료|거부/],
  ]) {
    const page = await openRemotePage({ lang, savedPaired: '1', autoAuth: false });
    page.socket.onopen();
    page.socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: false, reason: 'bad-pin' }) });
    assert.match(page.element('pin-error').textContent, expectedExpired, `${lang} errPairExpired`);
    assert.doesNotMatch(
      page.element('pin-error').textContent,
      /刷新|重新整理|reload|recarga|rechargez|lade .* neu|再読み込み|새로고침/i,
    );
  }
  for (const lang of ['zh-CN', 'zh-TW', 'en', 'es', 'fr', 'de', 'ja', 'ko']) {
    const page = await openRemotePage({ lang, savedPaired: '1', autoAuth: false });
    page.socket.onopen();
    page.socket.onmessage({ data: JSON.stringify({ type: 'auth', ok: false, reason: 'locked' }) });
    assert.doesNotMatch(
      page.element('pin-error').textContent,
      /重新生成|重新產生|regenerate|genera otro|générez|erstelle .* neuen|再生成|다시 생성/i,
      `${lang} errPinLocked must not ask to manually regenerate the code`,
    );
  }
  // Accessibility, theme, reduced-motion, no-external-resource, and localization regressions.
  const css = await readFile(new URL('../../shared/assets/remote-input/style.css', import.meta.url), 'utf8');
  assert.doesNotMatch(source, /sLinux hostrá/);
  assert.doesNotMatch(html, /(?:src|href)\s*=\s*["'](?:https?:)?\/\//i);
  assert.doesNotMatch(css, /url\(\s*["']?(?:https?:)?\/\//i);
  assert.match(html, /id="pin-error"[^>]*role="alert"/);
  assert.match(html, /id="status-bar"[^>]*role="status"/);
  assert.match(html, /viewport-fit=cover/);
  assert.doesNotMatch(html, /user-scalable=no/);
  assert.match(css, /@media\s*\(prefers-color-scheme:\s*dark\)/);
  assert.match(css, /:focus-visible/);
  assert.match(css, /@media\s*\(prefers-reduced-motion:\s*reduce\)/);
  const reducedIntro = css.match(/@keyframes\s+ol-opacity-in\s*\{((?:[^{}]|\{[^{}]*\})*)\}/)?.[1];
  assert.ok(reducedIntro, 'reduced-motion entrance must name an existing animation');
  assert.match(reducedIntro, /opacity:\s*1\b/);
  assert.doesNotMatch(reducedIntro, /transform:|translate:|scale:/);
  assert.match(css, /@media\s*\(prefers-reduced-motion:\s*reduce\)[\s\S]*animation:\s*ol-opacity-in\b/);
  assert.match(css, /@media\s*\(max-width:\s*360px\)/);
  assert.match(css, /scrollbar-gutter:\s*stable/);
  assert.match(css, /#pin-error\[hidden\]\s*\{[^}]*display:\s*block\s*!important/s);
  assert.match(css, /@supports\s+selector\(::details-content\)/);
  assert.match(html, /class="status-indicator"/);
  assert.match(css, /\.btn-primary:active:not\(:disabled\)\s*\{[^}]*--accent-solid-bg-active/s);
  assert.match(css, /\.result-copy:active\s*\{[^}]*--blue-soft-active/s);
  // Repeated presses still need a visible change with scaling disabled.
  assert.match(css, /\.result-copy\.copied:active\s*\{\s*border-color:\s*var\(--ok\)/);
  assert.match(css, /#copy-cert-link\.copied:active\s*\{\s*border-color:\s*var\(--ok\)/);
  assert.match(css, /\.mode-btn:active:not\(\.active\)/);
  assert.match(css, /\.help-link:active\s*\{[^}]*--accent-solid-bg-active/s);

  const a11yPage = await openRemotePage({ lang: 'en', defaultMode: 'hold' });
  assert.equal(a11yPage.element('pin-error').attrs['aria-hidden'], 'true');
  assert.equal(a11yPage.element('mode-switch').attrs['aria-label'], 'Tap / Hold');
  assert.equal(a11yPage.element('btn-record').attrs['aria-pressed'], 'false');
  assert.equal(a11yPage.element('btn-record').attrs['aria-label'], 'Hold to talk');
  await a11yPage.start();
  assert.equal(a11yPage.element('btn-record').attrs['aria-pressed'], 'true');
  assert.equal(a11yPage.element('btn-record').attrs['aria-label'], 'Release to stop');
  a11yPage.socket.onmessage({ data: JSON.stringify({ type: 'status', kind: 'error' }) });
}

// Real handlers, deterministic platform replies and no access to any host clipboard.
for (const id of ['result-copy', 'copy-cert-link']) {
  const expected = id === 'result-copy' ? '字典 · foo_bar\n  0123' : 'https://localhost:8443/cert.mobileconfig';
  const writes = [];
  const page = await openRemotePage({
    lang: 'en',
    clipboard: { writeText(text) { writes.push(text); return Promise.reject(new Error('denied')); } },
  });
  page.socket.onmessage({ data: JSON.stringify({ type: 'result', text: expected }) });
  const button = page.element(id);
  const live = page.element(id === 'result-copy' ? 'result-copy-status' : 'copy-cert-status');
  for (const fallback of [false, 'throws', true]) {
    let invoked = 0;
    page.document.execCommand = (command) => {
      assert.equal(command, 'copy');
      assert.equal([...page.document.body.children][0]?.value, expected);
      invoked++;
      if (fallback === 'throws') throw new Error('unsupported');
      return fallback;
    };
    button.listeners.click();
    await page.flush();
    assert.equal(invoked, 1);
    assert.equal(page.document.body.children.size, 0, 'temporary textarea must be removed');
    assert.equal(button.classList.contains('copy-failed'), fallback !== true);
    assert.equal(button.textContent, fallback === true ? 'Copied ✓' : 'Copy failed');
    assert.equal(live.textContent, button.textContent);
  }
  assert.deepEqual(writes, [expected, expected, expected]);
  await page.advance(1500);
  assert.equal(button.classList.contains('copied'), false);
  assert.equal(live.textContent, '');
}

for (const [lang, failure] of [
  ['zh-CN', '复制失败'], ['zh-TW', '複製失敗'], ['en', 'Copy failed'], ['es', 'Error al copiar'],
  ['fr', 'Échec de la copie'], ['de', 'Kopieren fehlgeschlagen'], ['ja', 'コピー失敗'], ['ko', '복사 실패'],
]) {
  const page = await openRemotePage({ lang });
  page.socket.onmessage({ data: JSON.stringify({ type: 'result', text: 'sample' }) });
  const button = page.element('result-copy');
  page.document.execCommand = () => false;
  button.listeners.click();
  await page.flush();
  assert.equal(button.textContent, failure, lang);
  assert.equal(button.classList.contains('copy-failed'), true);
  assert.equal(page.document.body.children.size, 0);
}

{
  let rejectOld;
  const writes = [];
  const page = await openRemotePage({
    lang: 'en',
    clipboard: {
      writeText(text) {
        writes.push(text);
        return writes.length === 1 ? new Promise((_, reject) => { rejectOld = reject; }) : Promise.resolve();
      },
    },
  });
  let fallbacks = 0;
  page.document.execCommand = () => { fallbacks++; return true; };
  const button = page.element('result-copy');
  const show = (text) => page.socket.onmessage({ data: JSON.stringify({ type: 'result', text }) });
  show('old');
  button.listeners.click();
  show('new');
  button.listeners.click();
  await page.flush();
  assert.deepEqual(writes, ['old', 'new']);
  assert.equal(button.classList.contains('copied'), true);
  rejectOld(new Error('old request failed'));
  await page.flush();
  assert.equal(fallbacks, 0, 'an obsolete copy must not replace the new clipboard');
  assert.equal(button.classList.contains('copied'), true);
  show('next');
  assert.equal(button.classList.contains('copied'), false, 'new results must not inherit the prior receipt');
}

console.log('remote-input-audio-queue.test.mjs passed');
