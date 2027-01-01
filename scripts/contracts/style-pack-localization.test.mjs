import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const read = (path) => JSON.parse(readFileSync(join(REPO_ROOT, path), 'utf8'));
const catalog = read('crates/core/src/builtin_styles/catalog.json');
const desktopStyles = read('crates/desktop-ui/assets/styles.json');
const desktop = read('crates/desktop-ui/assets/desktop.json');
const coreDefaults = catalog.filter((pack) => pack.id.startsWith('builtin.'));
assert.equal(coreDefaults.length, 4, 'must verify all 4 shipped Core builtin style packs');
assert.deepEqual(coreDefaults.map((p) => p.id).sort(), [
  'builtin.formal', 'builtin.light', 'builtin.raw', 'builtin.structured',
]);
for (const pack of coreDefaults) assert.equal(pack.id, 'builtin.' + pack.baseMode);
assert.equal(catalog.length, 5);
const intent = catalog.find((pack) => pack.id === 'openless.intent-reconstruction');
assert.equal(intent.baseMode, 'structured');
assert.equal(intent.originPackId, 'eb6a236e-3bc3-4a04-8168-851bdf797230');
assert.equal(intent.originAuthorLogin, 'appergb');
assert.equal(desktopStyles.names, undefined, 'current names must come from Core');

function lookupKey(dict, dottedKey) {
  let cursor = dict;
  for (const part of dottedKey.split('.')) {
    if (cursor == null || typeof cursor !== 'object' || !(part in cursor)) return undefined;
    cursor = cursor[part];
  }
  return typeof cursor === 'string' ? cursor : undefined;
}

const localeNames = ['en', 'zh-CN', 'zh-TW', 'ja', 'ko', 'es', 'fr', 'de'];
const locales = Object.fromEntries(
  localeNames.map((code) => [
    code,
    JSON.parse(readFileSync(join(REPO_ROOT, 'shared', 'locales', `${code}.json`), 'utf8')),
  ]),
);

// The build embeds these eight columns in order. A missing translation may not
// pass by showing the original Chinese or a dotted message key.
function translated(code, key) {
  const value = lookupKey(locales[code], key);
  assert.ok(value?.trim(), code + ' missing ' + key);
  assert.equal(desktop[key]?.length, localeNames.length, key);
  assert.equal(desktop[key][localeNames.indexOf(code)], value, code + ' ' + key);
  return value;
}

for (const pack of catalog) {
  const key = pack === intent ? 'intent' : pack.baseMode;
  const prefix = 'style.modes.' + key;
  assert.equal(pack.examples.length, 1);
  assert.equal(pack.tags.length, 2);
  const expected = new Map([
    [pack === intent ? 'desktop.intentPack' : prefix + '.name', pack.name],
    [pack === intent ? 'desktop.intentDescription' : prefix + '.desc', pack.description],
    [pack === intent ? 'desktop.intentSample' : prefix + '.sample', pack.examples[0].output],
    ...pack.tags.map((tag, index) => [`desktop.styleTags.${key}.${index}`, tag]),
  ]);
  assert.ok(!desktopStyles.descriptions[key].includes(pack.description));
  assert.ok(!desktopStyles.versions[key].includes(pack.version));
  for (const [field, source] of expected) {
    assert.equal(translated('zh-CN', field), source, pack.id + ' ' + field);
  }
  for (const code of localeNames) {
    assert.equal(locales[code].desktop.styleTags[key].length, pack.tags.length);
    for (const field of expected.keys()) translated(code, field);
    const description = translated(code, pack === intent ? 'desktop.intentDescription' : prefix + '.desc');
    assert.notEqual(description, translated(code, 'desktop.legacyStyleDescriptions.' + key));
    if (key === 'structured') {
      assert.match(translated(code, prefix + '.sample'), /^1\. [^\n]+\n2\. [^\n]+$/);
    }
  }
}

// Keep the shipped description and tag aliases available for older installations.
const previous = [
  ...read('crates/core/src/builtin_styles/releases/dictation-2.0.5-beta.5.json'),
  read('crates/core/src/builtin_styles/releases/intent-reconstruction-2.1.0.json'),
];
assert.equal(previous.length, 5);
for (const pack of previous) {
  const key = pack.id === intent.id ? 'intent' : pack.baseMode;
  assert.ok(desktopStyles.versions[key].includes(pack.version), pack.id);
  assert.ok(desktopStyles.descriptions[key].includes(pack.description), pack.id);
  for (const tag of key === 'intent' ? pack.tags.slice(0, 1) : pack.tags) {
    assert.ok(desktopStyles.tags[key][tag], pack.id + ' ' + tag);
  }
}

// 2. Required builtin tag translations must remain mapped in desktop styles.json.
for (const [baseMode, tag, key] of [
  ['intent', '全局意图', 'desktop.intentTag'],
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

// 3. Legacy tag mappings must also resolve in the actual desktop matrix.
for (const code of localeNames) {
  for (const tags of Object.values(desktopStyles.tags)) {
    for (const key of Object.values(tags)) translated(code, key);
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
