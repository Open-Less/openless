import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { navigationGlobals } from './harmony-ui-test-globals.mjs';
const read = (name) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
function harness(bp = 'sm') {
  const state = new Map([['bp', bp], ['route', 'settings']]);
  const { Nav } = navigationGlobals({ put: (k, v) => state.set(k, v) }, { get: (k) => state.get(k) });
  return { Nav, state };
}
test('H3 phone preserves every keyboard destination; wide deep links and saved paths do not', () => {
  const { Nav, state } = harness();
  const ids = Array.from(Nav.settingsItems()).filter(x => x.groups.includes('keyboard')).map(x => x.id);
  assert.equal(ids.length, 6);
  for (const id of ids) { Nav.go(id); assert.equal(state.get('route'), id); }
  state.set('bp', 'lg'); Nav.reconcileLayout();
  assert.equal(state.get('route'), 'settings');
  for (const id of ids) {
    Nav.go(id); assert.equal(state.get('route'), 'settings');
    Nav.start(id); assert.equal(state.get('route'), 'settings');
    state.set('navPath-settings', id); Nav.openPrimary('settings');
    assert.equal(state.get('route'), 'settings');
  }
  state.set('bp', 'sm'); Nav.go(ids[0]); assert.equal(state.get('route'), ids[0]);
});
test('H3 resize waits for modal release and then removes keyboard history', () => {
  const { Nav, state } = harness();
  Nav.go('settings-keyboard'); Nav.acquireOverlay('sheet'); state.set('bp', 'xl');
  Nav.reconcileLayout(); assert.equal(state.get('route'), 'settings-keyboard');
  Nav.releaseOverlay('sheet'); assert.equal(state.get('route'), 'settings');
  Nav.back(); assert.notEqual(state.get('route'), 'settings-keyboard');
});
test('H3 documents are independent searchable destinations with readable native body text', () => {
  const { Nav } = harness();
  for (const id of ['settings-help', 'settings-about', 'settings-privacy-policy', 'settings-terms']) {
    assert.equal(Nav.known(id), true); assert.equal(Nav.rootOf(id), 'settings');
  }
  const doc = read('components/settings/SupportDocument.ets');
  assert.match(doc, /phoneOnly: true/);
  assert.match(doc, /!section.phoneOnly \|\| !this.wide/);
  assert.doesNotMatch(doc, /maxLines|Ellipsis|Web\(/);
  for (const text of ['手动快照不等同于端到端加密同步', '不会删除云端快照', 'AGPL-3.0-only', '2.0.5 开发线']) assert.ok(doc.includes(text));
  assert.match(read('pages/SettingsPage.ets'), /AppStorage.get<string>\('appVersion'\)/);
});
test('H3 main app action icons no longer use custom resource artwork', () => {
  for (const file of ['components/ProductNavigation.ets', 'pages/LibraryPages.ets', 'pages/ToolPages.ets', 'pages/SettingsPage.ets', 'components/settings/SettingsEntryRow.ets']) {
    assert.doesNotMatch(read(file), /app.media.(?:dock_|settings_|style_|market_close|account_)/, file);
  }
  for (const file of ['components/library/InstalledStyleCard.ets', 'components/library/MarketStyleCard.ets']) {
    const source = read(file); assert.match(source, /Button\(/); assert.doesNotMatch(source, /♥|♡|activateOnKey/);
  }
});
