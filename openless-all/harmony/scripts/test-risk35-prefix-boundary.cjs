// Offline regression evidence for risk35 items 1 and 3 on the authorized Harmony tree.
// No packages, native libraries, devices, network, or real user data are used.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname, '../entry/src/main/ets');
const decoder = fs.readFileSync(path.join(root, 'imeactor/HarmonyImeLiveDecoder.ets'), 'utf8');
const controller = fs.readFileSync(path.join(root, 'imeactor/ImeLiveController.ts'), 'utf8');
const nativePinyin = fs.readFileSync(path.join(root, 'inputmethod/NativePinyin.ts'), 'utf8');

// The default actor decoder filters both prefix-consumption candidates before
// handing plain strings to publish_pro. Model the exact response from risk35.
const raw = 'nihaon';
const nativeRows = [
  { id: '7', text: '你好', consume_end: 5 },
  { id: '8', text: '你', consume_end: 2 }
];
const published = nativeRows.filter(row => row.text.length > 0 && row.consume_end === raw.length).map(row => row.text);
assert.deepEqual(published, []);
assert.match(decoder, /row\.consume_end === raw\.length/);
assert.match(controller, /command:'publish_pro',ticket,results/);
assert.match(nativePinyin, /consume_end: number/);
assert.match(nativePinyin, /this\.raw = row\.lockedTail \?\? this\.raw\.slice\(row\.consume_end\)/);
console.log('Reproduced default Harmony actor long-prefix loss: nihaon -> no published prefix rows');

// Confirm the authoritative host grant path slices by the granted boundary,
// after receipt acknowledgement and actor authorization.
assert.match(controller, /this\.port\.execute\(grant,async snapshot/);
assert.match(controller, /native\('claim',this\.handle/);
assert.match(controller, /Array\.from\(this\.raw\)\.slice\(grant\.consume_end\)/);
assert.match(controller, /ack_host_write.*token:grant\.token/);
console.log('Verified partial consumption is represented by NativePinyin selection rows and actor grants');

// A safe bridge would need publish_pro to preserve each native actor id and
// consume_end under its ticket/revision. Current API transmits only strings.
const query = controller.slice(controller.indexOf("command:'publish_pro'"), controller.indexOf("command:'publish_pro'") + 180);
assert.match(query, /results/);
assert.doesNotMatch(query, /consume_end|candidateId|actorId/);
console.log('Confirmed protocol blocker: publish_pro carries string results only; no authorized partial-row handle');

// Risk35 item 3 is Android-only. Verify this Harmony tree does not contain the
// named Android draftCursor mechanism, while its own post-grant tail is visible.
assert.match(controller, /this\.raw=Array\.from\(this\.raw\)\.slice\(grant\.consume_end\)/);
assert.doesNotMatch(controller, /draftCursor\s*=\s*[^;]*grant\.consume_end/);
console.log('Risk35 item 3 Android draftCursor report is outside the Harmony implementation');
