'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/inputmethod/ComputerDictation.ets'), 'utf8');
const js = require('node:module').stripTypeScriptTypes(source.replace(/^import .*$/gm, '').replace('export class', 'class'));
const runs = [];
class VoiceClient {
  constructor(keyboard) { assert.equal(keyboard, true); }
  start(context, level, failed, preview, generation, allowed, system) {
    assert.equal(preview, undefined);
    assert.ok(allowed());
    const ready = Promise.withResolvers();
    const result = Promise.withResolvers();
    this.run = { ready, result, failed, allowed, system, stops: 0, ended: 0 };
    runs.push(this.run);
    return ready.promise;
  }
  endInput() { this.run.ended++; }
  stop() { this.run.stops++; return this.run.result.promise; }
  async cancel() { if (this.run) this.run.cancelled = true; }
}
const controller = vm.runInNewContext(js + '\nnew ComputerDictation()', { VoiceClient });
const tick = () => new Promise(resolve => setImmediate(resolve));
const events = [];
let valid = true;
function start() {
  controller.start({}, () => valid, (phase, text) => events.push([phase, text]));
  return runs.at(-1);
}
(async () => {
  const first = start();
  assert.equal(start(), first);
  first.system('partial', false);
  first.ready.resolve(); await tick();
  first.system('partial', true);
  controller.stop();
  assert.equal(first.stops, 1); assert.equal(first.ended, 1);
  first.result.resolve({rawText: 'raw', polishedText: 'final'}); await tick();
  assert.deepEqual(events.splice(0), [['starting',''], ['recording',''], ['processing',''], ['done','final']]);
  // Space release and the shared finish button can arrive before the ASR end callback.
  for (const cancelled of [false, true]) {
    const take = start(); take.ready.resolve(); await tick();
    controller.stop(); controller.stop();
    take.system('late', true);
    if (cancelled) controller.cancel();
    take.result.resolve({rawText:'one'}); await tick();
    assert.equal(take.stops, 1); assert.equal(take.ended, 1);
    const expected = [['starting',''], ['recording',''], ['processing','']];
    if (!cancelled) expected.push(['done','one']);
    assert.deepEqual(events.splice(0), expected);
  }
  const old = start(); controller.stop(); controller.cancel();
  assert.ok(old.cancelled && !old.allowed());
  const next = start();
  old.failed('late'); old.system('late', true); old.ready.resolve(); old.result.resolve({rawText:'late'});
  controller.stop(); next.ready.resolve(); await tick();
  next.result.resolve({rawText:'原文', polishedText:'错误', reviewRaw:true}); await tick();
  assert.deepEqual(events.splice(0), [['starting',''], ['processing',''], ['starting',''], ['processing',''], ['done','原文']]);
  const denied = start();
  denied.ready.reject(new Error('麦克风未授权')); await tick();
  assert.deepEqual(events.splice(0), [['starting',''], ['error','麦克风未授权']]);
  const empty = start(); empty.ready.resolve(); await tick(); controller.stop();
  empty.result.resolve({rawText:'  '}); await tick();
  assert.equal(events.at(-1)[0], 'error'); events.length = 0;
  const revoke = start(); revoke.ready.resolve(); await tick(); controller.stop(); valid = false;
  revoke.result.resolve({rawText:'private'}); await tick();
  assert.ok(revoke.cancelled); start(); assert.equal(runs.at(-1), revoke);
  assert.deepEqual(events, [['starting',''], ['recording',''], ['processing','']]);
  console.log('computer dictation mocks passed');
})().catch(error => { console.error(error); process.exitCode = 1; });
