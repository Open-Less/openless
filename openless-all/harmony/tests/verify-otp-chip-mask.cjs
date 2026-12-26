'use strict';
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');

const target = path.join(__dirname, '../entry/src/main/ets/components/ime/ImeHeaderBar.ets');
const source = fs.readFileSync(target, 'utf8');

const startMarker = 'otpChip()';
const start = source.indexOf(startMarker);
assert.notStrictEqual(start, -1, 'otpChip builder must exist');
const endMarker = 'build()';
const end = source.indexOf(endMarker, start);
assert.notStrictEqual(end, -1, 'build must follow otpChip');
const region = source.slice(start, end);

assert.ok(region.includes('session.useOtpSuggestion()'), 'existing click behavior must be preserved in otpChip');

assert.ok(!region.includes('this.otp'), 'otpChip must not reference the verification value variable at all');

const textMatch = region.match(/Text\(\s*'([^']*)'\s*\)/);
assert.ok(textMatch, 'visible Text literal must exist in otpChip');
const textValue = textMatch[1];
assert.strictEqual(textValue, '验证码已就绪，点按填入', 'visible Text must use generic safe copy');
assert.ok(!/\d+/.test(textValue), 'visible Text must not contain digit-code plaintext');

const a11yMatch = region.match(/accessibilityText\(\s*'([^']*)'\s*\)/);
assert.ok(a11yMatch, 'accessibilityText literal must exist in otpChip');
const a11yValue = a11yMatch[1];
assert.strictEqual(a11yValue, '验证码已就绪，请勿向他人透露，点按逐字上屏', 'accessibilityText must use generic safe copy');
assert.ok(!/\d+/.test(a11yValue), 'accessibilityText must not contain digit-code plaintext');
assert.ok(a11yValue.includes('请勿向他人透露'), 'accessibilityText must warn not to disclose the code');

console.log('otpChip presentation checks passed');
