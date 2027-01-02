// Node filesystem adapter for sequential process restarts, not a test of ArkTS locking.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const ts = require('typescript');
const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/data/ImeVocabulary.ets'), 'utf8');
const compiled = ts.transpileModule(source, {compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2020}}).outputText;
const api = {};
const disk = {
  OpenMode: { CREATE:1, READ_WRITE:2, WRITE_ONLY:4, TRUNC:8 },
  accessSync: fs.existsSync, readTextSync: file => fs.readFileSync(file, 'utf8'),
  statSync: file => fs.statSync(file, {bigint:true}),
  openSync(file, flags) { return {fd:fs.openSync(file, flags & 8 ? 'w' : 'a+'), tryLock() {}}; },
  closeSync: file => fs.closeSync(file.fd), writeSync: fs.writeSync, renameSync: fs.renameSync
};
Function('exports','require',compiled)(api, name => name === '@ohos.file.fs' ? {default:disk} : {});
const keyboard = new api.ImeVocabulary();
const dir = process.env.OPENLESS_RESTART_FIXTURE;
if (!dir) {
  const fresh = fs.mkdtempSync(path.join(os.tmpdir(), 'ime-restart-'));
  const phase = step => execFileSync(process.execPath, [__filename,step], {
    env:{...process.env, OPENLESS_RESTART_FIXTURE:fresh}, stdio:'inherit'
  });
  phase('learn');
  assert.deepEqual(keyboard.matches(fresh,'wlsh'), ['吴老师']);
  phase('reselect');
  phase('disable');
  assert.deepEqual(keyboard.matches(fresh,'wlsh'), []);
  phase('verify');
  phase('fillLegacy');
  const old = api.ImeVocabulary.read(fresh).learned;
  assert.equal(old.length, 500);
  phase('extend');
  const extended = api.ImeVocabulary.read(fresh).learned;
  assert.equal(extended.length, 501);
  assert.deepEqual(extended.filter(row => row.text !== '林老师'), old);
  phase('coldRead');
  phase('alternate');
  phase('checkAlternate');
  phase('checkDisabled');
  phase('reenable');
  phase('checkReenabled');
  phase('fillCapacity');
  const full = api.ImeVocabulary.read(fresh).learned;
  assert.equal(full.length, 2000);
  phase('atCapacity');
  const after = api.ImeVocabulary.read(fresh).learned;
  assert.equal(after.length, 2000);
  const others = rows => rows.filter(row => row.text !== '林老师');
  assert.deepEqual(others(after), others(full));
  phase('checkCapacity');
  phase('freeSlot');
  phase('refill');
  const refilled = api.ImeVocabulary.read(fresh).learned;
  assert.equal(refilled.length, 2000);
  assert.equal(refilled.filter(w => w.text === '赵老师').length, 1);
  assert.deepEqual(refilled.filter(w => w.text !== '赵老师'), after.filter(w => w.text !== '张老师'));
  console.log('Disabling retains the slot; deleting releases it for one new entry');
  console.log('2000 rows: new entry refused, existing frequency and alias persisted, other 1999 unchanged');
  console.log('Full spelling and segmented initials share one persistent word and toggle');
  console.log('Legacy 500 rows preserved, new word recalled after restart');
  console.log('Cold process reload, exact count, disabled row, rare Han and atomic replacement passed');
} else if (process.argv[2] === 'learn') {
  keyboard.confirmedSegment(dir,'吴','w','1:wlsh','2:lsh');
  assert.deepEqual(fs.readdirSync(dir), []);
  keyboard.confirmedSegment(dir,'老师','lsh','2:lsh','');
  keyboard.remember(dir,'𠮷老师','jlsh');
} else if (process.argv[2] === 'reselect') {
  assert.deepEqual(keyboard.matches(dir,'wlsh'), ['吴老师']);
  keyboard.remember(dir,'吴老师','wlsh',true);
} else if (process.argv[2] === 'disable') {
  api.ImeVocabulary.update(dir, data => {
    assert.equal(data.learned[0].selections,2);
    data.learned[0].enabled = false;
    return true;
  });
} else if (process.argv[2] === 'fillLegacy') {
  api.ImeVocabulary.update(dir, data => {
    while (data.learned.length < 500) data.learned.push({
      text:'词' + String.fromCodePoint(0x4e00 + data.learned.length), code:'ci', enabled:true
    });
    return true;
  });
} else if (process.argv[2] === 'fillCapacity') {
  api.ImeVocabulary.update(dir, data => {
    while (data.learned.length < 1999) data.learned.push({
      text:'词' + String.fromCodePoint(0x4e00 + data.learned.length), code:'ci', enabled:true
    });
    return true;
  });
  keyboard.remember(dir,'张老师','zlsh');
} else if (process.argv[2] === 'atCapacity') {
  keyboard.remember(dir,'赵老师','zhaolaoshi');
  keyboard.remember(dir,'林老师','llsh',true);
  keyboard.confirmedSegment(dir,'林','lin','9:linlsh','10:lsh');
  keyboard.confirmedSegment(dir,'老师','lsh','10:lsh','');
} else if (process.argv[2] === 'checkCapacity') {
  assert.deepEqual(keyboard.matches(dir,'zlsh'), ['张老师']);
  assert.deepEqual(keyboard.matches(dir,'zhaolaoshi'), []);
  for (const code of ['llsh','linlsh']) assert.deepEqual(keyboard.matches(dir,code), ['林老师']);
  assert.equal(api.ImeVocabulary.read(dir).learned.find(w => w.text === '林老师').selections, 3);
} else if (process.argv[2] === 'freeSlot') {
  api.ImeVocabulary.update(dir, data => {
    data.learned.find(w => w.text === '张老师').enabled = false;
    return true;
  });
  keyboard.remember(dir,'赵老师','zhaolaoshi');
  assert.deepEqual(keyboard.matches(dir,'zhaolaoshi'), []);
  api.ImeVocabulary.update(dir, data => {
    const i = data.learned.findIndex(w => w.text === '张老师' && !w.enabled);
    assert.ok(i >= 0);
    data.learned.splice(i, 1);
    return true;
  });
} else if (process.argv[2] === 'refill') {
  assert.equal(api.ImeVocabulary.read(dir).learned.length, 1999);
  keyboard.remember(dir,'赵老师','zhaolaoshi');
  assert.deepEqual(keyboard.matches(dir,'zhaolaoshi'), ['赵老师']);
} else if (process.argv[2] === 'extend') {
  keyboard.remember(dir,'林老师','llsh');
} else if (process.argv[2] === 'coldRead') {
  assert.deepEqual(keyboard.matches(dir,'llsh'), ['林老师']);
  assert.deepEqual(keyboard.matches(dir,'wlsh'), []);
} else if (process.argv[2] === 'alternate') {
  keyboard.remember(dir,'陈老师','chenlaoshi');
  keyboard.confirmedSegment(dir,'陈','ch','3:chlsh','4:lsh');
  keyboard.confirmedSegment(dir,'老师','lsh','4:lsh','');
} else if (process.argv[2] === 'checkAlternate') {
  for (const code of ['chenlaoshi','chlsh','ch']) assert.deepEqual(keyboard.matches(dir,code), ['陈老师']);
  keyboard.remember(dir,'陈老师','chlsh',true);
  keyboard.remember(dir,'陈老师','ch',true);
  api.ImeVocabulary.update(dir, data => {
    const rows = data.learned.filter(w => w.text === '陈老师');
    assert.equal(rows.length,1);
    assert.equal(rows[0].selections,3);
    assert.equal(rows[0].code,'chenlaoshi');
    assert.deepEqual(rows[0].alternateCodes,['chlsh']);
    rows[0].enabled = false;
    return true;
  });
} else if (process.argv[2] === 'checkDisabled') {
  for (const code of ['chenlaoshi','chlsh']) assert.deepEqual(keyboard.matches(dir,code), []);
  for (const initial of ['ch','c']) {
    keyboard.confirmedSegment(dir,'陈',initial,'5:' + initial + 'lsh','6:lsh');
    keyboard.confirmedSegment(dir,'老师','lsh','6:lsh','');
  }
} else if (process.argv[2] === 'reenable') {
  for (const code of ['chenlaoshi','chlsh','clsh']) assert.deepEqual(keyboard.matches(dir,code), []);
  api.ImeVocabulary.update(dir, data => {
    const rows = data.learned.filter(w => w.text === '陈老师');
    assert.equal(rows.length, 1);
    assert.equal(rows[0].enabled, false);
    assert.equal(rows[0].selections, 3);
    assert.deepEqual(rows[0].alternateCodes, ['chlsh']);
    rows[0].enabled = true;
    return true;
  });
} else if (process.argv[2] === 'checkReenabled') {
  for (const code of ['chenlaoshi','chlsh']) assert.deepEqual(keyboard.matches(dir,code), ['陈老师']);
  assert.deepEqual(keyboard.matches(dir,'clsh'), []);
  keyboard.confirmedSegment(dir,'陈','c','7:clsh','8:lsh');
  keyboard.confirmedSegment(dir,'老师','lsh','8:lsh','');
  assert.deepEqual(keyboard.matches(dir,'clsh'), ['陈老师']);
  assert.equal(api.ImeVocabulary.read(dir).learned.find(w => w.text === '陈老师').selections, 4);
  console.log('Disabled segmented selections ignored; new alias learned only after explicit re-enable');
} else if (process.argv[2] === 'verify') {
  keyboard.remember(dir,'吴老师','wlsh');
  assert.deepEqual(keyboard.matches(dir,'wlsh'), []);
  assert.deepEqual(keyboard.matches(dir,'jlsh'), ['𠮷老师']);
  assert.equal(api.ImeVocabulary.read(dir).learned[0].selections,2);
  assert.ok(!fs.readdirSync(dir).some(file => file.endsWith('.tmp')));
}
