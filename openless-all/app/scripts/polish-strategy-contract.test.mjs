import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';

const corePath = join(REPO_ROOT, 'openless-all/app/crates/openless-core/src/polish_strategy.rs');
const webSkillPath = join(REPO_ROOT, 'openless-all/app/src/lib/polishStrategyAgentSkill.ts');
const desktopSkillPath = join(REPO_ROOT, 'openless-all/desktop/ui/assets/strategy.txt');
const desktopUiPath = join(REPO_ROOT, 'openless-all/desktop/ui/src/settings/advanced/mod.rs');
const webUiPath = join(REPO_ROOT, 'openless-all/app/src/features/settings/sections/PolishStrategySection.tsx');

const coreSrc = readFileSync(corePath, 'utf8');
const webSkillSrc = readFileSync(webSkillPath, 'utf8');
const desktopSkill = readFileSync(desktopSkillPath, 'utf8').trimEnd();
const desktopUiSrc = readFileSync(desktopUiPath, 'utf8');
const webUiSrc = readFileSync(webUiPath, 'utf8');

// 1. Exact parity between Web TS template and GPUI embedded strategy.txt.
const headerMatch = webSkillSrc.match(/const SKILL_HEADER = `([\s\S]*?)`;/);
assert.ok(headerMatch, 'polishStrategyAgentSkill.ts must define SKILL_HEADER');
const expectedDesktopSkill = `${headerMatch[1]}~~~rhai\n__OPENLESS_EDITOR_DRAFT__\n~~~\n\nWrite the complete replacement Rhai script now. Do not silently broaden the contract.`;
assert.equal(
  desktopSkill,
  expectedDesktopSkill,
  'desktop/ui/assets/strategy.txt and app/src/lib/polishStrategyAgentSkill.ts must stay byte-identical',
);

// 2. Contract constants & fields in skill text must match live openless-core/src/polish_strategy.rs.
const maxBytesMatch = coreSrc.match(/pub const MAX_SCRIPT_BYTES:\s*usize\s*=\s*32\s*\*\s*1024;/);
assert.ok(maxBytesMatch, 'polish_strategy.rs must export MAX_SCRIPT_BYTES = 32 * 1024');
assert.ok(
  coreSrc.includes('pub const MAX_OUTPUT_TOKENS: u32 = 1_000_000;'),
  'polish_strategy.rs must export MAX_OUTPUT_TOKENS = 1_000_000',
);
assert.ok(
  webSkillSrc.includes('export const MAX_POLISH_STRATEGY_SCRIPT_BYTES = 32 * 1024;'),
  'polishStrategyAgentSkill.ts must match MAX_SCRIPT_BYTES (32 * 1024)',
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

// 3. Desktop & Web UI editors must enforce UTF-8 bytes, never Unicode chars or UTF-16 code units.
assert.ok(
  desktopUiSrc.includes('values[0].len()') &&
    desktopUiSrc.includes('openless_core::polish_strategy::MAX_SCRIPT_BYTES'),
  'GPUI desktop polish strategy editor must enforce UTF-8 byte length via MAX_SCRIPT_BYTES',
);
assert.ok(
  !desktopUiSrc.includes('values[0].chars().count() > 32768'),
  'GPUI desktop polish strategy editor must not count chars instead of UTF-8 bytes',
);
assert.ok(
  webUiSrc.includes('clampPolishStrategyScriptToUtf8Bytes('),
  'Web polish strategy editor must clamp by UTF-8 bytes via clampPolishStrategyScriptToUtf8Bytes',
);
assert.ok(
  !webUiSrc.includes('.slice(0, 32_768)') && !webUiSrc.includes('maxLength={32_768}'),
  'Web polish strategy editor must not truncate by UTF-16 code units',
);

console.log('polish-strategy-contract.test.mjs passed');
