import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const root = new URL('../', import.meta.url);
const inputSession = readFileSync(new URL('entry/src/main/ets/inputmethod/InputSession.ets', root), 'utf8');
const settingsPage = readFileSync(new URL('entry/src/main/ets/pages/SettingsPage.ets', root), 'utf8');
const entryAbility = readFileSync(new URL('entry/src/main/ets/entryability/EntryAbility.ets', root), 'utf8');
const nav = readFileSync(new URL('entry/src/main/ets/components/Nav.ets', root), 'utf8');

const settingsMethod = inputSession.match(/settings\(\): void \{([\s\S]*?)\n  \}/)?.[1];
assert.ok(settingsMethod, 'InputSession.settings() exists');
assert.match(settingsMethod, /this\.cancelVoice\(\)/);
assert.match(settingsMethod, /this\.requireFullAccess\('应用设置'\)/);
assert.match(settingsMethod, /startAbility\(\{ bundleName: 'openless\.hm\.com', abilityName: 'EntryAbility',\s*parameters: \{ route: 'settings-keyboard' \} \}\)/);
assert.match(entryAbility, /want\?\.parameters\?\.route/);

const navEntries = settingsPage.match(/private navEntries\(\): SettingsDestination\[\] \{([\s\S]*?)\n  \}/)?.[1];
assert.ok(navEntries, 'SettingsPage.navEntries() exists');
const available = nav.match(/static available\(id: string, wide: boolean\): boolean \{([\s\S]*?)\n  \}/)?.[1];
assert.ok(available, 'Nav.available() exists');
assert.doesNotMatch(available, /id !== 'settings-keyboard'/, 'tablet windows must keep the keyboard settings entry reachable');
assert.match(available, /id !== 'settings-installation'/, 'only setup flow and nested keyboard pages stay out of the wide index');
assert.match(navEntries, /Nav\.available\(entry\.id, this\.isWide\(\)\)/);

console.log('Harmony keyboard settings navigation contract PASS');
