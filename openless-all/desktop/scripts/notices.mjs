// Collect notices from the exact target's locked runtime dependency graph.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [destination, target] = process.argv.slice(2);
if (!destination || !target) throw new Error('Pass the notice directory and Rust target triple');
const desktop = fileURLToPath(new URL('..', import.meta.url));
const root = target.includes('linux') ? join(desktop, 'linux') : desktop;
const metadata = JSON.parse(execFileSync('cargo', [
  'metadata', '--locked', '--offline', '--format-version', '1', '--filter-platform', target,
], { cwd: root, maxBuffer: 64 * 1024 * 1024 }));
const graph = new Map(metadata.resolve.nodes.map(node => [node.id, node.deps]));
const runtime = new Set([metadata.resolve.root]);
for (const id of runtime) {
  for (const dep of graph.get(id) ?? []) {
    if (dep.dep_kinds.some(item => item.kind === null)) runtime.add(dep.pkg);
  }
}

const output = resolve(destination);
mkdirSync(output, { recursive: true });
const notices = new Map();
function add(name, text) {
  const content = text.replaceAll('\r\n','\n').trim();
  if (!content) return;
  if (!notices.has(content)) notices.set(content, []);
  notices.get(content).push(name);
}
const packages = metadata.packages.filter(dep => runtime.has(dep.id))
  .sort((a, b) => a.name.localeCompare(b.name, 'en') || a.version.localeCompare(b.version, 'en'));
const index = ['OpenLess · https://github.com/Open-Less/openless', '', 'Runtime dependencies', ''];
for (const dep of packages) {
  const name = `${dep.name} ${dep.version}`;
  index.push([name, dep.license ?? 'See included notice', dep.repository].filter(Boolean).join(' · '));
  const dir = dirname(dep.manifest_path);
  const files = readdirSync(dir, {withFileTypes:true}).filter(entry =>
    entry.isFile() && /^(licen[cs]e|notice|copyright|copying)([-._].*)?$/i.test(entry.name)
  ).map(entry => join(dir, entry.name));
  if (dep.license_file) files.push(resolve(dir, dep.license_file));
  for (const file of [...new Set(files)].sort()) add(name, readFileSync(file, 'utf8'));
}
for (const asset of ['Lucide', 'OpenH264']) add(asset, readFileSync(join(desktop, 'ui/assets/LICENSE-' + asset), 'utf8'));
const sections = [index.join('\n')];
for (const [text, labels] of notices) sections.push([...new Set(labels)].join(', ') + '\n\n' + text);
writeFileSync(join(output, 'THIRD-PARTY.txt'), sections.join('\n\n' + '-'.repeat(72) + '\n\n') + '\n');
writeFileSync(join(output, 'LICENSE'), readFileSync(join(desktop, '../../LICENSE')));
