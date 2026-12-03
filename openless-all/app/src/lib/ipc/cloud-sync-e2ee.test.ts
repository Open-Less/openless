const assert = Object.assign(
  (condition: unknown, message = 'assertion failed') => {
    if (!condition) throw new Error(message);
  },
  {
    equal(actual: unknown, expected: unknown, message = 'values differ') {
      if (actual !== expected)
        throw new Error(`${message}: ${String(actual)} !== ${String(expected)}`);
    },
    notEqual(actual: unknown, expected: unknown, message = 'values must differ') {
      if (actual === expected)
        throw new Error(`${message}: ${String(actual)} === ${String(expected)}`);
    },
  },
);
import {
  encryptedSyncErrorKey,
  encryptedSyncScope,
  matchesEncryptedSyncEvent,
  syncPasswordMeetsBasicRequirements,
  syncSequence,
  type EncryptedSyncStatus,
} from './cloud-sync-e2ee';

assert.equal(
  encryptedSyncErrorKey({
    code: 'provider',
    details: { reason: 'revision_conflict' },
    message: 'DO_NOT_RENDER_PRIVATE_RESPONSE',
  }),
  'changed',
);
assert.equal(encryptedSyncErrorKey({ message: 'DO_NOT_RENDER_PRIVATE_RESPONSE' }), 'unknown');
assert.equal(encryptedSyncErrorKey({ details: { reason: '__proto__' } }), 'unknown');

const status = {
  sequence: '9007199254740993',
  account: { githubId: 'owner', login: 'name' },
  vaultId: 'vault',
  taskId: 'task',
  serviceOrigin: 'https://sync.example',
} as EncryptedSyncStatus;
const event = {
  sequence: '9007199254740994',
  serviceOrigin: 'https://sync.example',
  accountId: 'owner',
  vaultId: 'vault',
  taskId: 'task',
};
assert(matchesEncryptedSyncEvent(status, event, status.sequence));
for (const invalid of [
  { ...event, sequence: status.sequence },
  { ...event, sequence: '01' },
  { ...event, sequence: '18446744073709551616' },
  { ...event, accountId: 'other' },
  { ...event, serviceOrigin: 'https://other.example' },
  { ...event, vaultId: 'other' },
  { ...event, taskId: 'old-task' },
])
  assert(!matchesEncryptedSyncEvent(status, invalid, status.sequence));
assert(
  matchesEncryptedSyncEvent(status, { ...event, taskId: 'new-task' }, status.sequence, false),
);
assert.notEqual(
  encryptedSyncScope(status),
  encryptedSyncScope({ ...status, serviceOrigin: 'https://other.example' }),
);
assert.equal(syncSequence('18446744073709551615'), 18446744073709551615n);
assert.equal(syncSequence('not-a-sequence'), null);
assert(syncPasswordMeetsBasicRequirements('LongFixture1Ab'));
assert(syncPasswordMeetsBasicRequirements('A1' + '界'.repeat(10)) === false);
assert(!syncPasswordMeetsBasicRequirements('shortA1'));
assert(!syncPasswordMeetsBasicRequirements('A1a' + '界'.repeat(126)));
console.log('cloud-sync-e2ee.test.ts passed');
