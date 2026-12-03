export {};

const assert = {
  equal(actual: unknown, expected: unknown) {
    if (actual !== expected) throw new Error(`Expected ${String(expected)}, got ${String(actual)}`);
  },
  deepEqual(actual: unknown, expected: unknown) {
    this.equal(JSON.stringify(actual), JSON.stringify(expected));
  },
  async rejects(promise: Promise<unknown>, pattern: RegExp) {
    try { await promise; } catch (error) {
      if (error instanceof Error && pattern.test(error.message)) return;
      throw error;
    }
    throw new Error('Expected promise rejection');
  },
};

const token = 'a'.repeat(64);
Object.defineProperty(globalThis, 'window', {
  configurable: true,
  value: {
    location: { search: '?bridge=http', protocol: 'http:', hostname: '127.0.0.1' },
    __openlessToken: token,
    localStorage: { getItem: () => 'zh-CN' },
    addEventListener: () => {},
  },
});
const streams: string[] = [];
class FakeEventSource {
  constructor(url: string) { streams.push(url); }
}
Object.defineProperty(globalThis, 'EventSource', { configurable: true, value: FakeEventSource });
const calls: { command: string; args: Record<string, unknown> }[] = [];
let savedStore: unknown;
let deviceTypography: unknown = null;
let refuseSave = false;
globalThis.fetch = async (_url, options) => {
  assert.equal((options!.headers as Record<string, string>)['X-OpenLess-Token'], token);
  const request = JSON.parse(options!.body as string);
  calls.push(request);
  let value: unknown = null;
  switch (request.command) {
    case 'get_startup_snapshot':
      value = { contractVersion: '2.0.0', backend: { running: true } };
      break;
    case 'get_linux_typography': value = deviceTypography; break;
    case 'set_linux_typography':
      if (refuseSave) return { json: async () => ({ ok: false, error: 'disk full' }) } as Response;
      value = deviceTypography = request.args.typography;
      break;
    case 'list_vocab_groups':
      value = ['user-one', [{ id: 'user-one', name: 'Work', phrases: [] }]];
      break;
    case 'list_vocab_presets':
      value = { custom: [{ id: 'user-one' }, { id: 'user-two' }], overrides: [], disabledBuiltinPresetIds: [] };
      break;
    case 'save_vocab_presets':
      savedStore = request.args.store;
      break;
  }
  return { json: async () => ({ ok: true, value }) } as Response;
};

const { invokeHttp } = await import('./httpBridge');
await invokeHttp('list_vocab_groups');
assert.deepEqual(streams, [`/api/events?token=${token}`]);
assert.equal(calls.length, 1);

// Linux deletion must use the real backend, not the browser-preview localStorage.
Object.defineProperty(globalThis, 'localStorage', {
  configurable: true,
  value: { getItem() { throw new Error('Linux must not access preview storage'); } },
});
const { deleteVocabGroup } = await import('./ipc/vocab');
await deleteVocabGroup('user-one');
assert.deepEqual(calls.slice(1).map(({ command }) => command).filter((command) =>
  command !== 'get_startup_snapshot' && command !== 'set_remote_locale'), [
  'list_vocab_groups', 'set_active_vocab_group', 'list_vocab_presets', 'save_vocab_presets',
]);
assert.deepEqual(calls.find(({ command }) => command === 'set_active_vocab_group')!.args, { id: null });
assert.deepEqual(savedStore, { custom: [{ id: 'user-two' }], overrides: [], disabledBuiltinPresetIds: [] });

// Fresh ports have unrelated localStorage. Only a main window may import the
// current origin's legacy value, and a failed save cannot replace device state.
const { initLinuxTypography, readTypography, saveTypography, TYPOGRAPHY_PRESETS } = await import('./typography');
const { emitHostEvent } = await import('./hostEventBus');
Object.defineProperty(globalThis, 'document', { configurable: true, value: {
  documentElement: { style: { setProperty() {}, removeProperty() {} } },
} });
window.dispatchEvent = () => true;
Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: {
  getItem: () => JSON.stringify(TYPOGRAPHY_PRESETS.reading),
} });
await initLinuxTypography(false);
assert.equal(deviceTypography, null);
await initLinuxTypography(true);
assert.deepEqual(readTypography(), TYPOGRAPHY_PRESETS.reading);
Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: { getItem: () => null } });
await initLinuxTypography(true);
assert.deepEqual(readTypography(), TYPOGRAPHY_PRESETS.reading);
await saveTypography(TYPOGRAPHY_PRESETS.technical);
refuseSave = true;
await assert.rejects(saveTypography(TYPOGRAPHY_PRESETS.native), /disk full/);
assert.deepEqual(readTypography(), TYPOGRAPHY_PRESETS.technical);
emitHostEvent('linux:typography-changed', JSON.stringify(TYPOGRAPHY_PRESETS.native));
assert.deepEqual(readTypography(), TYPOGRAPHY_PRESETS.native);

// Missing credentials fail closed before a command can be sent.
delete window.__openlessToken;
const count = calls.length;
await assert.rejects(invokeHttp('list_vocab_groups'), /session token unavailable/);
assert.equal(calls.length, count);
console.log('HTTP session authentication and Linux vocabulary deletion regressions passed');
