import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const remoteCss = fs.readFileSync(path.join(REPO_ROOT, 'shared/assets/remote-input/style.css'), 'utf8');
const remoteJs = fs.readFileSync(path.join(REPO_ROOT, 'shared/assets/remote-input/app.js'), 'utf8');
const sharedRemoteRs = fs.readFileSync(
  path.join(REPO_ROOT, 'crates/adapters-desktop/src/remote_server/transport.rs'),
  'utf8',
);

// Rule 3: tabular-nums on dynamic/tabular numeric elements.
assert.match(remoteCss, /font-variant-numeric:\s*tabular-nums;/);

// Rule 5: truncation safety on recording header title.
assert.match(remoteCss, /\.rec-header-title\s*\{[^}]*min-width:\s*0;[^}]*text-overflow:\s*ellipsis;/s);

// Rule 6: Chinese body text justification on whole-character measure (>= 15em).
assert.match(remoteCss, /@container ol-prose \(min-width: 15em\)/);
assert.match(remoteCss, /\.help-step:lang\(zh\)/);

// Rules 7 & 8: :lang(zh) autospace + opening bracket trim-start with code/input exemptions.
assert.match(remoteCss, /:where\(\[lang\]:lang\(zh\)\)\s*\{\s*text-autospace:\s*normal;\s*text-spacing-trim:\s*trim-start;/);

// Rule 9: Chinese headings word breaks with BudouX + keep-all + anywhere + balance.
assert.match(remoteCss, /\.ol-heading-words:lang\(zh\)\s*\{\s*word-break:\s*keep-all;\s*overflow-wrap:\s*anywhere;\s*text-wrap:\s*balance;/);
assert.match(remoteJs, /ZH_HEADING_CHUNKS/);
assert.match(remoteJs, /createElement\('wbr'\)/);

// Shared remote input CSS bundles shared motion.css for all desktop hosts.
assert.match(sharedRemoteRs, /include_str!\("(?:\.\.\/){4}shared\/motion\.css"\)/);

// Rule 10: zero line-break: anywhere or word-break: break-all in shipped Remote Input & shared CSS.
function collectCssFiles(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) collectCssFiles(full, out);
    else if (entry.name.endsWith('.css')) out.push(full);
  }
  return out;
}

const shippedCss = [
  path.join(REPO_ROOT, 'shared/motion.css'),
  ...collectCssFiles(path.join(REPO_ROOT, 'shared/assets/remote-input')),
];
for (const file of shippedCss) {
  const css = fs.readFileSync(file, 'utf8');
  assert.doesNotMatch(css, /line-break\s*:\s*anywhere/i, `Forbidden line-break: anywhere in ${file}`);
  assert.doesNotMatch(css, /word-break\s*:\s*break-all/i, `Forbidden word-break: break-all in ${file}`);
}

console.log(`typography-rules-contract.test.mjs passed (${shippedCss.length} shipped CSS files verified)`);
