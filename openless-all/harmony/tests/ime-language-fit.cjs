const assert = require('node:assert/strict');
const { stripTypeScriptTypes } = require('node:module');
const read = name => require('node:fs').readFileSync(`${__dirname}/../entry/src/main/ets/components/ime/${name}.ets`, 'utf8');
const source = stripTypeScriptTypes(read('ImeMetrics'));
import('data:text/javascript,' + encodeURIComponent(source)).then(({ ImeMetrics: m }) => {
  for (const scale of [0, 0.72, 1, 1.15, 1.3]) {
    for (const width of [26, 31, 35, 40, 52, 66]) {
      const main = m.languageSize(m.LANGUAGE, scale, width);
      const small = m.languageSize(m.LANGUAGE_SMALL, scale, width);
      assert.ok(main > small && main + 1.5 * small <= width - 4 + 1e-6);
      if (width >= 52) assert.equal(main, m.scaled(width >= 64 ? 21 : m.LANGUAGE, scale * m.DESIGN_KEY_HEIGHT));
    }
  }
  assert.equal(m.languageSize(m.LANGUAGE, 1, 0), m.LANGUAGE);
  assert.equal(read('ImeKey').split('ImeMetrics.languageSize(').length - 1, 2);
}).catch(e => { console.error(e); process.exitCode = 1; });
