import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const corePath = join(REPO_ROOT, 'crates/core/src/polish_strategy.rs');
const editorSkillPath = join(REPO_ROOT, 'crates/core/src/polish_strategy/editor.txt');
const desktopUiPath = join(REPO_ROOT, 'crates/desktop-ui/src/settings/advanced/mod.rs');

const coreSrc = readFileSync(corePath, 'utf8');
const editorSkill = readFileSync(editorSkillPath, 'utf8').trimEnd();
const desktopUiSrc = readFileSync(desktopUiPath, 'utf8');

// 1. Core strategy skill includes the exact Rhai draft placeholder fence.
assert.ok(
  editorSkill.includes(
    '~~~rhai\n__OPENLESS_EDITOR_DRAFT__\n~~~\n\nWrite the complete replacement Rhai script now. Do not silently broaden the contract.',
  ),
  'crates/core/src/polish_strategy/editor.txt must preserve the Rhai draft placeholder contract',
);

// 2. Contract constants & fields in skill text must match live openless-core/src/polish_strategy.rs.
const maxBytesMatch = coreSrc.match(/pub const MAX_SCRIPT_BYTES:\s*usize\s*=\s*32\s*\*\s*1024;/);
assert.ok(maxBytesMatch, 'polish_strategy.rs must export MAX_SCRIPT_BYTES = 32 * 1024');
assert.ok(
  coreSrc.includes('pub const MAX_OUTPUT_TOKENS: u32 = 1_000_000;'),
  'polish_strategy.rs must export MAX_OUTPUT_TOKENS = 1_000_000',
);
assert.ok(
  editorSkill.includes('maxTokens (integer 1..=1,000,000)'),
  'skill contract must state exact integer 1..=1,000,000 maxTokens bound',
);
assert.ok(
  editorSkill.includes('32 KiB (32,768 UTF-8 bytes)'),
  'skill contract must state exact 32,768 UTF-8 byte script ceiling',
);

for (const field of ['text', 'charCount', 'audioDurationMs', 'language', 'confidence', 'asrProvider', 'asrModel']) {
  assert.ok(coreSrc.includes(`"${field}"`), `polish_strategy.rs must populate input field ${field}`);
  assert.ok(editorSkill.includes(`- ${field}:`), `strategy skill must document input field ${field}`);
}
for (const action of ['skip', 'polish', 'request']) {
  assert.ok(coreSrc.includes(`"${action}"`), `polish_strategy.rs must handle action "${action}"`);
  assert.ok(editorSkill.includes(`action: "${action}"`), `strategy skill must document action "${action}"`);
}

// Core tests exercise the byte boundary and escaping of pasted draft fences.
assert.match(desktopUiSrc, /polish_strategy::script_fits\s*\(/);
assert.match(desktopUiSrc, /polish_strategy::editor_prompt\s*\(/);
assert.doesNotMatch(desktopUiSrc, /__OPENLESS_EDITOR_DRAFT__|values\[0\]\.(?:chars|len)\(/);
assert.match(coreSrc, /if !script_fits\(&config\.script\)/);

console.log('polish-strategy-contract.test.mjs passed');
