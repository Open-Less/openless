import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const corePath = join(REPO_ROOT, 'openless-all/app/crates/openless-core/src/polish_strategy.rs');
const desktopSkillPath = join(REPO_ROOT, 'openless-all/desktop/ui/assets/strategy.txt');
const desktopUiPath = join(REPO_ROOT, 'openless-all/desktop/ui/src/settings/advanced/mod.rs');

const coreSrc = readFileSync(corePath, 'utf8');
const desktopSkill = readFileSync(desktopSkillPath, 'utf8').trimEnd();
const desktopUiSrc = readFileSync(desktopUiPath, 'utf8');

// 1. GPUI embedded strategy skill includes the exact Rhai draft placeholder fence.
assert.ok(
  desktopSkill.includes(
    '~~~rhai\n__OPENLESS_EDITOR_DRAFT__\n~~~\n\nWrite the complete replacement Rhai script now. Do not silently broaden the contract.',
  ),
  'desktop/ui/assets/strategy.txt must preserve the Rhai draft placeholder contract',
);

// 2. Contract constants & fields in skill text must match live openless-core/src/polish_strategy.rs.
const maxBytesMatch = coreSrc.match(/pub const MAX_SCRIPT_BYTES:\s*usize\s*=\s*32\s*\*\s*1024;/);
assert.ok(maxBytesMatch, 'polish_strategy.rs must export MAX_SCRIPT_BYTES = 32 * 1024');
assert.ok(
  coreSrc.includes('pub const MAX_OUTPUT_TOKENS: u32 = 1_000_000;'),
  'polish_strategy.rs must export MAX_OUTPUT_TOKENS = 1_000_000',
);
assert.ok(
  desktopSkill.includes('maxTokens (integer 1..=1,000,000)'),
  'skill contract must state exact integer 1..=1,000,000 maxTokens bound',
);
assert.ok(
  desktopSkill.includes('32 KiB (32,768 UTF-8 bytes)'),
  'skill contract must state exact 32,768 UTF-8 byte script ceiling',
);

for (const field of ['text', 'charCount', 'audioDurationMs', 'language', 'confidence', 'asrProvider', 'asrModel']) {
  assert.ok(coreSrc.includes(`"${field}"`), `polish_strategy.rs must populate input field ${field}`);
  assert.ok(desktopSkill.includes(`- ${field}:`), `strategy skill must document input field ${field}`);
}
for (const action of ['skip', 'polish', 'request']) {
  assert.ok(coreSrc.includes(`"${action}"`), `polish_strategy.rs must handle action "${action}"`);
  assert.ok(desktopSkill.includes(`action: "${action}"`), `strategy skill must document action "${action}"`);
}

// 3. Desktop GPUI UI editor must enforce UTF-8 bytes, never Unicode chars.
assert.ok(
  desktopUiSrc.includes('values[0].len()') &&
    desktopUiSrc.includes('openless_core::polish_strategy::MAX_SCRIPT_BYTES'),
  'GPUI desktop polish strategy editor must enforce UTF-8 byte length via MAX_SCRIPT_BYTES',
);
assert.ok(
  !desktopUiSrc.includes('values[0].chars().count() > 32768'),
  'GPUI desktop polish strategy editor must not count chars instead of UTF-8 bytes',
);

console.log('polish-strategy-contract.test.mjs passed');
