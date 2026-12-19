import { photoTicketDecide, PhotoEditorFingerprint } from '../main/ets/inputmethod/PhotoCommitTicket';

function fp(partial: Partial<PhotoEditorFingerprint>): PhotoEditorFingerprint {
  return { bundle: 'com.example.host', window: 3, pattern: 1, text: '你好', selBegin: 2, selEnd: 2, ...partial };
}
function decide(
  ticket: PhotoEditorFingerprint | null = fp({}),
  live: PhotoEditorFingerprint | null = fp({}),
  opts: { hasClient?: boolean; verified?: boolean; sensitive?: boolean; passwordPattern?: boolean; dispatched?: boolean } = {},
): string {
  return photoTicketDecide(ticket, live,
    opts.hasClient ?? true, opts.verified ?? true,
    opts.sensitive ?? false, opts.passwordPattern ?? false,
    opts.dispatched ?? false);
}

let failures = 0;
function check(name: string, actual: string, expected: string): void {
  if (actual !== expected) { failures++; console.log(`FAIL ${name}: got ${actual} want ${expected}`); }
  else { console.log(`ok ${name}`); }
}

// camera round-trip: same editor fingerprint -> commit (282 main case)
check('rebound same editor commits', decide(), 'commit');
// session not back yet -> wait, never drop
check('no client waits', decide(fp({}), fp({}), { hasClient: false }), 'wait');
check('unverified waits', decide(fp({}), fp({}), { verified: false }), 'wait');
check('no live attrs waits', decide(fp({}), null), 'wait');
check('live text not reported waits', decide(fp({}), fp({ text: undefined })), 'wait');
// different field in same window: same bundle/window/pattern, diff text -> clipboard
check('other field same window clipboard', decide(fp({}), fp({ text: '另一个框的文字' })), 'clipboard');
check('other bundle clipboard', decide(fp({}), fp({ bundle: 'com.other.app' })), 'clipboard');
check('other window clipboard', decide(fp({}), fp({ window: 9 })), 'clipboard');
check('other pattern clipboard', decide(fp({}), fp({ pattern: 5 })), 'clipboard');
// unknown ticket fingerprint (>4096 cap) -> fail closed to clipboard
check('unknown ticket text clipboard', decide(fp({ text: undefined }), fp({})), 'clipboard');
// sensitive / password -> clipboard
check('sensitive clipboard', decide(fp({}), fp({}), { sensitive: true }), 'clipboard');
check('password clipboard', decide(fp({}), fp({}), { passwordPattern: true }), 'clipboard');
// already dispatched once -> never resend
check('dispatched clipboard', decide(fp({}), fp({}), { dispatched: true }), 'clipboard');
check('dispatched clipboard even disconnected', decide(fp({}), null, { dispatched: true, hasClient: false }), 'clipboard');
// no ticket -> clipboard, never commit
check('no ticket clipboard', decide(null, fp({})), 'clipboard');
// caret moved within same field still commits (selection is diagnostic only)
check('caret moved commits', decide(fp({}), fp({ selBegin: 0, selEnd: 0 })), 'commit');

if (failures > 0) throw new Error(`${failures} failures`);
console.log('ALL PASS');
