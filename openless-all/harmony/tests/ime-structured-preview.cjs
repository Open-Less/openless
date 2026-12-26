// Narrow regression: alphanumeric (letter-containing) OTPs get no
// structuredClipboard preview, while dedicated recognition, pure-digit
// OTPs, links, parcels and ordinary text keep their pre-change behavior.
// All samples are synthetic and copied from existing tests/fixtures.
// Run: node tests/ime-structured-preview.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const ts=require("typescript")

const root = path.resolve(__dirname, '..');
const p = {};
vm.runInNewContext(ts.transpileModule(
  fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/FrontendPolicy.ts'), 'utf8'),
  { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText,
  { exports: p });

function loadHistory() {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(
    fs.readFileSync(path.join(root, 'entry/src/main/ets/inputmethod/ClipboardHistory.ets'), 'utf8'),
    { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText,
    { exports, require: name => { assert.equal(name, './FrontendPolicy'); return p; } });
  return new exports.ClipboardHistory();
}

let checks = 0;
function ok(cond, msg) { assert.ok(cond, msg); checks++; }
function eq(actual, expected, msg) { assert.equal(actual, expected, msg); checks++; }
function deepEq(actual, expected, msg) {
  // structuredClipboard arrays come from the vm realm; compare by value.
  assert.equal(JSON.stringify(actual), JSON.stringify(expected), msg); checks++;
}

// --- 1. Dedicated recognition still fires for letter-containing codes ---
eq(typeof p.containsOtp, 'function', 'containsOtp export exists');
eq(typeof p.extractOtpCode, 'function', 'extractOtpCode export exists');
eq(typeof p.structuredClipboard, 'function', 'structuredClipboard export exists');
eq(typeof p.redactClipboard, 'function', 'redactClipboard export exists');
eq(p.extractOtpCode('验证码 A9B2C3'), 'A9B2C3', 'alphanumeric OTP extracted near keyword');
eq(p.extractOtpCode('A9B2C3是您的验证码'), 'A9B2C3', 'alphanumeric OTP extracted in reversed order');
eq(p.extractOtpCode('验证码 A9B2'), 'A9B2', 'shortest alphanumeric OTP (letter+digit) extracted');
eq(p.containsOtp('验证码 A9B2C3'), true, 'containsOtp flags alphanumeric OTP');
eq(p.containsOtp('A9B2C3是您的验证码'), true, 'containsOtp flags reversed alphanumeric OTP');
eq(p.extractOtpCode('订单 123456'), '', 'unrelated number is not an OTP (unchanged)');
eq(p.containsOtp('订单 123456'), false, 'containsOtp still false for unrelated prose');

// --- 2. Generic preview is empty for letter-containing codes ---
deepEq(p.structuredClipboard('验证码 A9B2C3', 100), [], 'letter OTP: structuredClipboard returns []');
deepEq(p.structuredClipboard('A9B2C3是您的验证码', 100), [], 'reversed letter OTP: []');
deepEq(p.structuredClipboard('验证码 A9B2', 0), [], 'short letter OTP: []');
ok(!p.structuredClipboard('验证码 A9B2C3', 100).some(r => String(r.value).includes('A9B2C3')),
  'letter OTP value appears in no preview row');

// --- 3. Mixed content: non-OTP parts retained, OTP part per rule ---
{
  // Letter OTP + link: whole structuredClipboard is [] (OTP branch wins;
  // the bare-link branch is not reached for non-literal text, as before).
  const withLink = p.structuredClipboard('验证码 A9B2C3 https://example.com/x', 100);
  deepEq(withLink, [], 'letter OTP + link: []');
  ok(!withLink.some(r => r.kind === 'otp'), 'no otp row in mixed link case');

  // Letter OTP + parcel fragment: no generic rows at all — the letter-OTP
  // guard returns [] before any other branch (incl. parcel) is reached.
  const withParcel = p.structuredClipboard('验证码 A9B2C3 快递单号：SF1234567890', 100);
  deepEq(withParcel, [], 'letter OTP + parcel: [] (no parcel row, no generic rows)');
  ok(!withParcel.some(r => String(r.value).includes('A9B2C3')), 'OTP value not in mixed rows');
  ok(!withParcel.some(r => r.kind === 'parcel'), 'no parcel row when letter OTP present');
  // Standalone parcel (no letter OTP): original behavior unchanged.
  const parcelOnly = p.structuredClipboard('快递单号：SF1234567890', 100);
  eq(parcelOnly[0].kind, 'parcel', 'standalone parcel kind unchanged');
  eq(parcelOnly[0].value, 'SF1234567890', 'standalone parcel value unchanged');

  // Digit OTP + link (non-OTP fragment): unchanged pre-change behavior —
  // otp chip plus a redacted row that keeps the link host, params scrubbed.
  const digitMixed = p.structuredClipboard('验证码 123456 https://example.com/?code=987654', 100);
  eq(digitMixed.find(r => r.kind === 'otp')?.value, '123456', 'digit OTP chip retained in mixed text');
  eq(digitMixed.find(r => r.kind === 'otp')?.expiresAt, 120100, 'digit OTP expiry unchanged');
  ok(digitMixed.some(r => r.kind === 'redacted' && r.value.includes('example.com')),
    'non-OTP link fragment retained in redacted row');
  ok(!digitMixed.some(r => r.kind === 'redacted' && r.value.includes('987654')),
    'URL code param still scrubbed in redacted row');
}

// --- 4. Legacy history samples (existing synthetic fixtures, unchanged) ---
{
  const history = loadHistory();
  for (const text of ['验证码 A9B2C3', '验证码：001234，勿泄露', '001234']) {
    eq(p.containsOtp(text), true, 'history gate flags: ' + text);
    history.add(text);
    eq(history.serialize(), '[]', 'history stays empty for: ' + text);
  }
  const legacy = loadHistory();
  legacy.load(JSON.stringify([{ id: 'legacy', text: 'OTP 001234', usedAt: 1, pinned: true }]));
  eq(legacy.serialize(), '[]', 'legacy digit-OTP history entry dropped on load');
  const legacyAlpha = loadHistory();
  legacyAlpha.load(JSON.stringify([{ id: 'legacy2', text: '验证码 A9B2C3', usedAt: 1, pinned: false }]));
  eq(legacyAlpha.serialize(), '[]', 'legacy letter-OTP history entry dropped on load');
  const plain = loadHistory();
  plain.add('订单 123456');
  ok(plain.serialize().includes('订单 123456'), 'ordinary legacy text still enters history');
  plain.add('code review notes');
  ok(plain.serialize().includes('code review notes'), 'ordinary prose still enters history');
}

// --- 5. Pure-digit codes, links, parcels, ordinary text: unchanged ---
{
  eq(p.extractOtpCode('验证码：001234，勿泄露'), '001234', 'digit OTP extraction unchanged');
  eq(p.extractOtpCode('001234'), '001234', 'bare pure-number extraction unchanged');
  const bare = p.structuredClipboard('001234', 100);
  eq(bare[0].kind, 'otp', 'bare pure-number OTP chip kind unchanged');
  eq(bare[0].value, '001234', 'bare pure-number OTP value unchanged');
  eq(bare[0].expiresAt, 120100, 'bare pure-number OTP expiry unchanged');
  const digitCtx = p.structuredClipboard('验证码：001234，勿泄露', 100);
  eq(digitCtx[0].value, '001234', 'digit OTP chip value unchanged');
  eq(digitCtx[0].expiresAt, 120100, 'digit OTP chip expiry unchanged');

  const url = 'https://example.com/a%2Fb?q=00123&x=%26#part';
  eq(p.structuredClipboard(url, 0)[0].value, url, 'plain link literal preserved exactly');
  eq(p.structuredClipboard(url, 0)[0].kind, 'url', 'link kind unchanged');
  eq(p.extractOtpCode('https://example.com/?code=987654'), '', 'bare URL still yields no OTP');
  deepEq(p.structuredClipboard('code review notes', 0), [], 'ordinary prose unchanged ([])');

  const parcel = p.structuredClipboard('运单号：001234567890', 10);
  eq(parcel[0].value, '001234567890', 'parcel with leading zeros unchanged');
  ok(!p.structuredClipboard('001234567890', 10).some(r => r.kind === 'parcel'),
    'bare long number is not parcel (unchanged)');
  for (const bad of ['javascript:alert(1)', 'https://user:secret@example.com/']) {
    ok(!p.structuredClipboard(bad, 0).some(r => r.kind === 'url'), 'unsafe URL still rejected: ' + bad);
  }
  // redactClipboard untouched: digit-run / email / url-param scrubbing as before.
  eq(p.redactClipboard('订单 123456'), '订单 ••••', 'redactClipboard digit scrub unchanged');
  ok(!p.redactClipboard('mail@example.com').includes('mail@example.com'), 'email scrub unchanged');
}

console.log('ime-structured-preview: ' + checks + ' checks passed');
