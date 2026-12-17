// node scripts/test-ime-touch.cjs [path to TypeScript]
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ts = require(process.argv[2] || 'typescript');
const source = fs.readFileSync(path.join(__dirname, '../entry/src/main/ets/components/ime/ImeTouchArbiter.ets'), 'utf8');
const js = ts.transpileModule(source, {compilerOptions: {module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020}}).outputText;
const timers = new Map();
let serial = 0;
const api = {};
vm.runInNewContext(js, {exports: api, TouchType: {Down: 0, Move: 1, Up: 2, Cancel: 3},
  setTimeout(fn, delay) { timers.set(++serial, {fn, delay}); return serial; },
  clearTimeout(id) { timers.delete(id); }});
const arbiter = new api.ImeTouchArbiter();
const output = [];
const visual = new Map();
function register(code, x, digit = '') {
  arbiter.register(code, {globalPosition: {x, y: 80}, width: 30, height: 40},
    (on, secondary) => visual.set(code, on ? secondary ? 'alternate' : 'down' : 'up'),
    () => output.push(code), () => output.push('swipe-' + code), digit ? () => output.push(digit) : undefined, !digit);
}
function touch(type, id, x, y = 100, threshold = 26) {
  arbiter.touch({type, changedTouches: [{id, windowX: x, windowY: y}], touches: [{}]}, '', threshold, 500);
}
function hold() {
  assert.equal(timers.size, 1);
  const timer = [...timers.values()][0];
  timers.clear();
  assert.equal(timer.delay, 500);
  timer.fn();
}
register('q', 0); register('w', 34); register('abc', 68, '2');
// Release in reverse order, then repeat with two fingers on the same key.
touch(0, 1, 15); touch(0, 2, 49); touch(2, 2, 49);
assert.deepEqual(output, []);
touch(2, 1, 15);
assert.deepEqual(output.splice(0), ['q', 'w']);
touch(0, 1, 15); touch(0, 2, 15); touch(2, 2, 15);
assert.equal(visual.get('q'), 'down');
touch(2, 1, 15);
assert.deepEqual(output.splice(0), ['q', 'q']);
// Up-swipe, retract, disable, and cancel during the long-press preview.
touch(0, 1, 15); touch(1, 1, 15, 65); touch(2, 1, 15, 65);
touch(0, 1, 15); touch(1, 1, 15, 65); touch(2, 1, 15, 96);
touch(0, 1, 15, 100, 0); assert.equal(timers.size, 0); touch(2, 1, 15, 65, 0);
assert.deepEqual(output.splice(0), ['swipe-q', 'q', 'q']);
touch(0, 1, 15); hold(); assert.equal(visual.get('q'), 'alternate'); touch(3, 1, 15);
assert.deepEqual(output, []);
touch(0, 1, 15); hold(); touch(2, 1, 15);
assert.deepEqual(output.splice(0), ['swipe-q']);
// A rail resize cannot retarget an existing T9 press. A hold emits one digit.
touch(0, 1, 83); register('abc', 130, '2'); hold(); touch(2, 1, 83);
assert.deepEqual(output.splice(0), ['2']);
touch(0, 1, 145); arbiter.unregister('abc'); touch(2, 1, 145);
assert.equal(timers.size, 0); assert.deepEqual(output, []);
console.log('IME touch arbitration PASS');
