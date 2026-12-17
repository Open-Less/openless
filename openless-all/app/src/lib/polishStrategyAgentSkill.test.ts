import {
  MAX_POLISH_STRATEGY_SCRIPT_BYTES,
  buildPolishStrategyAgentSkill,
  clampPolishStrategyScriptToUtf8Bytes,
} from './polishStrategyAgentSkill';

function assert(condition: boolean, message: string) {
  if (!condition) throw new Error(message);
}

const encoder = new TextEncoder();

// ASCII passes through up to 32,768 bytes and clamps beyond.
const asciiAtLimit = 'a'.repeat(MAX_POLISH_STRATEGY_SCRIPT_BYTES);
assert(
  clampPolishStrategyScriptToUtf8Bytes(asciiAtLimit) === asciiAtLimit,
  'ASCII script at exact 32,768-byte limit must pass through unchanged',
);
assert(
  encoder.encode(clampPolishStrategyScriptToUtf8Bytes(`${asciiAtLimit}extra`)).byteLength ===
    MAX_POLISH_STRATEGY_SCRIPT_BYTES,
  'ASCII script exceeding limit must clamp to 32,768 UTF-8 bytes',
);

// Multi-byte CJK (3 UTF-8 bytes per char) clamps by UTF-8 bytes, never UTF-16 code units.
const cjkOverflow = '润'.repeat(12_000); // 36,000 UTF-8 bytes > 32,768
const cjkClamped = clampPolishStrategyScriptToUtf8Bytes(cjkOverflow);
assert(
  encoder.encode(cjkClamped).byteLength === Math.floor(32_768 / 3) * 3,
  'CJK script must clamp by UTF-8 byte length',
);
assert(cjkClamped.length === Math.floor(32_768 / 3), 'CJK clamped char count must match');

// 4-byte emoji surrogate pairs are never split across the boundary.
const emojiClamped = clampPolishStrategyScriptToUtf8Bytes('a'.repeat(32_766) + '🚀');
assert(
  encoder.encode(emojiClamped).byteLength === 32_766 && emojiClamped.endsWith('a'),
  '4-byte emoji must never be split across the 32,768-byte limit',
);

// Dynamic tilde fence expands safely when draft contains tildes.
const rendered = buildPolishStrategyAgentSkill('let x = "~~~~";');
assert(
  rendered.includes('~~~~~rhai\nlet x = "~~~~";\n~~~~~'),
  'tilde fence must expand longer than draft tilde runs',
);

const emptyRendered = buildPolishStrategyAgentSkill('   ');
assert(
  emptyRendered.includes('(empty — write the strategy from scratch)'),
  'blank draft must use empty placeholder',
);
