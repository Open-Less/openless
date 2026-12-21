import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = path.resolve(root, '..', '..');

const typographyCss = fs.readFileSync(path.join(root, 'src/styles/typography.css'), 'utf8');
const buttonCss = fs.readFileSync(path.join(root, 'src/ui/controls/button.css'), 'utf8');
const tooltipCss = fs.readFileSync(path.join(root, 'src/ui/styles/tooltip.css'), 'utf8');
const startupJs = fs.readFileSync(path.join(root, 'public/startup.js'), 'utf8');
const i18nTs = fs.readFileSync(path.join(root, 'src/i18n/index.ts'), 'utf8');
const remoteCss = fs.readFileSync(path.join(repoRoot, 'shared/assets/remote-input/style.css'), 'utf8');
const remoteJs = fs.readFileSync(path.join(repoRoot, 'shared/assets/remote-input/app.js'), 'utf8');
const linuxRemoteRs = fs.readFileSync(
  path.join(repoRoot, 'openless-all/linux/host/src/remote_input.rs'),
  'utf8',
);

// Rule 0: boot lang is set synchronously before async locale bundles resolve.
assert.match(startupJs, /document\.documentElement\.lang\s*=/);
assert.match(i18nTs, /applyDocumentLocale\(initialLng\)/);

// Rule 1 & 2: heading text-wrap: balance appears AFTER paragraph text-wrap: pretty so <p> titles balance.
const prettyIdx = typographyCss.indexOf('text-wrap: pretty;');
const balanceIdx = typographyCss.indexOf('text-wrap: balance;');
assert.ok(prettyIdx > -1 && balanceIdx > prettyIdx, 'headings balance must come after paragraph pretty');
assert.match(typographyCss, /\.ol-empty-title/);
assert.match(typographyCss, /\.ol-gha-heading/);

// Rule 3: tabular-nums on dynamic/tabular numeric elements.
assert.match(typographyCss, /font-variant-numeric:\s*tabular-nums;/);
assert.match(remoteCss, /font-variant-numeric:\s*tabular-nums;/);

// Rule 4: .ol-button must not reset button labels back to white-space: normal.
assert.match(buttonCss, /\.ol-button\s*\{[^}]*white-space:\s*nowrap;[^}]*flex-shrink:\s*0;/s);
assert.doesNotMatch(buttonCss, /\.ol-button\s*\{[^}]*white-space:\s*normal;/s);

// Rule 5: standalone truncation tooltip has viewport fallback when --available-width is absent.
assert.match(tooltipCss, /var\(--available-width,\s*calc\(100vw - 16px\)\)/);
assert.match(remoteCss, /\.rec-header-title\s*\{[^}]*min-width:\s*0;[^}]*text-overflow:\s*ellipsis;/s);

// Rule 6: Chinese body text justification on whole-character measure (>= 15em).
assert.match(typographyCss, /@container ol-prose \(min-width: 15em\)/);
assert.match(typographyCss, /round\(down,\s*min\(100%,\s*26em\),\s*1em\)/);
assert.match(remoteCss, /@container ol-prose \(min-width: 15em\)/);
assert.match(remoteCss, /\.help-step:lang\(zh\)/);

// Rules 7 & 8: :lang(zh) autospace + opening bracket trim-start with code/input exemptions.
assert.match(typographyCss, /:where\(\[lang\]:lang\(zh\)\)\s*\{\s*text-autospace:\s*normal;\s*text-spacing-trim:\s*trim-start;/);
assert.match(remoteCss, /:where\(\[lang\]:lang\(zh\)\)\s*\{\s*text-autospace:\s*normal;\s*text-spacing-trim:\s*trim-start;/);

// Rule 9: Chinese headings word breaks with BudouX + keep-all + anywhere + balance.
assert.match(typographyCss, /\.ol-heading-words:lang\(zh\)\s*\{\s*word-break:\s*keep-all;\s*overflow-wrap:\s*anywhere;\s*text-wrap:\s*balance;/);
assert.match(remoteCss, /\.ol-heading-words:lang\(zh\)\s*\{\s*word-break:\s*keep-all;\s*overflow-wrap:\s*anywhere;\s*text-wrap:\s*balance;/);
assert.match(remoteJs, /ZH_HEADING_CHUNKS/);
assert.match(remoteJs, /createElement\('wbr'\)/);

// Linux host remote input CSS bundles shared motion.css just like desktop.
assert.match(linuxRemoteRs, /include_str!\("(?:\.\.\/){4}shared\/motion\.css"\)/);

// Rule 10: zero line-break: anywhere or word-break: break-all in shipped Web & Remote Input CSS.
function collectCssFiles(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) collectCssFiles(full, out);
    else if (entry.name.endsWith('.css')) out.push(full);
  }
  return out;
}

const shippedCss = [
  ...collectCssFiles(path.join(root, 'src')),
  ...collectCssFiles(path.join(repoRoot, 'shared/assets/remote-input')),
];
for (const file of shippedCss) {
  const css = fs.readFileSync(file, 'utf8');
  assert.doesNotMatch(css, /line-break\s*:\s*anywhere/i, `Forbidden line-break: anywhere in ${file}`);
  assert.doesNotMatch(css, /word-break\s*:\s*break-all/i, `Forbidden word-break: break-all in ${file}`);
}

console.log(`typography-rules-contract.test.mjs passed (${shippedCss.length} shipped CSS files verified)`);
