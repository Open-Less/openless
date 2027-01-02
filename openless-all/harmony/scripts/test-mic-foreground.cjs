const assert = require('node:assert/strict');
const ts = require('typescript');
const source = require('node:fs').readFileSync(require('node:path').join(__dirname, '../entry/src/main/ets/pages/SettingsPage.ets'), 'utf8');
const methods = ['micDeviceNotice', 'micIndex', 'pickMicrophoneOption', 'pickMicrophone', 'toggleMicTest', 'stopMicTest', 'onMicForeground', 'loadMicPermission', 'requestMic', 'openMicSettings', 'refreshMicrophones', 'reload'].map(name => {
  const start = source.search(new RegExp('  private (?:async )?' + name + '[(]'));
  assert.ok(start >= 0, name);
  return source.slice(start, source.indexOf('\n  }', start) + 4);
});
const js = ts.transpileModule('class Page { ' + methods.join('\n') + ' }', { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
const api = {}; const notes = [];
const apiSource = require('node:fs').readFileSync(require('node:path').join(__dirname, '../entry/src/main/ets/data/Api.ets'), 'utf8');
const wrappers = ['value', 'requestMicrophone', 'openSystemMicrophoneSettings'].map(name => {
  const start = apiSource.search(new RegExp('  (?:private )?static async ' + name + '[(]'));
  assert.ok(start >= 0, name);
  return apiSource.slice(start, apiSource.indexOf('\n  }', start) + 4);
});
const compiledApi = ts.transpileModule('class Api { ' + wrappers.join('\n') + ' }', { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
const BridgeApi = new Function(compiledApi + '; return Api')();
const ctrl = { GrantStatus: { PERMISSION_GRANTED: 0 }, createAtManager: () => ({ checkAccessTokenSync: () => 0 }) };
const Page = new Function('Api', 'notify', 'abilityAccessCtrl', js + '; return Page')(api, msg => notes.push(msg), ctrl);
const page = Object.assign(new Page(), { reloadEpoch: 0, micPermissionEpoch: 0, viewActive: true, appForeground: true,
  getUIContext: () => ({ getHostContext: () => ({ applicationInfo: { accessTokenId: 1 } }) }) });
(async () => {
  const host = require('node:fs').readFileSync(require('node:path').join(__dirname, '../entry/src/main/ets/HarmonyApi.ets'), 'utf8');
  const start = host.indexOf('  private async requestMicrophone(');
  assert.ok(start >= 0);
  const body = host.slice(start, host.indexOf('\n  }', start) + 4);
  const compiled = ts.transpileModule('class Host { ' + body + ' }', { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const result = { permissions: ['ohos.permission.MICROPHONE'], authResults: [0] };
  const Host = new Function('abilityAccessCtrl', compiled + '; return Host')({
    GrantStatus: { PERMISSION_GRANTED: 0, PERMISSION_DENIED: -1 },
    createAtManager: () => ({ requestPermissionsFromUser: async () => result })
  });
  const system = Object.assign(new Host(), { context: {} });
  assert.equal(await system.requestMicrophone(), 'granted');
  result.authResults = [-1];
  assert.equal(await system.requestMicrophone(), 'denied');
  for (const codes of [[2], [], [0, -1], [99]]) {
    result.authResults = codes;
    await assert.rejects(system.requestMicrophone(), /麦克风/);
  }
  result.permissions = ['ohos.permission.CAMERA']; result.authResults = [0];
  await assert.rejects(system.requestMicrophone(), /麦克风/);
  {
    const start = host.indexOf('  private async stopMonitor(');
    const end = host.indexOf('\n  }', host.indexOf('  private async startMonitor(', start));
    assert.ok(start >= 0 && end > start);
    const body = ts.transpileModule('class Monitor {' + host.slice(start, end + 4) + '}', { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
    for (const phase of ['release', 'start', 'restart']) {
      const gate = Promise.withResolvers();
      const entered = Promise.withResolvers();
      let creates = 0, releases = 0, readData;
      const storage = new Map();
      storage.setOrCreate = storage.set;
      const audio = new Proxy({ createAudioCapturer: async () => {
        creates++;
        return { on(event, callback) { readData = callback; }, start() { entered.resolve(); return gate.promise; }, stop() {}, release() { releases++; } };
      } }, { get: (obj, k) => obj[k] ?? {} });
      let now = 1000;
      const Monitor = new Function('audio', 'AppStorage', 'Date', body + '; return Monitor')(audio, storage, { now: () => now });
      const monitor = Object.assign(new Monitor(), { monitorEpoch: 0, voicePhase: 'idle', microphoneStatus: () => 'granted' });
      if (phase === 'release') monitor.capturer = { stop() {}, release() { entered.resolve(); return gate.promise; } };
      const starting = monitor.startMonitor('');
      await entered.promise;
      const sample = new Int16Array([4096, -4096]).buffer;
      if (phase === 'restart') {
        gate.resolve();
        await starting;
        const oldFrame = readData;
        oldFrame(sample);
        assert.equal(storage.get('micLevel'), 0.5);
        now += 10;
        await monitor.startMonitor('');
        assert.equal(releases, 1);
        readData(new Int16Array([2048]).buffer);
        assert.equal(storage.get('micLevel'), 0.25);
        now += 99;
        readData(sample);
        assert.equal(storage.get('micLevel'), 0.25);
        now++;
        oldFrame(sample);
        assert.equal(storage.get('micLevel'), 0.25);
        readData(sample);
        assert.equal(storage.get('micLevel'), 0.5);
        await monitor.stopMonitor();
        assert.equal(releases, 2);
        assert.equal(storage.get('micLevel'), 0);
        continue;
      }
      if (phase === 'start') {
        readData(sample);
        assert.equal(storage.get('micLevel'), 0.5);
      }
      const stop = monitor.stopMonitor();
      if (phase === 'start') {
        assert.equal(storage.get('micLevel'), 0);
        assert.equal(monitor.lastLevelEvent, 0);
        readData(sample);
        assert.equal(storage.get('micLevel'), 0);
      }
      await stop;
      gate.resolve();
      await assert.rejects(starting, /已取消/, phase);
      assert.equal(creates, phase === 'release' ? 0 : 1);
      assert.equal(releases, creates);
      assert.equal(storage.get('microphoneMonitorBusy'), false);
    }
  }
  BridgeApi.bridge = { invokeAsync: async command => JSON.stringify({ ok: false, error: command + ' failed' }) };
  await assert.rejects(BridgeApi.requestMicrophone(), /request_microphone_permission failed/);
  await assert.rejects(BridgeApi.openSystemMicrophoneSettings(), /open_system_settings failed/);
  for (const value of ['denied', 'granted', null]) {
    BridgeApi.bridge.invokeAsync = async () => JSON.stringify({ ok: true, value });
    if (value === null) await assert.rejects(BridgeApi.requestMicrophone(), /麦克风/);
    else assert.equal(await BridgeApi.requestMicrophone(), value);
  }
  await BridgeApi.openSystemMicrophoneSettings();
  for (const method of ['requestMic', 'openMicSettings']) {
    const delayed = Promise.withResolvers();
    api.requestMicrophone = api.openSystemMicrophoneSettings = () => delayed.promise;
    page.micPermission = 'indeterminate'; page.error = '';
    const request = page[method](); page.onMicForeground();
    if (method === 'requestMic') delayed.resolve('denied'); else delayed.reject(new Error('late'));
    await request;
    assert.equal(page.micPermission, 'granted'); assert.equal(page.error, ''); assert.equal(notes.length, 0);
  }
  for (const outcome of ['granted', 'denied', 'error']) {
    const delayed = Promise.withResolvers();
    api.requestMicrophone = () => delayed.promise;
    page.micPermission = 'indeterminate';
    const pending = page.requestMic();
    page.viewActive = false;
    page.micPermissionEpoch++;
    page.error = 'new page';
    page.viewActive = true;
    const count = notes.length;
    if (outcome === 'error') delayed.reject(new Error('late'));
    else delayed.resolve(outcome);
    await pending;
    assert.equal(page.micPermission, 'indeterminate');
    assert.equal(page.error, 'new page');
    assert.equal(notes.length, count);
  }
  page.error = '';
  api.requestMicrophone = async () => 'denied';
  await page.requestMic(); assert.equal(page.micPermission, 'denied');
  const grantedManager = ctrl.createAtManager;
  ctrl.createAtManager = () => ({ checkAccessTokenSync: () => -1 });
  page.onMicForeground();
  assert.equal(page.micPermission, 'denied');
  let opened = 0;
  api.openSystemMicrophoneSettings = async () => { opened++; };
  await page.requestMic();
  assert.equal(opened, 1); assert.equal(page.micPermission, 'denied');
  page.micPermission = 'unknown'; page.onMicForeground();
  assert.equal(page.micPermission, 'indeterminate');
  page.micPermission = 'denied'; ctrl.createAtManager = grantedManager;
  api.openSystemMicrophoneSettings = async () => {};
  await page.requestMic(); assert.equal(page.micPermission, 'granted');
  notes.length = 0;
  page.micDevicesEpoch = 0; page.micGeneration = 0;
  Object.assign(page, { route: 'settings-models', prefs: {}, micTesting: false, micChanging: false });
  let starts = 0, stops = 0;
  const starting = Promise.withResolvers();
  api.startMicrophoneMonitor = () => { starts++; return starting.promise; };
  api.stopMicrophoneMonitor = async () => { stops++; };
  const pending = page.toggleMicTest();
  page.appForeground = false; page.onMicForeground();
  page.appForeground = true; page.onMicForeground();
  page.error = 'newer'; starting.resolve(); await pending;
  assert.equal(page.error, 'newer'); assert.equal(stops, 1); assert.equal(page.micTesting, false);
  await page.toggleMicTest(); assert.equal(page.micTesting, true);
  const stopping = Promise.withResolvers();
  api.stopMicrophoneMonitor = () => { stops++; return stopping.promise; };
  page.appForeground = false; page.onMicForeground(); page.onMicForeground();
  page.appForeground = true; page.onMicForeground(); await page.toggleMicTest();
  assert.equal(stops, 2); assert.equal(starts, 2);
  stopping.resolve(); await new Promise(resolve => setImmediate(resolve));
  assert.equal(page.micTesting, false); assert.equal(page.micChanging, false);
  page.appForeground = false; await page.toggleMicTest(); assert.equal(starts, 2);
  page.appForeground = true;
  await page.toggleMicTest();
  api.stopMicrophoneMonitor = async () => { throw new Error('stop failed'); };
  await page.toggleMicTest();
  assert.equal(page.micTesting, true); assert.equal(page.micChanging, false);
  assert.equal(page.error, 'stop failed');
  api.stopMicrophoneMonitor = async () => { stops++; };
  await page.toggleMicTest();
  assert.equal(page.micTesting, false); assert.equal(starts, 3);
  for (const method of ['requestMic', 'openMicSettings']) {
    for (const phase of ['current', 'refresh', 'other']) {
      const late = Promise.withResolvers();
      api.requestMicrophone = api.openSystemMicrophoneSettings = () => late.promise;
      page.micPermission = 'indeterminate'; page.error = '';
      const count = notes.length;
      const action = page[method]();
      if (phase === 'refresh') {
        api.microphoneDevices = async () => { throw new Error('device failure'); };
        await page.refreshMicrophones();
      } else if (phase === 'other') page.error = 'new failure';
      late.reject(new Error('permission failure'));
      await action;
      assert.equal(page.error, phase === 'current' ? 'permission failure' :
        phase === 'refresh' ? 'device failure' : 'new failure', method + phase);
      assert.equal(notes.length - count, phase === 'current' && method === 'requestMic' ? 1 : 0);
    }
  }
  const permission = Promise.withResolvers();
  api.requestMicrophone = () => permission.promise;
  page.micPermission = 'indeterminate'; page.error = 'device failure';
  const authorizing = page.requestMic();
  api.microphoneDevices = async () => { throw new Error('device failure'); };
  await page.refreshMicrophones(); permission.resolve('granted'); await authorizing;
  assert.equal(page.micPermission, 'granted'); assert.equal(page.error, 'device failure');
  for (const outcome of ['success', 'failure', 'leave']) {
    const delayed = Promise.withResolvers();
    api.microphoneDevices = () => delayed.promise;
    const pending = page.refreshMicrophones();
    api.microphoneDevices = async () => ['USB'];
    if (outcome === 'leave') page.viewActive = false;
    else await page.refreshMicrophones();
    const count = notes.length;
    if (outcome === 'failure') delayed.reject(new Error('obsolete'));
    else delayed.resolve(['old']);
    await pending;
    assert.deepEqual(page.microphones, ['USB']);
    assert.equal(page.error, ''); assert.equal(notes.length, count);
    page.viewActive = true;
  }
  for (const phase of ['background', 'returned', 'new-error']) {
    for (const failed of [false, true]) {
      const delayed = Promise.withResolvers();
      api.microphoneDevices = () => delayed.promise;
      page.microphones = ['USB']; page.error = '';
      const count = notes.length;
      const reading = page.refreshMicrophones();
      if (phase !== 'new-error') {
        page.appForeground = false; page.onMicForeground();
        if (phase === 'returned') { page.appForeground = true; page.onMicForeground(); }
      }
      page.error = 'new failure';
      if (failed) delayed.reject(new Error('old failure'));
      else delayed.resolve(['B']);
      await reading;
      assert.equal(page.error, 'new failure', phase);
      if (phase !== 'new-error') {
        assert.deepEqual(page.microphones, ['USB'], phase);
        assert.equal(notes.length, count, phase);
      }
      page.appForeground = true;
    }
  }
  page.settingsRevision = 1; page.error = '';
  page.refreshPreferences = page.loadSyncStatus = page.loadUpdateChannel = async () => {};
  page.applyCurrentAppearance = () => {};
  api.startupSnapshot = api.platformCapabilities = async () => ({});
  const history = Promise.withResolvers();
  api.history = () => history.promise;
  const initial = page.reload();
  await new Promise(resolve => setImmediate(resolve));
  api.microphoneDevices = async () => { throw new Error('manual failure'); };
  await page.refreshMicrophones();
  history.resolve([]); await initial;
  assert.equal(page.error, 'manual failure');
  api.microphoneDevices = async () => ['USB'];
  const later = Promise.withResolvers();
  api.history = () => later.promise;
  const second = page.reload();
  await new Promise(resolve => setImmediate(resolve));
  api.microphoneDevices = async () => { throw new Error('manual failure'); };
  await page.refreshMicrophones(); later.resolve([]); await second;
  assert.equal(page.error, 'manual failure', 'same message, newer attempt');
  const startup = Promise.withResolvers();
  api.startupSnapshot = () => startup.promise;
  const leaving = page.reload(); await new Promise(resolve => setImmediate(resolve));
  page.viewActive = false; startup.reject(new Error('late initialization')); await leaving;
  assert.equal(page.error, 'manual failure');
  for (const phase of ['normal', 'failed', 'hidden', 'reentered', 'background']) {
    const pending = Promise.withResolvers();
    const view = Object.assign(new Page(), { viewActive: true, appForeground: true, micGeneration: 0,
      route: 'settings-models', writeString: () => pending.promise });
    const count = notes.length;
    const saving = view.pickMicrophone('USB');
    if (phase === 'hidden') view.viewActive = false;
    if (phase === 'reentered') view.micGeneration++;
    if (phase === 'background') view.appForeground = false;
    pending.resolve(phase !== 'failed'); await saving;
    const expected = phase === 'normal' ? ['已切换麦克风：USB'] : phase === 'failed' ? ['切换麦克风失败'] : [];
    assert.deepEqual(notes.slice(count), expected, phase);
  }
  const saved = Object.assign(new Page(), { prefs: { microphoneDeviceName: 'USB' }, microphones: ['A'] });
  assert.equal(saved.micIndex(), -1);
  assert.equal(saved.micDeviceNotice(), '未检测到已选麦克风，原设置已保留');
  saved.microphones = ['A', 'USB'];
  assert.equal(saved.micIndex(), 2);
  assert.equal(saved.micDeviceNotice(), '');
  saved.microphones = [];
  assert.equal(saved.micIndex(), -1);
  assert.equal(saved.micDeviceNotice(), '未检测到已选麦克风，原设置已保留');
  saved.prefs.microphoneDeviceName = '';
  assert.equal(saved.micIndex(), 0);
  assert.match(saved.micDeviceNotice(), /系统默认/);
  const picks = [];
  const picker = Object.assign(new Page(), { microphones: ['B', 'A'], pickMicrophone: name => picks.push(name) });
  picker.pickMicrophoneOption(1, 'A');
  picker.microphones = ['B'];
  picker.pickMicrophoneOption(1, 'A');
  picker.pickMicrophoneOption(0, '系统默认');
  assert.deepEqual(picks, ['A', '']);
  console.log('microphone foreground and delayed permissions PASS');
})().catch(e => { console.error(e); process.exitCode = 1; });
