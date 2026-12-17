#!/usr/bin/env node
// Evidence inventory, NOT a claim of visual or functional parity.
import { readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
const htmlURL = new URL('../../../docs/design/mobile-ui-wireframe.html', import.meta.url);
const outputURL = new URL('../settings-prototype-inventory.json', import.meta.url);
const html = readFileSync(htmlURL, 'utf8');
const line = (offset) => html.slice(0, offset).split('\n').length;
const spans = [
  ['root', '  // Settings (iOS-style live searchable settings list', '/* ---- Real OpenLess Voice'],
  ['speechMethod', 'function renderNav2VoiceSettingsBody', 'function renderNav2KeyboardSettingsBody'],
  ['keyboardPrefs', 'function renderNav2KeyboardSettingsBody', 'function renderNav2TypingSettingsBody'],
  ['typingPrefs', 'function renderNav2TypingSettingsBody', 'function renderNav2SettingsRootBody'],
  ['appearance', 'function renderNav2AppearanceSettingsBody', 'function renderNav2DeveloperSettingsBody'],
  ['developer', 'function renderNav2DeveloperSettingsBody', '// Enriched Voice / Keyboard'],
  ['installation', 'function renderKeyboardInstallScreen', 'function renderAudioEnhancementScreen'],
  ['audioEnhancement', 'function renderAudioEnhancementScreen', 'function renderAccountScreen'],
  ['account', 'function renderAccountScreen', 'function renderHelpScreen'],
  ['help', 'function renderHelpScreen', 'function renderReleaseNotesScreen'],
  ['releaseNotes', 'function renderReleaseNotesScreen', 'function renderPrivacyScreen'],
  ['privacy', 'function renderPrivacyScreen', 'function renderLicenseScreen'],
  ['license', 'function renderLicenseScreen', ' * Keyboard Extension Renderers'],
];
const occurrences = (token) => Array.from(html.matchAll(new RegExp(token, 'g')), m => line(m.index));
function evidence(id, start, end) {
  const a = html.indexOf(start), b = html.indexOf(end, a + start.length);
  if (a < 0 || b < a) throw new Error(`Missing prototype span: ${id}`);
  const body = html.slice(a, b);
  const attributes = [...new Set(body.match(/data-(?:nav2-[a-z0-9-]+|action|dialog|switch)/g))].sort();
  return { id, sourceLines: [line(a), line(b)],
    attributes: attributes.map(name => ({ name, occurrences: occurrences(name) })),
    literalTargets: [...body.matchAll(/data-(?:nav2-(?:push|sub)|action|dialog)="([^"]+)"/g)]
      .map(m => ({ attribute: m[0].split('=')[0], value: m[1], line: line(a + m.index) })),
  };
}
const pages = spans.map(([id, a, b]) => evidence(id, a, b));
const sheetIds = ['devAddProvider', 'accountSyncPass', 'accountSyncServer', 'accountSyncRestore', 'sysKbSettings', 'confirmDelete'];
const sheets = sheetIds.map(id => {
  const start = html.indexOf(`sheet.type === "${id}"`, html.indexOf('function renderNav2BottomSheet'));
  const next = html.indexOf('} else if (sheet', start + 1);
  const end = next < 0 ? html.indexOf('  const isTall', start) : next;
  if (start < 0 || end < start) throw new Error(`Missing sheet: ${id}`);
  const body = html.slice(start, end);
  return { id, sourceLines: [line(start), line(end)],
    attributes: [...new Set(body.match(/data-nav2-[a-z0-9-]+/g))].sort()
      .map(name => ({ name, occurrences: occurrences(name) })),
  };
});
const report = { source: 'docs/design/mobile-ui-wireframe.html',
  sha256: createHash('sha256').update(html).digest('hex'),
  note: 'Source evidence only. Attribute occurrences include renderers and binding sites; they are not runtime tests. See SETTINGS_DEPTH_ALIGNMENT.md for implementation gaps.',
  pages, sheets,
  floatingMenus: ['data-nav2-toggle-capture-menu', 'data-nav2-dev-open-picker'].map(name => ({ name, occurrences: occurrences(name) })),
};
const json = JSON.stringify(report, null, 2) + '\n';
if (process.argv.includes('--check')) {
  if (readFileSync(outputURL, 'utf8') !== json) throw new Error('Prototype inventory is stale; regenerate and review the alignment checklist.');
  console.log(`Prototype inventory current: ${pages.length} page bodies, ${sheets.length} settings sheet types, 2 anchored menus.`);
} else {
  writeFileSync(outputURL, json);
  console.log(`Wrote ${outputURL.pathname}`);
}
