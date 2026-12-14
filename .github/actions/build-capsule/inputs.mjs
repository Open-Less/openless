import { execFileSync } from 'node:child_process';
import { isAbsolute, join, relative, resolve } from 'node:path';

// Path dependencies can acquire additional path dependencies without a lockfile
// version change. Hash their tracked source trees as well as the package names.
const platform = process.env.PLATFORM;
const base = `openless-all/${platform}`;
const queue = [resolve(base, 'native-capsule')];
const sources = new Set();
for (const directory of queue) {
  const tree = relative(process.cwd(), directory);
  if (isAbsolute(tree) || tree.split(/[\\/]/).includes('..')) throw new Error(`Capsule dependency outside repository: ${tree}`);
  if (sources.has(tree)) continue;
  sources.add(tree);
  const manifest = join(directory, 'Cargo.toml');
  const graph = JSON.parse(execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1', '--manifest-path', manifest], { encoding: 'utf8' }));
  const pkg = graph.packages.find(entry => resolve(entry.manifest_path) === manifest);
  if (!pkg) throw new Error(`Missing package metadata for ${manifest}`);
  for (const dependency of pkg.dependencies) {
    if (dependency.path) queue.push(resolve(dependency.path));
  }
  const workspace = relative(process.cwd(), graph.workspace_root);
  for (const file of ['Cargo.toml', 'Cargo.lock', '.cargo']) sources.add(join(workspace, file));
}
const paths = [...sources, `${base}/.cargo`, '.cargo', '.gitattributes',
  '.github/actions/build-capsule', '.github/actions/setup-rust', 'openless-all/macos/scripts/bundle-native-capsule.sh',
  'openless-all/macos/scripts/rustc-macos-proc-macro-wrapper.sh'];
process.stdout.write(execFileSync('git', ['ls-files', '-s', '-z', '--', ...paths.map(path => path.replaceAll('\\', '/'))]));
