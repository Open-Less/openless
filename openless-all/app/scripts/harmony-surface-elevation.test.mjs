import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const root = new URL('../../harmony/entry/src/main/', import.meta.url);
const read = path => readFileSync(new URL(path, root), 'utf8');
const colors = variant => Object.fromEntries(JSON.parse(read(`resources/${variant}/element/color.json`)).color.map(({ name, value }) => [name, value]));

test('card edges are distinct from dividers and shared by main app surfaces', () => {
  const theme = read('ets/common/Theme.ets');
  assert.match(theme, /static surfaceEdge\(\): Resource \{\s*return \$r\('app.color.c_settings_plain_border'\)/);
  const kit = read('ets/components/Kit.ets');
  assert.equal((kit.match(/border\(\{ width: '1px', color: Palette.surfaceEdge\(\) \}\)/g) ?? []).length, 2);
  const home = read('ets/pages/OverviewPage.ets');
  assert.equal((home.match(/border\(\{ width: '1px', color: Palette.surfaceEdge\(\) \}\)/g) ?? []).length, 3);
});

test('light surfaces separate canvas, card, recessed controls; dark retains haze-free elevation', () => {
  const light = colors('base');
  assert.equal(light.c_bg, '#F0F2F6');
  assert.equal(light.c_card, '#FFFFFF');
  assert.equal(light.c_card_alt, '#E3E6EC');
  assert.equal(light.c_settings_plain_border, '#140F172A');
  const dark = colors('dark');
  assert.equal(dark.c_bg, '#000000');
  assert.equal(dark.c_card, '#1C1C1E');
  assert.notEqual(dark.c_card_alt, dark.c_card);
  assert.equal(dark.c_settings_plain_border, '#14FFFFFF');
  assert.equal(dark.c_card_shadow, '#00000000');
  assert.equal(dark.c_settings_plain_shadow, '#00000000');
});

test('settings use native primary section headings, breathing room and soft contact shadows', () => {
  const section = read('ets/components/settings/SettingsSection.ets');
  assert.match(section, /SubHeader\(\{ primaryTitle:/);
  assert.match(section, /shadow\(\{ radius: 10, offsetX: 0, offsetY: 2/);
  assert.match(section, /color: \$r\('app.color.c_settings_plain_shadow'\)/);
  const settings = read('ets/pages/SettingsPage.ets');
  assert.match(settings, /rootBody\(\) \{\s*Scroll\(this.rootScroller\) \{\s*Column\(\{ space: Space.lg \}\)/);
});
