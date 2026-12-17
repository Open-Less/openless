// Exercise the real route stack without an ArkUI runtime (Node 22.13+).
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../entry/src/main/ets/components/Nav.ets', import.meta.url), 'utf8');
const code = stripTypeScriptTypes(source.replace(/^import .*$/gm, '').replace(/^export /gm, ''));
for (const wide of [false, true]) {
  for (const origin of ['overview', 'style', 'vocab', 'settings', 'settings-models']) {
    const storage = new Map([['route', origin], ['bp', wide ? 'lg' : 'sm']]);
    const Nav = runInNewContext(code + '\nNav', {
      AppStorage: storage, Store: { put: (key, value) => storage.set(key, value) },
      Layout: { isWide: () => wide },
    });
    Nav.go(Nav.TRANSLATION);
    assert.equal(storage.get('route'), Nav.TRANSLATION);
    for (let i = 0; i < 3; ++i) {
      Nav.go('settings-advanced');
      assert.equal(storage.get('route'), 'settings-advanced');
      assert.equal(Nav.backTarget('settings-advanced'), Nav.TRANSLATION);
      Nav.back();
      assert.equal(storage.get('route'), Nav.TRANSLATION);
    }
    Nav.back();
    assert.equal(storage.get('route'), origin);
  }
}
console.log('Translation model round trips passed for 5 callers on both layouts');
