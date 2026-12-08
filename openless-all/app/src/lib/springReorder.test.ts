const assert = {
  equal(actual: unknown, expected: unknown) {
    if (actual !== expected) throw new Error(`${actual} !== ${expected}`);
  },
  deepEqual(actual: unknown, expected: unknown) {
    if (JSON.stringify(actual) !== JSON.stringify(expected)) throw new Error('structures differ');
  },
  ok(value: unknown) {
    if (!value) throw new Error('assertion failed');
  },
  throws(work: () => unknown) {
    let threw = false;
    try {
      work();
    } catch {
      threw = true;
    }
    if (!threw) throw new Error('expected an error');
  },
};
import { insertionSlot, reorderRipple, advanceReorderSpring } from './useSpringReorder';
const slots = [12, 98, 212, 290];
assert.equal(insertionSlot(-20, slots), 0);
assert.equal(insertionSlot(12, slots), 0);
assert.equal(insertionSlot(54, slots), 0);
assert.equal(insertionSlot(55, slots), 1);
assert.equal(insertionSlot(154, slots), 1);
assert.equal(insertionSlot(155, slots), 2);
assert.equal(insertionSlot(400, slots), 3);
assert.deepEqual(reorderRipple(1, 2), { offset: -8, delay: 0 });
assert.deepEqual(reorderRipple(2, 2), { offset: 8, delay: 0 });
assert.deepEqual(reorderRipple(0, 2), { offset: -5.6, delay: 24 });
assert.deepEqual(reorderRipple(3, 2), { offset: 5.6, delay: 24 });
assert.equal(reorderRipple(4, 2).delay, 48);
console.log('Landing slots with unequal row heights and ripple distance passed');

const one = advanceReorderSpring(0, 0, 36, 0.2);
let many: [number, number] = [0, 0];
for (let i = 0; i < 10; i++) many = advanceReorderSpring(many[0], many[1], 36, 0.02);
assert.ok(Math.abs(one[0] - many[0]) < 1e-8);
assert.ok(Math.abs(one[1] - many[1]) < 1e-8);
assert.ok(one[0] > 12 && one[0] < 36);
let pose: [number, number] = [0, 0];
let previousPosition = 0;
for (const dt of [0.016, 0.12, 0.2, 1]) {
  pose = advanceReorderSpring(pose[0], pose[1], 36, dt);
  assert.ok(pose[0] >= previousPosition && pose[0] <= 36);
  previousPosition = pose[0];
}
console.log('Overdamped reorder motion is invariant to delayed frame partitions');
