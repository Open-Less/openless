// Collect notices from the exact target's locked runtime dependency graph.
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { resolveRustDependencies } from '../../../scripts/rust-deps.mjs';

const ALLOC_STDLIB_LICENSE_SHA256 =
  'c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae';

function parseArgs(argv) {
  const positional = [];
  let offline = false;
  for (const arg of argv) {
    if (arg === '--offline') {
      offline = true;
    } else if (arg.startsWith('-')) {
      throw new Error(`Unknown option: ${arg}`);
    } else {
      positional.push(arg);
    }
  }
  const [destination, target] = positional;
  if (!destination || !target || positional.length !== 2) {
    throw new Error('Pass the notice directory and Rust target triple');
  }
  return { destination, target, offline };
}

function collectLicenseFiles(dep) {
  const dir = dirname(dep.manifest_path);
  const files = readdirSync(dir, { withFileTypes: true })
    .filter(
      (entry) =>
        entry.isFile() &&
        /^(licen[cs]e|notice|copyright|copying)([-._].*)?$/i.test(entry.name),
    )
    .map((entry) => join(dir, entry.name));
  if (dep.license_file) {
    const declared = resolve(dir, dep.license_file);
    if (!existsSync(declared)) {
      throw new Error(`Declared license_file missing for ${dep.name} ${dep.version}: ${dep.license_file}`);
    }
    files.push(declared);
  }
  const unique = [...new Set(files.map((file) => resolve(file)))];
  unique.sort((a, b) => relative(dir, a).localeCompare(relative(dir, b), 'en'));
  return unique;
}

const { destination, target, offline } = parseArgs(process.argv.slice(2));
const desktop = fileURLToPath(new URL('..', import.meta.url));
const isLinux = target.includes('linux');
const packageName = isLinux ? 'openless-linux-desktop' : 'openless-desktop';
const manifestPath = join(isLinux ? join(desktop, 'linux') : desktop, 'Cargo.toml');

const resolved = resolveRustDependencies({
  manifestPath,
  packageName,
  target,
  edges: 'normal',
  offline,
});

const packages = [...resolved.packages].sort(
  (a, b) =>
    a.name.localeCompare(b.name, 'en') ||
    a.version.localeCompare(b.version, 'en') ||
    a.source_key.localeCompare(b.source_key, 'en'),
);

const output = resolve(destination);
mkdirSync(output, { recursive: true });
const notices = new Map();
function add(name, text) {
  const content = text.replaceAll('\r\n', '\n').trim();
  if (!content) return;
  if (!notices.has(content)) notices.set(content, []);
  notices.get(content).push(name);
}

const index = ['OpenLess · https://github.com/Open-Less/openless', '', 'Runtime dependencies', ''];
for (const dep of packages) {
  const name = `${dep.name} ${dep.version}`;
  index.push([name, dep.license ?? 'See included notice', dep.repository].filter(Boolean).join(' · '));
  const files = collectLicenseFiles(dep);
  for (const file of files) add(name, readFileSync(file, 'utf8'));
  if (files.length === 0 && dep.name === 'alloc-stdlib' && dep.version === '0.2.4') {
    // This subcrate omits the repository-level LICENSE. Its sibling ships the
    // identical text from dropbox/rust-alloc-no-stdlib@ae42d22078b98549e987d2f03d12df7b984fde47.
    for (const sibling of packages) {
      if (sibling.name !== 'alloc-no-stdlib' || sibling.repository !== dep.repository) continue;
      for (const file of collectLicenseFiles(sibling)) {
        const raw = readFileSync(file);
        if (createHash('sha256').update(raw).digest('hex') === ALLOC_STDLIB_LICENSE_SHA256) {
          add(name, raw.toString('utf8'));
        }
      }
    }
  }
}
for (const asset of ['Lucide', 'OpenH264']) {
  add(asset, readFileSync(join(desktop, '../../crates/desktop-ui/assets/LICENSE-' + asset), 'utf8'));
}
const sections = [index.join('\n')];
for (const [text, labels] of notices) sections.push([...new Set(labels)].join(', ') + '\n\n' + text);
writeFileSync(join(output, 'THIRD-PARTY.txt'), sections.join('\n\n' + '-'.repeat(72) + '\n\n') + '\n');
writeFileSync(join(output, 'LICENSE'), readFileSync(join(desktop, '../../LICENSE')));
