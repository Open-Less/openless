// node tests/ime-learned-external.cjs (Node 22.18+). Only in-memory synthetic entries.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { stripTypeScriptTypes } = require("node:module");
const vm = require("node:vm");
const source = path => readFileSync(join(__dirname, "../entry/src/main/ets", path), "utf8");
const session = source("inputmethod/InputSession.ets");
function method(text, name) {
  const start = text.indexOf("  " + name + "(");
  assert.notEqual(start, -1);
  return text.slice(start, text.indexOf("\n  }", start) + 4);
}
const settings = { password: false, editorVerified: true };
const learned = { enabled: true, text: "同名", code: "tongming" };
const globals = {
  imeStorage: { get: key => settings[key] },
  optionalPackHit: () => "同鸣", idiomWordsSync: () => [], medicalWordsSync: () => [],
  idiomHitsSync: () => [], medicalHitsSync: () => [],
  idiomShardCachedForQuery: () => true, medicalShardCachedForQuery: () => true,
  data: { learned: [learned], packs: [] }
};
const code = ["class Vocabulary { refresh() { return data; }",
  method(source("data/ImeVocabulary.ets"), "matches"), "}",
  "class Session { vocabulary = new Vocabulary(); privacyRestricted() { return this.restricted; }",
  ...["private vocabularyDir", "private localWords", "private externalValid"].map(name => method(session, name)),
  "} new Session()"].join("\n");
const model = vm.runInNewContext(stripTypeScriptTypes(code), globals);
Object.assign(model, { context: {}, vocabularyDirCache: "synthetic", encoding: "tongming",
  candidateBase: 0, cloudChoices: [] });
const valid = (text, source = "vocabulary") => model.externalValid({ text, source });
assert.deepEqual(Array.from(model.localWords()), ["同名", "同鸣"]);
assert.equal(valid("同名"), true, "same-code personal word must remain selectable");
assert.equal(valid("同鸣"), true);
assert.equal(valid("同名", "cloud"), false);
assert.equal(valid("未展示"), false);
learned.enabled = false;
assert.equal(valid("同名"), false);
learned.enabled = true;
model.encoding = "ming";
assert.equal(valid("同名"), false);
model.encoding = "tongming";
for (const [obj, key, value] of [[model, "candidateBase", 1], [model, "restricted", true],
  [model, "compatibilityEditor", true], [settings, "password", true], [settings, "editorVerified", false]]) {
  const old = obj[key]; obj[key] = value;
  assert.equal(valid("同名"), false, key); obj[key] = old;
}
console.log("PASS: same-code personal + pack 2/2; stale, disabled, source, page and privacy guards");
