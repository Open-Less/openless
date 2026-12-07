// Executes the production Picker adapter without privileged address-book access.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const crypto = require('node:crypto');
const ts = require(process.argv[2]);
const root = path.resolve(__dirname, '../entry/src/main/ets/imeactor');
const filesDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ime-picker-'));
let queries = 0, resolveQuery, shortWrite = false, smsCapable = true;
const mocks = {
  '@kit.AbilityKit': { abilityAccessCtrl: { GrantStatus: { PERMISSION_GRANTED: 0 }, createAtManager: () => ({ checkAccessTokenSync: () => -1 }) } },
  '@ohos.file.fs': {
    accessSync: fs.existsSync, statSync: fs.statSync, readTextSync: p => fs.readFileSync(p, 'utf8'),
    unlinkSync: fs.unlinkSync, OpenMode: { CREATE: 1, WRITE_ONLY: 2, TRUNC: 4 },
    openSync: p => ({ fd: fs.openSync(p, 'w') }),
    writeSync: (fd, text) => fs.writeSync(fd, shortWrite ? Buffer.from(text).subarray(0, Buffer.byteLength(text) - 1) : text),
    fsyncSync: fs.fsyncSync, closeSync: f => fs.closeSync(f.fd), renameSync: fs.renameSync,
  },
  '@ohos.util': { generateRandomUUID: () => crypto.randomUUID(), TextEncoder: class { encodeInto(s) { return Buffer.from(s); } } },
  '@ohos.contact': { selectContacts: () => { queries++; return new Promise(resolve => { resolveQuery = resolve; }); } },
  '@ohos.telephony.sms': { hasSmsCapability: () => smsCapable },
};
const cache = {};
function load(name) {
  if (cache[name]) return cache[name];
  const source = fs.readFileSync(path.join(root, name + (name === 'ImeLocalContacts' ? '.ts' : '.ets')), 'utf8');
  const wire = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS } }).outputText;
  const module = { exports: {} };
  new Function('require', 'module', 'exports', wire)(id => id.startsWith('./') ? load(id.slice(2)) : mocks[id] ? Object.assign({ default: mocks[id] }, mocks[id]) : require(id), module, module.exports);
  return cache[name] = module.exports;
}
(async () => {
  try {
    const { normalizeContactNames, contactCompletions } = load('ImeLocalContacts');
    const { HarmonyContactNames: C } = load('HarmonyContactNames');
    const { systemCodeStatus } = load('HarmonySystemCode');
    const ctx = { filesDir, applicationInfo: { accessTokenId: 1 } };
    assert.deepEqual(normalizeContactNames([' 张三 ', '张三', 'bad\nname', 'Alice']), ['张三', 'Alice']);
    assert.equal(normalizeContactNames(Array.from({ length: 300 }, (_, i) => '姓名' + i)).length, 256);
    assert.deepEqual(contactCompletions('ali', [], ['Alice']), ['Alice']);
    assert.deepEqual(C.names(ctx), []);
    const before = C.stamp(ctx);
    const reading = C.queryNames(ctx);
    assert.equal(queries, 1);
    resolveQuery([{ name: { fullName: '张三' }, phoneNumbers: [{ phoneNumber: 'MUST-NOT-PERSIST' }] }, { name: { fullName: 'Alice' } }]);
    const names = await reading;
    C.save(ctx, names);
    assert.deepEqual(C.names(ctx), ['张三', 'Alice']);
    assert.notEqual(C.stamp(ctx), before);
    assert.ok(!fs.readFileSync(path.join(filesDir, 'ime-contact-names-v1.json'), 'utf8').includes('MUST-NOT-PERSIST'));
    const cancelled = C.queryNames(ctx);
    resolveQuery([]);
    await assert.rejects(cancelled, /contact_picker_cancelled/);
    assert.deepEqual(C.names(ctx), names, 'Picker cancellation preserves the previous source');
    shortWrite = true;
    assert.throws(() => C.save(ctx, ['INCOMPLETE']));
    shortWrite = false;
    assert.deepEqual(C.names(ctx), names);
    assert.equal(fs.existsSync(path.join(filesDir, 'ime-contact-names-v1.json.tmp')), false);
    const lease = C.lease(ctx);
    assert.equal(lease.valid(), true);
    C.clear(ctx);
    assert.equal(lease.valid(), false);
    assert.deepEqual(C.names(ctx), []);
    C.save(ctx, ['新选择']);
    assert.equal(lease.valid(), false, 'old leases stay revoked after reimport');
    assert.match(systemCodeStatus(ctx), /SYSTEM-only/);
    smsCapable = false;
    assert.match(systemCodeStatus(ctx), /不具备/);
    console.log('Harmony contacts Picker: selected names only, cancel preservation, atomic write, bounded recall, delete/lease revocation PASS');
  } finally { fs.rmSync(filesDir, { recursive: true, force: true }); }
})().catch(e => { console.error(e); process.exitCode = 1; });
