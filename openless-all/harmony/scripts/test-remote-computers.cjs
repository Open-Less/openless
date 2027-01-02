// node >=22.13, offline: load real ArkTS logic twice with only the platform APIs mocked.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const { stripTypeScriptTypes } = require('node:module');
const read = name => fs.readFileSync(path.join(__dirname, '../entry/src/main/ets', name + '.ets'), 'utf8');
const source = stripTypeScriptTypes(read('imeactor/RemoteComputerStore').replace(/^import .*$/gm, '').replace(/^export /gm, ''));
const records = new Map();
const tag = new Proxy({}, { get: (_, name) => name });
const decode = data => new TextDecoder().decode(data);
const asset = {
  Tag: tag, ReturnType: tag, Accessibility: tag, ConflictResolution: tag,
  add(row) {
    assert.equal(row.get('ACCESSIBILITY'), 'DEVICE_UNLOCKED');
    records.set(decode(row.get('ALIAS')), row);
  },
  remove(q) { records.delete(decode(q.get('ALIAS'))); },
  query(q) {
    if (q.get('RETURN_TYPE') === 'ATTRIBUTES') {
      const label = decode(q.get('DATA_LABEL_NORMAL_1'));
      return [...records.values()].filter(row => decode(row.get('ALIAS')).startsWith(label + '/'))
        .map(row => new Map([['ALIAS', row.get('ALIAS')]]));
    }
    const requestedAlias = q.get('ALIAS');
    return requestedAlias ? (records.has(decode(requestedAlias)) ? [records.get(decode(requestedAlias))] : []) : [];
  }
};
const calls = [];
let reply = { ok: true, value: { connected: true } };
const failingEndpoints = new Set();
let failedDisconnects = 0;
const nativeHost = { invokeAsync(command, args) {
  assert.equal(command, 'remote_text'); const parsed = JSON.parse(args); calls.push(parsed);
  if (parsed.action === 'status') return JSON.stringify({ ok: true, value: { connected: true } });
  if (parsed.action === 'connect' && failingEndpoints.has(parsed.endpoint)) return JSON.stringify({ ok: false, value: {} });
  if (parsed.action === 'disconnect' && failedDisconnects > 0) {
    failedDisconnects--;
    return JSON.stringify({ ok: false, value: {} });
  }
  return JSON.stringify(reply);
} };
const util = { TextEncoder: class { encodeInto(text) { return new TextEncoder().encode(text); } },
  TextDecoder: { create: () => ({ decodeWithStream: decode }) } };
function processView() {
  return Function('asset', 'util', 'nativeHost', source + '\nreturn { parseRemoteQr, remoteComputers, saveComputer, savedPairing, forgetComputer, connectComputer, computerConnected, disconnectComputer, sendComputerText, validComputerText };')(asset, util, nativeHost);
}
(async () => {
  const page = processView(), ime = processView();
  const fp = 'a'.repeat(64), endpoint = '192.168.2.1:8443';
  const qr = `openless-remote://${endpoint}?pin=012345&ips=10.0.0.4,192.168.2.1&mdns=host.local&fp=${fp}`;
  const pair = page.parseRemoteQr(qr);
  assert.deepEqual(pair.endpoints, [endpoint, '10.0.0.4:8443']);
  assert.deepEqual(page.parseRemoteQr(JSON.stringify(pair)), pair);
  const legacyPair = page.parseRemoteQr(JSON.stringify({ endpoint, pair_code: pair.pair_code, cert_sha256: fp }));
  assert.equal(legacyPair.endpoint, endpoint, 'legacy single-address pairing JSON still parses');
  assert.equal(legacyPair.endpoints, undefined, 'legacy pairing JSON carries no endpoints list');
  const hostnamePair = page.parseRemoteQr(qr.replace(endpoint, 'host.local:8443'));
  assert.deepEqual(hostnamePair.endpoints, ['host.local:8443', '10.0.0.4:8443', '192.168.2.1:8443']);
  for (const invalid of [qr + '&pin=123456', qr.replace(fp, ''), qr.replace('012345', '12345'),
    qr.replace('8443', '65536')]) {
    assert.throws(() => page.parseRemoteQr(invalid));
  }
  assert.deepEqual(page.parseRemoteQr(`openless-remote://${endpoint}?pin=012345&ips=8.8.8.8&fp=${fp}`).endpoints,
    [endpoint], 'unsafe alternate addresses are excluded while the primary remains valid');
  await page.saveComputer(pair, false);
  assert.deepEqual(await ime.remoteComputers(), [endpoint]);
  assert.ok(decode(records.get('openless.remote.computer.v1/' + endpoint).get('SECRET')).includes(pair.pair_code));
  assert.deepEqual(await ime.savedPairing(endpoint), pair, 'legacy remember=false still writes secure storage');
  const stored = await ime.savedPairing(endpoint);
  assert.deepEqual(stored.endpoints, pair.endpoints);
  // Legacy migration: seed a pre-multi-address record (endpoint only, no
  // endpoints list) under the same alias, then re-save the multi-address
  // pairing. The record must migrate in place: same single alias, endpoints
  // list preserved verbatim, primary address unchanged.
  records.set('openless.remote.computer.v1/' + endpoint, new Map([
    ['ACCESSIBILITY', 'DEVICE_UNLOCKED'],
    ['ALIAS', new TextEncoder().encode('openless.remote.computer.v1/' + endpoint)],
    ['SECRET', new TextEncoder().encode(JSON.stringify({ endpoint, pair_code: pair.pair_code, cert_sha256: fp }))],
    ['DATA_LABEL_NORMAL_1', new TextEncoder().encode('openless.remote.computer.v1')]
  ]));
  const legacyStored = await ime.savedPairing(endpoint);
  assert.equal(legacyStored.endpoint, endpoint);
  assert.equal(legacyStored.endpoints, undefined, 'legacy stored record has no endpoints list');
  await page.saveComputer(pair, true);
  assert.deepEqual((await ime.savedPairing(endpoint)).endpoints, pair.endpoints,
    're-saving a migrated legacy record preserves the multi-address list');
  assert.deepEqual(await ime.remoteComputers(), [endpoint], 'migration keeps exactly one alias per computer');
  // Multi-address record keyed by its primary endpoint: saving a pairing
  // whose primary is the second address creates a second alias (one record
  // per primary), and savedPairing must be read back by that primary, not
  // by a secondary address listed inside the record.
  const second = '10.1.1.2:8443';
  await page.saveComputer({ ...pair, endpoint: second, endpoints: [second, endpoint] }, true);
  assert.deepEqual(await ime.remoteComputers(), [second, endpoint].sort(),
    'remoteComputers lists one sorted alias per saved primary endpoint');
  const multiAddress = await ime.savedPairing(second);
  assert.deepEqual(multiAddress.endpoints, [second, endpoint],
    'record read by its primary retains the supplied address list verbatim');
  assert.equal((await ime.savedPairing(endpoint)).endpoint, endpoint,
    'the first record is still addressed by its own primary endpoint');
  // Connection fallback: first address refuses, second succeeds.
  const connectBase = calls.length;
  failingEndpoints.add(second);
  failedDisconnects = 2;
  await assert.rejects(ime.connectComputer(multiAddress));
  await assert.rejects(ime.sendComputerText('未连接', second, fp), /changed_device/);
  assert.deepEqual(calls.slice(connectBase).map(call => call.action), ['connect', 'disconnect', 'disconnect']);
  const retryBase = calls.length;
  failedDisconnects = 1;
  await ime.connectComputer(multiAddress);
  failingEndpoints.clear();
  assert.deepEqual(calls.slice(retryBase).map(call => call.action), ['connect', 'disconnect', 'disconnect', 'connect']);
  assert.deepEqual(calls.slice(retryBase).filter(call => call.action === 'connect').map(call => call.endpoint),
    [second, endpoint], 'connect tries each listed address in order until one succeeds');
  assert.equal(multiAddress.endpoint, endpoint, 'connection records the address that succeeded');
  assert.deepEqual(multiAddress.endpoints, [second, endpoint], 'connection keeps the full address list for later sends');
  assert.equal(calls.at(-1).pin, '012345');
  for (const invalid of ['', '   ', 'a\nb', 'a\u2028b', '汉'.repeat(1366)]) assert.equal(ime.validComputerText(invalid), false);
  const missingAck = calls.length;
  await assert.rejects(ime.sendComputerText('试发', endpoint, fp), /missing_ack/);
  assert.deepEqual(calls.slice(missingAck).map(c => c.action), ['send', 'disconnect']);
  await assert.rejects(ime.sendComputerText('断开后不发送', endpoint, fp), /changed_device/);
  assert.equal(calls.length, missingAck + 2, 'no native send while unbound');
  await ime.connectComputer(multiAddress);
  assert.deepEqual(calls.slice(missingAck).map(c => c.action), ['send', 'disconnect', 'connect']);
  assert.equal(calls.at(-1).endpoint, endpoint);
  assert.equal(calls.filter(item => item.action === 'send').length, 1);
  reply = { ok: true, value: { ack: true } };
  await ime.sendComputerText('确认上屏', endpoint, fp);
  assert.deepEqual(calls.at(-1), { action: 'send', endpoint, fingerprint: fp, text: '确认上屏' });
  const limit = '\u{1F600}'.repeat(1024);
  for (const text of [' ', ' 中文 ', limit]) {
    await ime.sendComputerText(text, endpoint, fp);
    assert.equal(calls.at(-1).text, text);
  }
  const beforeInvalid = calls.length;
  for (const text of ['  ', '\u3000', limit + 'a']) {
    await assert.rejects(ime.sendComputerText(text, endpoint, fp), /invalid_text/);
  }
  assert.equal(calls.length, beforeInvalid);
  await page.forgetComputer(endpoint);
  assert.deepEqual(await ime.remoteComputers(), ['10.1.1.2:8443']);
  await assert.rejects(ime.savedPairing(endpoint));
  const ui = read('pages/RemoteMicrophonePage');
  // UI-only contract: the pairing page follows the shared settings chrome
  // (secondary-page back header, gutter column, kit buttons/rows, tokens).
  assert.match(ui, /import \{ IconButton, PrimaryButton, TextButton, TonalButton \} from '..\/components\/Kit';/);
  assert.match(ui, /IconButton\(\{ symbol: 'chevron_left', onTap: \(\) => this\.getUIContext\(\)\.getRouter\(\)\.back\(\) \}\)/);
  assert.match(ui, /\.accessibilityText\('返回'\)/);
  assert.match(ui, /fontSize\(Type\.navTitle\)\.lineHeight\(Leading\.navTitle\)/);
  assert.match(ui, /\.height\(52\)/);
  assert.match(ui, /Layout\.gutter\(this\.bpValue\(\)\)/);
  assert.match(ui, /Layout\.contentMax\(this\.bpValue\(\)\)/);
  assert.match(ui, /PrimaryButton\(\{ label: '发送到电脑'/);
  assert.match(ui, /TonalButton\(\{ label: '扫描电脑二维码'/);
  assert.match(ui, /PrimaryButton\(\{ label: this\.microphone \? '连接麦克风' : '配对电脑'/);
  assert.match(ui, /TextButton\(\{ label: '断开连接'/);
  assert.match(ui, /TextButton\(\{ label: '忘记'/);
  assert.match(ui, /TextButton\(\{ label: this\.microphone \? '返回键盘配对' : '使用远程麦克风'/);
  assert.match(ui, /constraintSize\(\{ minHeight: 56 \}\)/);
  assert.match(ui, /\.scrollBar\(BarState\.Off\)\.edgeEffect\(EdgeEffect\.Spring\)/);
  assert.doesNotMatch(ui, /Button\('返回'\)/);
  assert.doesNotMatch(ui, /fontSize\(20\)/);
  assert.doesNotMatch(ui, /Button\('扫描电脑二维码'\)/);
  assert.doesNotMatch(ui, /\{ space: 20 \}/);
  assert.doesNotMatch(ui, /remember: boolean/);
  assert.match(ui, /await connectComputer\(pairing\);[\s\S]*await saveComputer\(pairing\);/);
  assert.equal(read('HarmonyApi').match(/command === 'remote_text'/g).length, 2);
  const panel = read('components/ime/ImeFunctionPanels');
  // Execute the panel's real lifecycle, menu selection and confirmation handlers.
  const methods = panel.split('export struct RemoteComputerPanel {')[1].split('@Builder closeButton()')[0]
    .replace(/@(Link|State) /g, '');
  const body = stripTypeScriptTypes('class Panel {' + methods + '}');
  let selected = '本次选择', dialog;
  let binding = 1;
  const session = { privacyRestricted: () => false, remoteSelectionText: () => selected, bindingVersion: () => binding };
  const Panel = Function('session', 'store', `const { remoteComputers, savedPairing, connectComputer, computerConnected, sendComputerText, validComputerText, disconnectComputer } = store; ${body}; return Panel;`)(session, ime);
  const keyboard = new Panel();
  keyboard.getUIContext = () => ({ showAlertDialog: args => { dialog = args; } });
  await page.saveComputer(pair, true);
  await keyboard.refreshDevices();
  assert.equal(keyboard.connected, false);
  assert.equal(keyboard.devices.length, 2);
  reply = { ok: true, value: { connected: true } };
  await keyboard.pickDevice(endpoint);
  assert.equal(keyboard.connected, true);
  assert.equal(calls.at(-1).endpoint, endpoint);
  const before = calls.length;
  keyboard.confirmSend();
  assert.equal(dialog.message, selected);
  dialog.primaryButton.action();
  assert.equal(calls.length, before);
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(calls.length, before, 'cancelled confirmation must stay cancelled');
  keyboard.confirmSend();
  binding++;
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(calls.length, before, 'identical selection in a different editor requires new confirmation');
  keyboard.confirmSend();
  selected = '已切换选区';
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  const probe = { action: 'status', endpoint, fingerprint: fp };
  assert.deepEqual(calls.slice(before), [probe], 'selection change after verification must not send');
  keyboard.confirmSend();
  reply = { ok: true, value: { ack: true } };
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(calls.at(-1).text, selected);
  const send = { action: 'send', endpoint, fingerprint: fp, text: selected };
  const confirmed = [probe, probe, send];
  assert.deepEqual(calls.slice(before), confirmed);
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(calls.slice(before), confirmed, 'completed confirmation cannot send twice');
  assert.equal(keyboard.notice,'已连接 · 实时仅发送本键盘确认的文字');
  for (const [value, notice] of [
    [{ ack: false, rejected: true }, /^已连接/],
    [{ ack: false, rejected: 'true' }, /未确认上屏/],
    [{ ack: true, rejected: true }, /未确认上屏/],
    [{ ack: false }, /未确认上屏/]
  ]) {
    const start = calls.length;
    keyboard.confirmSend();
    reply = { ok: true, value };
    dialog.secondaryButton.action();
    await new Promise(resolve => setImmediate(resolve));
    const definite = value.ack === false && value.rejected === true;
    assert.match(keyboard.notice, notice);
    assert.equal(keyboard.connected,definite);assert.equal(keyboard.busy,false);
    dialog.secondaryButton.action();
    await new Promise(resolve => setImmediate(resolve));
    if (definite) {assert.deepEqual(calls.slice(start),[probe,send]);continue;}
    assert.deepEqual(calls.slice(start), [probe, send, { action: 'disconnect' }, { action: 'disconnect' }]);
    reply = { ok: true, value: { connected: true } };
    await keyboard.pickDevice(endpoint);
    assert.equal(keyboard.connected, true);
  }
  const beforeForgetSend = calls.length;
  keyboard.confirmSend();
  await page.forgetComputer(endpoint);
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(keyboard.connected, false);
  assert.equal(calls.at(-1).action, 'disconnect');
  assert.equal(keyboard.notice, '未发送，请检查电脑配对和连接');
  assert.deepEqual(calls.slice(beforeForgetSend).map(call => call.action), ['disconnect']);
  assert.match(panel, /Text\('＋ 添加电脑'\)/);
  const pageBody = stripTypeScriptTypes('class Page {' + ui.split('struct RemoteMicrophonePage {')[1].split('  build()')[0].replace(/@State /g, '')
    .replace(/@StorageProp\([^)]*\)\s*/g, '') + '}');
  const Page = Function('store', `const { remoteComputers, saveComputer, savedPairing, forgetComputer, connectComputer, sendComputerText, validComputerText, disconnectComputer } = store; ${pageBody}; return Page;`)(page);
  const screen = new Page();
  screen.getUIContext = () => ({ getRouter: () => ({ getParams: () => ({}) }) });
  const pendingLists = [];
  const RacePage = Function('remoteComputers', 'forgetComputer', `${pageBody}; return Page;`)(
    () => new Promise((resolve, reject) => pendingLists.push({ resolve, reject })), async () => {});
  const race = new RacePage();
  race.getUIContext = screen.getUIContext;
  race.alive = true;
  const oldList = race.loadDevices();
  const freshList = race.loadDevices();
  pendingLists[1].resolve([second]); await freshList;
  pendingLists[0].resolve([endpoint]); await oldList;
  assert.deepEqual(race.devices, [second]);
  const beforeForget = race.loadDevices();
  await race.forget(second);
  pendingLists[2].resolve([second]); await beforeForget;
  assert.deepEqual(race.devices, []);
  const hidden = race.loadDevices();
  race.onPageHide();
  const hiddenStatus = race.state;
  pendingLists[3].reject(new Error('late')); await hidden;
  assert.equal(race.state, hiddenStatus);
  race.onPageShow();
  pendingLists[4].resolve([endpoint]);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(race.devices, [endpoint]);
  const connect = async address => {
    reply = { ok: true, value: { connected: true } };
    Object.assign(screen, { alive: true, endpoint: address, code: pair.pair_code, pin: fp, scanned: true });
    await screen.pairKeyboard();
    assert.equal(screen.target, address);
    assert.equal(screen.draft, '');
    assert.equal(screen.code, '');
    assert.equal(calls.at(-1).action, 'connect');
    const savedAfterPair = await ime.savedPairing(address);
    assert.equal(savedAfterPair.endpoint, address, 'pairKeyboard persists the pairing under the connected address');
    assert.equal(savedAfterPair.pair_code, pair.pair_code);
    assert.equal(savedAfterPair.cert_sha256, fp);
  };
  await connect(endpoint);
  await ime.forgetComputer(endpoint);
  screen.draft = '已移除不发';
  await screen.sendDraft();
  assert.equal(calls.filter(c => c.text === '已移除不发').length, 0);
  assert.equal(screen.target, '');
  assert.match(screen.state, /未发送/);
  await connect(endpoint);
  await ime.saveComputer({ ...pair, cert_sha256: 'b'.repeat(64) });
  screen.draft = '已更换不发';
  await screen.sendDraft();
  assert.equal(calls.filter(c => c.text === '已更换不发').length, 0);
  assert.equal(screen.target, '');
  await connect(endpoint);
  screen.draft = '仅本次发送';
  reply = { ok: true, value: { ack: true } };
  await Promise.all([screen.sendDraft(), screen.sendDraft()]);
  assert.equal(calls.filter(c => c.text === '仅本次发送').length, 1);
  assert.equal(calls.at(-1).endpoint, endpoint);
  assert.equal(screen.draft, '');
  screen.draft = '不可转发';
  await screen.disconnectText();
  assert.equal(screen.draft, '');
  assert.equal(calls.at(-1).action, 'disconnect');
  await connect('10.1.1.2:8443');
  screen.draft = '移除时清理';
  await screen.forget(screen.target);
  assert.equal(screen.target, '');
  assert.equal(screen.draft, '');
  await connect(endpoint);
  screen.draft = '离页清理';
  screen.onPageHide();
  assert.equal(screen.draft, '');
  assert.equal(screen.target, '');
  assert.equal(calls.at(-1).action, 'disconnect');
  await connect(endpoint);
  screen.draft = '明确拒绝';
  reply = { ok: true, value: { ack: false, rejected: true } };
  await screen.sendDraft();
  assert.equal(screen.state,'已连接到电脑');assert.equal(screen.target,endpoint);
  assert.equal(screen.busy,false);assert.equal(screen.retryDraft,'');assert.equal(screen.draft,'明确拒绝');
  screen.draft='新输入';reply={ok:true,value:{ack:true}};await screen.sendDraft();
  assert.equal(screen.state,'已连接到电脑');assert.equal(screen.busy,false);assert.equal(screen.draft,'');
  assert.equal(calls.filter(c=>c.text==='明确拒绝').length,1);
  assert.equal(calls.filter(c=>c.text==='新输入').length,1);
  screen.draft = '冲突回执';
  reply = { ok: true, value: { ack: true, rejected: true } };
  await screen.sendDraft();
  assert.match(screen.state, /未确认上屏/);
  assert.equal(screen.target, '');
  reply = { ok: true, value: { connected: true } };
  await screen.reconnect(endpoint);
  assert.equal(screen.draft, '冲突回执');
  assert.equal(calls.filter(c => c.text === '冲突回执').length, 1);
  screen.draft = '没有确认';
  reply = { ok: true, value: { ack: false } };
  await screen.sendDraft();
  assert.equal(screen.target, '');
  assert.equal(screen.draft, '');
  assert.match(screen.state, /未确认上屏/);
  assert.doesNotMatch(screen.state, /拼音|拒绝/);
  await ime.saveComputer({ ...pair, cert_sha256: 'b'.repeat(64) });
  reply = { ok: true, value: { connected: true } };
  await screen.reconnect(endpoint);
  assert.equal(screen.target, endpoint);
  assert.equal(screen.draft, '');
  assert.equal(screen.retryDraft, '');
  assert.equal(calls.filter(c => c.text === '没有确认').length, 1);
  await screen.disconnectText();
  await connect(endpoint);
  for (const value of [{ ack: true }, { ack: false, rejected: true }]) {
    const invoke = nativeHost.invokeAsync;
    const pending = Promise.withResolvers();
    const start = calls.length;
    nativeHost.invokeAsync = (command, args) => {
      const result = invoke(command, args);
      return JSON.parse(args).action === 'send' ? pending.promise : result;
    };
    try {
      screen.draft = '回执前离页';
      const sending = screen.sendDraft();
      await new Promise(resolve => setImmediate(resolve));
      assert.equal(calls.at(-1).action, 'send');
      screen.onPageHide();
      const status = screen.state;
      pending.resolve(JSON.stringify({ ok: true, value }));
      await sending;
      assert.equal(screen.state, status);
      assert.equal(screen.draft, '');
      assert.equal(screen.retryDraft, '');
      assert.equal(screen.busy, false);
      assert.deepEqual(calls.slice(start).map(c => c.action), ['send', 'disconnect']);
    } finally { nativeHost.invokeAsync = invoke; }
    await connect(endpoint);
  }
  screen.draft = '读取时离页';
  const checking = screen.sendDraft();
  screen.onPageHide();
  await checking;
  assert.equal(calls.filter(c => c.text === '读取时离页').length, 0);
  const add = asset.add;
  asset.add = () => { throw new Error('mock unavailable'); };
  reply = { ok: true, value: { connected: true } };
  Object.assign(screen, { alive: true, endpoint: second, code: pair.pair_code, pin: fp, scanned: true });
  try { await screen.pairKeyboard(); } finally { asset.add = add; }
  assert.match(screen.state, /未能保存/);
  screen.draft = '仅临时连接';
  reply = { ok: true, value: { ack: true } };
  await screen.sendDraft();
  assert.equal(calls.filter(c => c.text === '仅临时连接').length, 1);
  await screen.disconnectText();
  console.log('remote computer QR, opt-in storage, two process views, selection guard, ACK, temporary page session and cleanup passed');
})().catch(err => { console.error(err); process.exitCode = 1; });
