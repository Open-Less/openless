import { chineseHeadingParts } from './chineseHeading';

function assertOk(cond: unknown, msg: string) {
  if (!cond) throw new Error(msg);
}

// Simplified Chinese heading breaks between words without stranding punctuation.
const zhCn = chineseHeadingParts('首次设置：信任此电脑', 'zh-CN');
assertOk(zhCn.length >= 2, `expected multi-chunk segmentation, got ${JSON.stringify(zhCn)}`);
assertOk(zhCn.join('') === '首次设置：信任此电脑', 'rejoined zh-CN text mismatch');
for (const part of zhCn) {
  assertOk(!/^[、。，．？！：；）》」】]/.test(part), `closing punctuation stranded: ${part}`);
}

// Traditional Chinese uses the zh-Hant model cleanly.
const zhTw = chineseHeadingParts('首次設定：信任這台電腦', 'zh-TW');
assertOk(zhTw.length >= 2, `expected multi-chunk segmentation, got ${JSON.stringify(zhTw)}`);
assertOk(zhTw.join('') === '首次設定：信任這台電腦', 'rejoined zh-TW text mismatch');

// Non-Chinese headings stay untouched.
assertOk(
  JSON.stringify(chineseHeadingParts('OpenLess Remote Input', 'en')) ===
    JSON.stringify(['OpenLess Remote Input']),
  'English heading should not be segmented',
);
assertOk(
  JSON.stringify(chineseHeadingParts('OpenLess', 'zh-CN')) === JSON.stringify(['OpenLess']),
  'Latin-only heading should not be segmented',
);

console.log('chineseHeading.test.ts passed');
