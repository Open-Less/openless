// Node 22.18+. Only the production directory methods and startup hook, with synthetic storage.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { stripTypeScriptTypes } = require("node:module");
const vm = require("node:vm");
const source = readFileSync(join(__dirname, "../entry/src/main/ets/inputmethod/InputSession.ets"), "utf8");
const methods = source.slice(source.indexOf("  private vocabularyDirCache:"), source.indexOf("  private localWords("));
const hook = source.match(/if \(!password\) this\.vocabularyDir\(\);\s+if \(!password\) this\.prepareRime\(/);
assert.ok(hook && hook.index > source.indexOf("this.compatibilityEditor = !attribute.bundleName"));
const code = ["class Session {", methods, "privacyRestricted() { return this.restricted; }",
  "start(password) {", hook[0].split(";")[0], "} } new Session()"].join("\n");
const flush = () => new Promise(resolve => setImmediate(resolve));
function fixture() {
  const settings = { editorVerified: true, password: false };
  const requests = [], migrations = [];
  const session = vm.runInNewContext(stripTypeScriptTypes(code), {
    imeStorage: { get: key => settings[key] }, initIdiomCache() {}, initMedicalCache() {},
    imeVocabularyDir() { const request = Promise.withResolvers(); requests.push(request); return request.promise; },
    ImeVocabulary: { migrateLegacy(dir) { migrations.push(dir); } }
  });
  Object.assign(session, { client: {}, context: {}, generation: 1 });
  return { session, settings, requests, migrations };
}

async function main() {
  const { session, settings, requests, migrations } = fixture();
  session.start(false);
  assert.equal(requests.length, 1, "lookup starts before the first candidate");
  session.vocabularyDir();
  assert.equal(requests.length, 1);
  session.generation++; session.client = {}; // Same extension context, new editor.
  session.start(false);
  assert.equal(requests.length, 2);
  requests[0].resolve("old"); await flush();
  assert.deepEqual(migrations, []);
  assert.equal(session.vocabularyDir(), "");
  assert.equal(requests.length, 2, "old completion must not release new lookup");
  requests[1].reject(new Error("temporarily unavailable")); await flush();
  session.vocabularyDir();
  assert.equal(requests.length, 3);
  settings.password = true; requests[2].resolve("revoked"); await flush();
  assert.deepEqual(migrations, []);
  settings.password = false; session.vocabularyDir();
  requests[3].resolve("current"); await flush();
  assert.equal(session.vocabularyDir(), "current");
  assert.deepEqual(migrations, ["current"]);
  const cold = fixture();
  cold.session.start(true);
  cold.session.restricted = true; cold.session.start(false);
  cold.session.restricted = false; cold.settings.editorVerified = false; cold.session.start(false);
  cold.settings.editorVerified = true; cold.session.compatibilityEditor = true; cold.session.start(false);
  assert.equal(cold.requests.length, 0);
  cold.session.compatibilityEditor = false; cold.session.start(false);
  cold.requests[0].resolve("ready"); await flush();
  assert.equal(cold.session.vocabularyDir(), "ready", "first candidate uses warmed directory");
  console.log("PASS: prewarm, single-flight, editor switch, late completion, retry, privacy revocation");
}
main().catch(error => { console.error(error); process.exitCode = 1; });
