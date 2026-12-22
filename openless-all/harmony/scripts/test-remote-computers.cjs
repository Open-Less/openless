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
      return [...records.values()].map(row => new Map([['ALIAS', row.get('ALIAS')]]));
    }
    return [records.get(decode(q.get('ALIAS')))];
  }
};
const calls = [];
let reply = { ok: true, value: { connected: true } };
const nativeHost = { invokeAsync(command, args) {
  assert.equal(command, 'remote_text'); calls.push(JSON.parse(args)); return JSON.stringify(reply);
} };
const util = { TextEncoder: class { encodeInto(text) { return new TextEncoder().encode(text); } },
  TextDecoder: { create: () => ({ decodeWithStream: decode }) } };
function processView() {
  return Function('asset', 'util', 'nativeHost', source + '\nreturn { parseRemoteQr, remoteComputers, saveComputer, savedPairing, forgetComputer, connectComputer, disconnectComputer, sendComputerText, validComputerText };')(asset, util, nativeHost);
}
(async () => {
  const page = processView(), ime = processView();
  const fp = 'a'.repeat(64), endpoint = '192.168.2.1:8443';
  const qr = `openless-remote://${endpoint}?pin=012345&ips=192.168.2.1&mdns=host.local&fp=${fp}`;
  const pair = page.parseRemoteQr(qr);
  assert.deepEqual(page.parseRemoteQr(JSON.stringify(pair)), pair);
  assert.deepEqual(page.parseRemoteQr(qr.replace(endpoint, 'host.local:8443')), pair);
  for (const invalid of [qr + '&pin=123456', qr.replace(fp, ''), qr.replace('012345', '12345'), qr.replaceAll('192.168.2.1', '8.8.8.8'), qr.replace('8443', '65536')]) {
    assert.throws(() => page.parseRemoteQr(invalid));
  }
  await page.saveComputer(pair, false);
  assert.deepEqual(await ime.remoteComputers(), [endpoint]);
  assert.ok(!decode([...records.values()][0].get('SECRET')).includes(pair.pair_code));
  await assert.rejects(ime.savedPairing(endpoint));
  await page.saveComputer(pair, true);
  await page.saveComputer({ ...pair, endpoint: '10.1.1.2:8443' }, true);
  assert.deepEqual(await ime.remoteComputers(), ['10.1.1.2:8443', endpoint]);
  await ime.connectComputer(await ime.savedPairing(endpoint));
  assert.equal(calls.at(-1).endpoint, endpoint);
  assert.equal(calls.at(-1).fingerprint, fp);
  assert.equal(calls.at(-1).pin, '012345');
  for (const invalid of ['', '   ', 'a\nb', 'a\u2028b', '汉'.repeat(1366)]) assert.equal(ime.validComputerText(invalid), false);
  await assert.rejects(ime.sendComputerText('试发', endpoint, fp));
  assert.equal(calls.filter(item => item.action === 'send').length, 1);
  reply = { ok: true, value: { ack: true } };
  await ime.sendComputerText('确认上屏', endpoint, fp);
  assert.deepEqual(calls.at(-1), { action: 'send', endpoint, fingerprint: fp, text: '确认上屏' });
  await page.forgetComputer(endpoint);
  assert.deepEqual(await ime.remoteComputers(), ['10.1.1.2:8443']);
  await assert.rejects(ime.savedPairing(endpoint));
  const ui = read('pages/RemoteMicrophonePage');
  assert.match(ui, /remember: boolean = false/);
  assert.match(ui, /await connectComputer\(pairing\);[\s\S]*await saveComputer\(pairing, remember\)/);
  assert.equal(read('HarmonyApi').match(/command === 'remote_text'/g).length, 2);
  const panel = read('components/ime/ImeFunctionPanels');
  // Execute the panel's real lifecycle, menu selection and confirmation handlers.
  const methods = panel.split('export struct RemoteComputerPanel {')[1].split('@Builder closeButton()')[0]
    .replace(/@(Link|State) /g, '');
  const body = stripTypeScriptTypes('class Panel {' + methods + '}');
  let selected = '本次选择', dialog;
  const session = { privacyRestricted: () => false, remoteSelectionText: () => selected };
  const Panel = Function('session', 'store', `const { remoteComputers, savedPairing, connectComputer, sendComputerText, validComputerText, disconnectComputer } = store; ${body}; return Panel;`)(session, ime);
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
  keyboard.confirmSend();
  selected = '已切换选区';
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(calls.length, before);
  keyboard.confirmSend();
  reply = { ok: true, value: { ack: true } };
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(calls.at(-1).text, selected);
  assert.equal(calls.length, before + 1);
  keyboard.confirmSend();
  await page.forgetComputer(endpoint);
  dialog.secondaryButton.action();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(keyboard.connected, false);
  assert.equal(calls.at(-1).action, 'disconnect');
  assert.match(panel, /Text\('＋ 添加电脑'\)/);
  const pageBody = stripTypeScriptTypes('class Page {' + ui.split('struct RemoteMicrophonePage {')[1].split('  build()')[0].replace(/@State /g, '') + '}');
  const Page = Function('store', `const { remoteComputers, saveComputer, forgetComputer, connectComputer, sendComputerText, validComputerText, disconnectComputer } = store; ${pageBody}; return Page;`)(page);
  const screen = new Page();
  screen.getUIContext = () => ({ getRouter: () => ({ getParams: () => ({}) }) });
  const connect = async address => {
    reply = { ok: true, value: { connected: true } };
    Object.assign(screen, { alive: true, endpoint: address, code: pair.pair_code, pin: fp, scanned: true });
    await screen.pairKeyboard();
    assert.equal(screen.target, address);
    assert.equal(screen.draft, '');
    assert.equal(screen.code, '');
    assert.equal(calls.at(-1).action, 'connect');
    await assert.rejects(ime.savedPairing(address));
  };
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
  screen.draft = '没有确认';
  reply = { ok: true, value: { ack: false } };
  await screen.sendDraft();
  assert.equal(screen.target, '');
  assert.equal(screen.draft, '');
  assert.match(screen.state, /未确认上屏/);
  console.log('remote computer QR, opt-in storage, two process views, selection guard, ACK, temporary page session and cleanup passed');
})().catch(err => { console.error(err); process.exitCode = 1; });
