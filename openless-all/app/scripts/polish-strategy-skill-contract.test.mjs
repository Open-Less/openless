import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const APP_ROOT = fileURLToPath(new URL('..', import.meta.url));
const rustSource = readFileSync(
  join(APP_ROOT, 'crates/openless-core/src/polish_strategy.rs'),
  'utf8',
);
const tsSource = readFileSync(
  join(APP_ROOT, 'src/lib/polishStrategyAgentSkill.ts'),
  'utf8',
);
const sectionSource = readFileSync(
  join(APP_ROOT, 'src/features/settings/sections/PolishStrategySection.tsx'),
  'utf8',
);

function parseRustConstString(source, name) {
  const match = source.match(new RegExp(`pub const ${name}:\\s*&str\\s*=\\s*"([^"]+)";`));
  assert.ok(match, `Missing Rust const string ${name}`);
  return match[1];
}

function parseRustConstNumber(source, name) {
  const match = source.match(new RegExp(`pub const ${name}:\\s*(?:usize|u32|u64|f64)\\s*=\\s*([^;]+);`));
  assert.ok(match, `Missing Rust const number ${name}`);
  const expr = match[1].replace(/_/g, '').trim();
  if (/^\d+\s*\*\s*\d+$/.test(expr)) {
    const [a, b] = expr.split('*').map((part) => Number(part.trim()));
    return a * b;
  }
  const value = Number(expr);
  assert.ok(Number.isFinite(value), `Failed to parse Rust numeric const ${name}: ${expr}`);
  return value;
}

function parseRustConstArray(source, name, constMap) {
  const match = source.match(new RegExp(`pub const ${name}:\\s*\\[&str;\\s*\\d+\\]\\s*=\\s*\\[([\\s\\S]*?)\\];`));
  assert.ok(match, `Missing Rust const array ${name}`);
  return match[1]
    .split(',')
    .map((entry) => entry.trim())
    .filter(Boolean)
    .map((token) => {
      if (token.startsWith('"') && token.endsWith('"')) return token.slice(1, -1);
      assert.ok(constMap.has(token), `Unknown Rust const token ${token} in ${name}`);
      return constMap.get(token);
    });
}

function parseRustEnumAsStrArms(source, enumName) {
  const implMatch = source.match(
    new RegExp(`impl ${enumName}\\s*\\{[\\s\\S]*?pub const fn as_str\\(self\\)[\\s\\S]*?match self \\{([\\s\\S]*?)\\n\\s*\\}`),
  );
  assert.ok(implMatch, `Missing ${enumName}::as_str implementation`);
  return [...implMatch[1].matchAll(/=>\s*"([^"]+)"/g)].map((m) => m[1]);
}

function parseTsStringArray(source, propName) {
  const match = source.match(new RegExp(`${propName}:\\s*\\[([\\s\\S]*?)\\]`));
  assert.ok(match, `Missing TS array ${propName}`);
  return [...match[1].matchAll(/'([^']+)'/g)].map((m) => m[1]);
}

function parseTsRange(source, propName) {
  const match = source.match(
    new RegExp(`${propName}:\\s*\\{\\s*min:\\s*([0-9_]+),\\s*max:\\s*([0-9_]+)\\s*\\}`),
  );
  assert.ok(match, `Missing TS range ${propName}`);
  return {
    min: Number(match[1].replace(/_/g, '')),
    max: Number(match[2].replace(/_/g, '')),
  };
}

function parseTsNumericExpr(source, propName) {
  const match = source.match(new RegExp(`${propName}:\\s*([^,\\n]+)`));
  assert.ok(match, `Missing TS numeric field ${propName}`);
  const expr = match[1].replace(/_/g, '').trim();
  if (/^\d+\s*\*\s*\d+$/.test(expr)) {
    const [a, b] = expr.split('*').map((part) => Number(part.trim()));
    return a * b;
  }
  const value = Number(expr);
  assert.ok(Number.isFinite(value), `Failed to parse TS numeric field ${propName}: ${expr}`);
  return value;
}

// 1. Collect Rust contract constants from polish_strategy.rs.
const rustStrings = new Map();
for (const m of rustSource.matchAll(/pub const ([A-Z0-9_]+):\s*&str\s*=\s*"([^"]+)";/g)) {
  rustStrings.set(m[1], m[2]);
}

const rustContract = {
  entryPoint: parseRustConstString(rustSource, 'ENTRY_POINT'),
  inputKeys: parseRustConstArray(rustSource, 'INPUT_KEYS', rustStrings),
  actions: parseRustEnumAsStrArms(rustSource, 'PolishStrategyAction'),
  overrideKeys: parseRustConstArray(rustSource, 'OVERRIDE_KEYS', rustStrings),
  reasoningEfforts: parseRustEnumAsStrArms(rustSource, 'ReasoningEffort'),
  temperatureRange: {
    min: parseRustConstNumber(rustSource, 'MIN_TEMPERATURE'),
    max: parseRustConstNumber(rustSource, 'MAX_TEMPERATURE'),
  },
  maxTokensRange: {
    min: parseRustConstNumber(rustSource, 'MIN_OUTPUT_TOKENS'),
    max: parseRustConstNumber(rustSource, 'MAX_OUTPUT_TOKENS'),
  },
  maxScriptBytes: parseRustConstNumber(rustSource, 'MAX_SCRIPT_BYTES'),
  maxInputTextBytes: parseRustConstNumber(rustSource, 'MAX_INPUT_TEXT_BYTES'),
};

// 2. Collect TS contract constants from polishStrategyAgentSkill.ts.
const tsEntryMatch = tsSource.match(/entryPoint:\s*'([^']+)'/);
assert.ok(tsEntryMatch, 'Missing TS entryPoint');
const tsContract = {
  entryPoint: tsEntryMatch[1],
  inputKeys: parseTsStringArray(tsSource, 'inputKeys'),
  actions: parseTsStringArray(tsSource, 'actions'),
  overrideKeys: parseTsStringArray(tsSource, 'overrideKeys'),
  reasoningEfforts: parseTsStringArray(tsSource, 'reasoningEfforts'),
  temperatureRange: parseTsRange(tsSource, 'temperatureRange'),
  maxTokensRange: parseTsRange(tsSource, 'maxTokensRange'),
  maxScriptBytes: parseTsNumericExpr(tsSource, 'maxScriptBytes'),
  maxInputTextBytes: parseTsNumericExpr(tsSource, 'maxInputTextBytes'),
};

assert.deepEqual(
  tsContract,
  rustContract,
  'polishStrategyAgentSkill.ts contract must stay byte-for-byte aligned with polish_strategy.rs',
);

// 3. Verify PolishStrategySection editor length cap matches MAX_SCRIPT_BYTES.
const sliceMatch = sectionSource.match(/event\.target\.value\.slice\(0,\s*([0-9_]+)\)/);
assert.ok(sliceMatch, 'PolishStrategySection.tsx must enforce script length slice');
assert.equal(
  Number(sliceMatch[1].replace(/_/g, '')),
  rustContract.maxScriptBytes,
  'PolishStrategySection.tsx slice cap must equal polish_strategy::MAX_SCRIPT_BYTES',
);

// 4. Statically validate Rhai examples embedded in polishStrategyAgentSkill.ts against the contract.
const exampleSources = [...tsSource.matchAll(/source:\s*`([\s\S]*?)`/g)].map((m) =>
  m[1].replaceAll('${POLISH_STRATEGY_CONTRACT.entryPoint}', tsContract.entryPoint),
);
assert.ok(exampleSources.length >= 2, 'Expected at least 2 Rhai examples in polishStrategyAgentSkill.ts');

const validInputKeys = new Set(rustContract.inputKeys);
const validActions = new Set(rustContract.actions);
const validReturnKeys = new Set(['action', ...rustContract.overrideKeys]);
const validEfforts = new Set(rustContract.reasoningEfforts);

for (const example of exampleSources) {
  assert.match(
    example,
    new RegExp(`\\bfn\\s+${rustContract.entryPoint}\\s*\\(\\s*input\\s*\\)`),
    `Example missing entry point fn ${rustContract.entryPoint}(input)`,
  );
  assert.doesNotMatch(example, /\b(?:import|eval)\b/, 'Example must not contain forbidden import/eval');

  for (const keyMatch of example.matchAll(/input\["([^"]+)"\]/g)) {
    assert.ok(
      validInputKeys.has(keyMatch[1]),
      `Example references undocumented input key: ${keyMatch[1]}`,
    );
  }

  const returnMaps = [...example.matchAll(/#\{([^}]+)\}/g)];
  assert.ok(returnMaps.length > 0, 'Example must return at least one Rhai map literal');
  for (const mapMatch of returnMaps) {
    const entries = mapMatch[1].split(',').map((s) => s.trim()).filter(Boolean);
    let hasAction = false;
    for (const entry of entries) {
      const kv = entry.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*:\s*(.+)$/);
      assert.ok(kv, `Malformed Rhai map entry in example: ${entry}`);
      const [, key, rawValue] = kv;
      assert.ok(validReturnKeys.has(key), `Example uses undocumented return key: ${key}`);
      if (key === 'action') {
        hasAction = true;
        const actionValue = rawValue.replace(/^"|"$/g, '');
        assert.ok(validActions.has(actionValue), `Example uses unknown action: ${actionValue}`);
      }
      if (key === 'reasoningEffort') {
        const effortValue = rawValue.replace(/^"|"$/g, '');
        assert.ok(
          validEfforts.has(effortValue),
          `Example uses unknown reasoningEffort: ${effortValue}`,
        );
      }
    }
    assert.ok(hasAction, `Example return map missing action key: ${mapMatch[0]}`);
  }
}

console.log('polish-strategy-skill-contract.test.mjs passed');
