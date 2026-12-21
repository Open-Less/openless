import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const core = readFileSync(
  join(REPO_ROOT, 'openless-all/app/crates/openless-core/src/style_packs.rs'),
  'utf8',
);
const desktopStyles = JSON.parse(
  readFileSync(join(REPO_ROOT, 'openless-all/desktop/ui/assets/styles.json'), 'utf8'),
);

const coreDefaults = [
  ...core.matchAll(
    /PolishMode::(Raw|Light|Structured|Formal) => StylePack \{\s*id:[^\n]+\n\s*name: ("(?:[^"\\]|\\.)*")\.into\(\),\s*description: ("(?:[^"\\]|\\.)*")\.into\(\),/g,
  ),
].map((match) => ({
  id: `builtin.${match[1].toLowerCase()}`,
  baseMode: match[1].toLowerCase(),
  name: JSON.parse(match[2]),
  description: JSON.parse(match[3]),
}));
assert.equal(coreDefaults.length, 4, 'must verify all 4 shipped Core builtin style packs');

function lookupKey(dict, dottedKey) {
  let cursor = dict;
  for (const part of dottedKey.split('.')) {
    if (cursor == null || typeof cursor !== 'object' || !(part in cursor)) return undefined;
    cursor = cursor[part];
  }
  return typeof cursor === 'string' ? cursor : undefined;
}

const localeNames = ['zh-CN', 'zh-TW', 'en', 'de', 'es', 'fr', 'ja', 'ko'];
const locales = Object.fromEntries(
  localeNames.map((code) => [
    code,
    JSON.parse(readFileSync(join(REPO_ROOT, 'shared', 'locales', `${code}.json`), 'utf8')),
  ]),
);

// 1. Desktop GPUI styles.json must match Core's shipped builtin names & descriptions.
for (const pack of coreDefaults) {
  assert.equal(
    desktopStyles.names[pack.baseMode],
    pack.name,
    `styles.json names.${pack.baseMode} must match Core default name`,
  );
  assert.ok(
    Array.isArray(desktopStyles.descriptions[pack.baseMode]) &&
      desktopStyles.descriptions[pack.baseMode].includes(pack.description),
    `styles.json descriptions.${pack.baseMode} must cover Core default description`,
  );
}

// 2. Required builtin tag translations must remain mapped in desktop styles.json.
for (const [baseMode, tag, key] of [
  ['raw', '最小改写', 'style.pack.builtinTags.minimalEdits'],
  ['light', '强纠错', 'style.pack.builtinTags.strongCorrection'],
  ['light', '沟通', 'style.pack.builtinTags.communication'],
  ['light', '自然', 'style.pack.builtinTags.natural'],
  ['structured', '条理', 'style.pack.builtinTags.organized'],
  ['structured', 'AI 编程', 'style.pack.builtinTags.aiCoding'],
  ['structured', '技术结构化', 'style.pack.builtinTags.technicalStructure'],
  ['formal', '工作沟通', 'style.pack.builtinTags.workplaceCommunication'],
]) {
  assert.equal(
    desktopStyles.tags?.[baseMode]?.[tag],
    key,
    `styles.json tags.${baseMode}["${tag}"] must map to ${key}`,
  );
}

// 3. Every mode name, description, and mapped builtin tag key must exist in all 8 locales.
const allTagKeys = new Set(
  Object.values(desktopStyles.tags ?? {}).flatMap((map) => Object.values(map)),
);
for (const [locale, bundle] of Object.entries(locales)) {
  for (const pack of coreDefaults) {
    const nameKey = `style.modes.${pack.baseMode}.name`;
    const descKey = `style.modes.${pack.baseMode}.desc`;
    const translatedName = lookupKey(bundle, nameKey);
    const translatedDesc = lookupKey(bundle, descKey);
    assert.ok(translatedName?.trim(), `${locale}: missing ${nameKey}`);
    assert.ok(translatedDesc?.trim(), `${locale}: missing ${descKey}`);
  }
  for (const tagKey of allTagKeys) {
    const translated = lookupKey(bundle, tagKey);
    assert.ok(translated?.trim(), `${locale}: missing ${tagKey}`);
  }
}

// 4. Switching locales produces distinct translated labels for shipped builtins.
assert.notEqual(
  lookupKey(locales.en, 'style.modes.light.name'),
  lookupKey(locales.de, 'style.modes.light.name'),
);
assert.notEqual(
  lookupKey(locales.en, 'style.modes.light.desc'),
  lookupKey(locales.de, 'style.modes.light.desc'),
);

console.log('style-pack-localization.test.mjs passed');
