import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

const root = fileURLToPath(new URL('../../android/app/src/main/java/', import.meta.url));
function* sources(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) yield* sources(path);
    else if (entry.name.endsWith('.kt') && entry.name !== 'NativeJapaneseCopy.kt') yield path;
  }
}

test('every static native Chinese/English copy pair has a Japanese translation', () => {
  const catalog = readFileSync(join(root, 'com/openless/app/mainui/screens/NativeJapaneseCopy.kt'), 'utf8');
  const entries = catalog.split('\n').filter(line => line.includes('|') && !/^\s*(?:"|it\.)/.test(line));
  const keys = new Set(entries.map(line => line.split('|')[0]));
  assert.equal(keys.size, entries.length, 'duplicate Japanese copy keys');
  for (const entry of entries) assert.ok(entry.substring(entry.indexOf('|') + 1).trim(), `empty translation: ${entry}`);
  const checked = new Set();
  for (const path of sources(root)) {
    // Lookahead intentionally handles adjacent helper arguments (key, Chinese, English).
    for (const [, zh, en] of readFileSync(path, 'utf8').matchAll(/(?="([^"\n]*)",\s*"([^"\n]*)")/g)) {
      if (!/[\u4e00-\u9fff]/.test(zh) || /[\u4e00-\u9fff]/.test(en) || !/[A-Za-z]/.test(en) || (zh + en).includes('$')) continue;
      assert.ok(keys.has(en), `missing Japanese copy for ${en} in ${path}`);
      checked.add(en);
    }
  }
  assert.ok(checked.size >= 880, 'native copy coverage unexpectedly shrank');
});
