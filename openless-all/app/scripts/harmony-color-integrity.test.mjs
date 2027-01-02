import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync, mkdtempSync, mkdirSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';

const root = new URL('../../harmony/', import.meta.url);
const load = (mode) => new Map(JSON.parse(readFileSync(new URL(`entry/src/main/resources/${mode}/element/color.json`, root))).color.map(c => [c.name, c.value]));
const argb = (rgb, alpha) => `#${alpha}${rgb.replace('#', '')}`.toUpperCase();

test('ArkUI resources use alpha FIRST, never CSS RRGGBBAA (including white and accent tints)', () => {
  for (const mode of ['base', 'dark']) {
    const c = load(mode);
    for (const name of ['sky', 'cyan', 'indigo', 'emerald']) {
      assert.equal(c.get(`c_accent_${name}_soft`), argb(c.get(`c_accent_${name}`), mode === 'base' ? '1F' : '33'));
    }
    const expected = mode === 'base' ? {
      c_settings_sky_surface: ['FFFFFF', 'E6'], c_settings_sky_border: ['0F172A', '0F'],
      c_settings_plain_border: ['0F172A', '14'], c_settings_plain_shadow: ['0F172A', '0B'],
      c_account_empty_surface: ['FFFFFF', 'E0'], c_account_empty_border: ['FFFFFF', 'D6'],
      c_glass_hi: ['FFFFFF', 'E8'], c_glass_lo: ['FFFFFF', 'B8'], c_glass_edge: ['FFFFFF', '66'],
      c_dock_tint: ['FFFFFF', '26'], c_card_shadow: ['0F172A', '0B'],
      c_dock_scrim: ['0F172A', '10'], c_bg_transparent: ['ECEEF2', '00'], c_text_2: ['1F2937', '9E'],
    } : {
      c_settings_sky_border: ['FFFFFF', '14'], c_settings_plain_border: ['FFFFFF', '14'],
      c_account_empty_surface: ['1B212D', 'DB'], c_account_empty_border: ['FFFFFF', '17'],
      c_glass_hi: ['1C1D21', 'E8'], c_glass_lo: ['18191D', 'B8'], c_glass_edge: ['FFFFFF', '33'],
      c_dock_tint: ['000000', '40'], c_card_shadow: ['000000', '00'],
      c_dock_scrim: ['000000', '30'], c_bg_transparent: ['000000', '00'], c_text_2: ['EBEBF5', '99'],
    };
    Object.assign(expected, {
      c_dock_selection: [mode === 'base' ? '787880' : 'FFFFFF', '24'],
      c_settings_switch_off: ['787880', '47'], c_settings_switch_thumb_shadow: ['000000', '33'],
      c_float_shadow: ['000000', mode === 'base' ? '1F' : '52'],
      c_accent_shadow: ['2B5EED', '2E'],
      c_dock_shadow: mode === 'base' ? ['0F172A', '17'] : ['000000', '66'],
      ime_key_shadow: ['000000', mode === 'base' ? '1F' : '59'],
      ime_key_stroke: mode === 'base' ? ['000000', '26'] : ['FFFFFF', '1A'],
      ime_foreground: [mode === 'base' ? '000000' : 'FFFFFF', 'E6'],
      ime_secondary: mode === 'base' ? ['000000', '80'] : ['FFFFFF', '99'],
      ime_hint_secondary: mode === 'base' ? ['000000', '4D'] : ['FFFFFF', '59'],
      ime_function_shadow: ['000000', mode === 'base' ? '33' : '59'],
      ime_function_stroke: [mode === 'base' ? '000000' : 'FFFFFF', '0D'],
      ime_enter_shadow: mode === 'base' ? ['000000', '33'] : ['FFFFFF', '59'],
      ol_divider: [mode === 'base' ? '000000' : 'FFFFFF', '14'],
      ol_text_primary: [mode === 'base' ? '000000' : 'FFFFFF', mode === 'base' ? 'E5' : 'E6'],
      ol_text_secondary: [mode === 'base' ? '000000' : 'FFFFFF', '99'],
      ol_text_tertiary: [mode === 'base' ? '000000' : 'FFFFFF', '4D'],
      ol_icon_primary: [mode === 'base' ? '000000' : 'FFFFFF', mode === 'base' ? 'E5' : 'E6'],
      ol_icon_secondary: [mode === 'base' ? '000000' : 'FFFFFF', '99'],
      ol_pressed: [mode === 'base' ? '000000' : 'FFFFFF', mode === 'base' ? '12' : '1A'],
      ol_hover: [mode === 'base' ? '000000' : 'FFFFFF', mode === 'base' ? '0A' : '0F'],
      ol_scrim: ['000000', mode === 'base' ? '66' : '99'],
      c_scrim: ['000000', mode === 'base' ? '66' : '99'],
      ol_glass: [mode === 'base' ? 'FFFFFF' : '1C1C1E', mode === 'base' ? 'E8' : 'D9'],
      ol_glass_strong: [mode === 'base' ? 'FFFFFF' : '242426', mode === 'base' ? 'F5' : 'F0'],
      ol_glass_sunken: [mode === 'base' ? 'FFFFFF' : '101012', mode === 'base' ? 'D9' : 'CC'],
      ol_glow_a: ['007DFF', mode === 'base' ? '1F' : '33'],
      ol_glow_b: ['4D7CFF', mode === 'base' ? '1A' : '2B'],
      ol_glow_c: ['7A5CFF', mode === 'base' ? '14' : '1F'],
    });
    if (mode === 'dark') expected.c_settings_plain_shadow = ['000000', '00'];
    for (const name of ['sky', 'cyan', 'indigo', 'emerald']) {
      expected[`c_accent_${name}_soft`] = [c.get(`c_accent_${name}`).slice(1), mode === 'base' ? '1F' : '33'];
    }
    for (const [name, value] of c) {
      assert.match(value, /^#(?:[0-9A-F]{6}|[0-9A-F]{8})$/, `${mode}/${name}`);
      if (value.length === 9) assert.ok(name in expected, `${mode}/${name}: new alpha color needs an explicit RGB/alpha contract`);
    }
    for (const [name, [rgb, alpha]] of Object.entries(expected)) {
      assert.equal(c.get(name), argb(rgb, alpha), `${mode}/${name}: ArkUI requires #AARRGGBB`);
      const css = `#${rgb}${alpha}`;
      if (css !== argb(rgb, alpha)) assert.notEqual(c.get(name), css);
    }
  }
  assert.equal(argb('FFFFFF', '20'), '#20FFFFFF');
  assert.notEqual(argb('FFFFFF', '20'), '#FFFFFF20');
});

test('canvas and card roles stay neutral/sky, independent of user accent injection', () => {
  const light = load('base'); const dark = load('dark');
  assert.equal(light.get('c_canvas_sky'), '#DCEBFF');
  assert.equal(light.get('c_bg'), '#EFF4FA');
  assert.equal(light.get('c_card_alt'), '#E3E6EC');
  assert.equal(light.get('c_card'), '#F8F9FB');
  assert.equal(dark.get('c_canvas_sky'), '#000000');
  assert.equal(dark.get('c_bg'), '#000000');
  assert.equal(dark.get('c_card'), '#1C1C1E');
  const theme = readFileSync(new URL('entry/src/main/ets/common/Theme.ets', root), 'utf8');
  for (const [method, resource] of [['bg', 'c_bg'], ['card', 'c_card']]) {
    assert.ok(theme.includes(`static ${method}(): Resource {\n    return $r('app.color.${resource}');`));
  }
});

test('resource-ID gate rejects the exact green background / indigo card cache regression', () => {
  const dir = mkdtempSync(join(tmpdir(), 'harmony-resource-gate-'));
  const put = (path, text) => { mkdirSync(join(dir, path, '..'), { recursive: true }); writeFileSync(join(dir, path), text); };
  const compiled = 'entry/build/default/cache/default/default@CompileArkTS/esmodule/debug/entry/src/main/ets/common/Theme.ts';
  const script = new URL('scripts/verify-harmony-resource-ids.py', root).pathname;
  try {
    put('entry/src/main/ets/common/Theme.ets', "return $r('app.color.c_bg'); return $r('app.color.c_card');");
    put('entry/build/default/intermediates/res/default/ResourceTable.txt', 'color c_accent_emerald 0x0100000d\ncolor c_accent_indigo 0x0100000f\ncolor c_bg 0x01000019\ncolor c_card 0x0100001c\n');
    put(compiled, '{ "id": 16777229 }; { "id": 16777231 };');
    const stale = spawnSync('python3', [script, dir], { encoding: 'utf8' });
    assert.notEqual(stale.status, 0);
    assert.match(stale.stderr, /Stale compiled resource IDs: c_bg/);
    put(compiled, '{ "id": 16777241 }; { "id": 16777244 };');
    const fresh = spawnSync('python3', [script, dir], { encoding: 'utf8' });
    assert.equal(fresh.status, 0, fresh.stderr);
    put('entry/src/main/ets/inputmethod/ImeTheme.ets', "static readonly keyboard = $r('app.color.c_bg');");
    const imeCompiled = compiled.replace('common/Theme.ts', 'inputmethod/ImeTheme.ts');
    assert.notEqual(spawnSync('python3', [script, dir]).status, 0, 'IME theme artifacts must also exist');
    put(imeCompiled, '{ "id": 16777229 };');
    assert.notEqual(spawnSync('python3', [script, dir]).status, 0, 'IME stale IDs fail closed before signing');
    put(imeCompiled, '{ "id": 16777241 };');
    assert.equal(spawnSync('python3', [script, dir]).status, 0);
    rmSync(join(dir, compiled));
    assert.notEqual(spawnSync('python3', [script, dir]).status, 0, 'missing artifacts fail closed');
    const build = readFileSync(new URL('scripts/build-harmony-app.sh', root), 'utf8');
    assert.ok(build.indexOf('scripts/verify-harmony-resource-ids.py') < build.lastIndexOf('scripts/sign-harmony-hap.py'));
    const ci = readFileSync(new URL('../../scripts/cicd/lib/platforms/harmony.mjs', root), 'utf8');
    assert.ok(ci.includes("'scripts/harmony-color-integrity.test.mjs'"), 'CI must run the color regression gate');
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('native staging removes stale inlined resource IDs and protoBin before syncing/building', () => {
  const build = readFileSync(new URL('scripts/build-harmony-app.sh', root), 'utf8');
  const python = build.split("<< 'PY'\n").find(s => s.startsWith('from pathlib import Path')).split('\nPY')[0];
  // Execute the production invalidation block, with a representative stale
  // Theme artifact: bg 0x0100000d now resolves to c_accent_emerald, card 0x0f
  // to c_accent_indigo. Merely copying .ets leaves this exact device bug alive.
  const syncStart = python.indexOf('shutil.copytree(source, target');
  assert.ok(syncStart > 0, 'source staging must follow cache invalidation');
  const beforeCopy = python.slice(0, syncStart);
  const dir = mkdtempSync(join(tmpdir(), 'harmony-resource-ids-'));
  try {
    for (const path of ['entry/build/cache/Theme.protoBin', 'build/old.hap', '.hvigor/cache/resource-map', 'oh_modules/keep', 'entry/src/main/ets/stale.ets', 'entry/src/main/resources/stale.svg']) {
      mkdirSync(join(dir, path, '..'), { recursive: true });
      writeFileSync(join(dir, path), 'bg=16777229 card=16777231');
    }
    const result = spawnSync('python3', ['-c', beforeCopy, '/unused-source', dir], {
      encoding: 'utf8', env: { ...process.env, OPENLESS_HARMONY_MOBILE_IME: '/unused-ime' },
    });
    assert.equal(result.status, 0, result.stderr);
    for (const path of ['entry/build', 'build', '.hvigor']) assert.equal(existsSync(join(dir, path)), false, path);
    assert.ok(existsSync(join(dir, 'oh_modules/keep')));
    for (const path of ['entry/src/main/ets/stale.ets', 'entry/src/main/resources/stale.svg']) {
      assert.equal(existsSync(join(dir, path)), false, path);
    }
    assert.ok(build.indexOf("shutil.rmtree(build_state)") < build.indexOf('shutil.copytree(source, target'));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
