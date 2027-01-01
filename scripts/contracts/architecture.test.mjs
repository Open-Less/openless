import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkDependencyGraph } from '../cicd/lib/dependencies.mjs';
import { checkRepository } from '../cicd/lib/arch.mjs';

const registry = 'registry+https://github.com/rust-lang/crates.io-index';
function unit(name, dependencies = [], extra = {}) {
  return {
    id: name,
    name,
    source: null,
    dependencies: dependencies.map(dep => {
      if (typeof dep === 'string') return { name: dep, path: '../' + dep, source: null };
      return { source: dep.path ? null : registry, ...dep };
    }),
    ...extra,
  };
}

const graph = (...packages) => checkDependencyGraph({ packages, workspace_default_members: [] });
const domain = unit('openless-domain');
const application = unit('openless-application', ['openless-domain']);
const protocol = unit('openless-sync-protocol');
const client = unit('openless-sync-client', ['openless-sync-protocol', 'openless-application']);
const core = unit('openless-core');
const storage = unit('openless-adapters-storage');
const mobileSync = unit('openless-mobile-sync', ['openless-core']);
graph(domain, application, unit(core.name, [application.name]), unit('openless-desktop', [core.name]));
graph(domain, application, protocol, client, unit(core.name, [client.name]));
graph(core, mobileSync, unit('openless-android-host', [mobileSync.name]), unit('openless-harmony-host', [mobileSync.name]));

// Cargo expands aliases, workspace inheritance, platform and dependency kinds without fetching crates.
const fixture = mkdtempSync(join(tmpdir(), 'openless-cargo-graph-'));
try {
  const dir = join(fixture, 'crates/domain');
  mkdirSync(join(dir, 'src'), { recursive: true });
  writeFileSync(join(dir, 'src/lib.rs'), '');
  writeFileSync(join(fixture, 'Cargo.toml'), `[workspace]
resolver = "3"
members = ["crates/domain"]
[workspace.dependencies]
database = { package = "diesel", version = "2" }
`);
  const metadata = manifest => {
    writeFileSync(join(dir, 'Cargo.toml'), `[package]
name = "openless-domain"
version = "0.1.0"
edition = "2021"
${manifest}
`);
    return JSON.parse(execFileSync('cargo', [
      'metadata', '--format-version', '1', '--locked', '--offline', '--no-deps',
      '--manifest-path', join(fixture, 'Cargo.toml'),
    ], { encoding: 'utf8' }));
  };
  const portable = metadata('[dependencies]\ncodec = { package = "serde", version = "1" }');
  checkDependencyGraph(portable);
  assert.throws(() => checkDependencyGraph(portable, { requireResolved: true }), /resolved/i);
  for (const [manifest, forbidden] of [
    [`[target.'cfg(windows)'.dependencies]
database = { workspace = true, optional = true }`, /diesel/],
    ['[dependencies]\nasync-fs = "2"', /async-fs/],
    ['[build-dependencies]\nview = { package = "iced", version = "0.13" }', /iced/],
    ['[dev-dependencies]\niced = "0.13"', /iced/],
  ]) {
    const workspace = metadata(manifest);
    assert.throws(() => checkDependencyGraph(workspace), forbidden);
  }

  // A crate can put its library outside its directory without declaring a dependency.
  writeFileSync(join(fixture, 'other.rs'), '');
  const escaped = metadata('[lib]\npath = "../../other.rs"');
  assert.throws(() => checkDependencyGraph(escaped), /target.*outside/i);
  mkdirSync(join(fixture, 'foreign'));
  writeFileSync(join(fixture, 'foreign/lib.rs'), '');
  symlinkSync(join(fixture, 'foreign'), join(dir, 'foreign'), process.platform === 'win32' ? 'junction' : 'dir');
  const symlinked = metadata('[lib]\npath = "foreign/lib.rs"');
  assert.throws(() => checkDependencyGraph(symlinked), /target.*outside/i);
} finally {
  rmSync(fixture, { recursive: true, force: true });
}

for (const layer of [domain.name, application.name, protocol.name]) {
  graph(unit(layer, [{ name: 'serde', rename: 'serialization' }]));
  for (const name of ['tokio', 'reqwest', 'rusqlite', 'keyring', 'tempfile', 'jni', 'ndk-sys', 'new-adapter']) {
    assert.throws(() => graph(unit(layer, [{ name, optional: true, rename: 'utility' }])), /infrastructure/);
  }
  assert.throws(() => graph(unit(layer, [{ name: 'serde', source: 'git+file:///tmp/serde' }])), /registry|source/);
}
for (const [from, to] of [
  [protocol, domain], [core, protocol], [client, core], [unit('openless-capsule'), unit('openless-desktop-host')],
  [unit('openless-ios-host'), unit('openless-macos')], [unit('openless-desktop'), unit('openless-linux-host')],
  [unit('openless-ios-host'), mobileSync], [mobileSync, storage],
]) {
  assert.throws(() => graph(unit(from.name, [to.name]), unit(to.name)), /Outward/);
}
for (const kind of [null, 'dev', 'build']) {
  const local = name => ({ name, path: '../' + name, kind, rename: 'impl' });
  assert.throws(() => graph(unit(domain.name, [local(storage.name)]), storage), /Outward/);
  assert.throws(() => graph(unit('openless-android-host', [local('openless-harmony-host')]),
    unit('openless-harmony-host')), /entry point/);
  assert.throws(() => graph(unit('openless-ui'), unit(storage.name, [local('openless-ui')])), /UI/);
  assert.throws(() => graph(unit('openless-desktop'), unit(storage.name, [local('openless-desktop')])), /entry point/);
  const fixtureGraph = () => graph(unit(core.name, [local(storage.name)]), storage);
  if (kind === 'dev') fixtureGraph();
  else assert.throws(fixtureGraph, /Outward/);
  const buildGraph = () => graph(unit('openless-desktop', [local('openless-build-support')]), unit('openless-build-support'));
  if (kind === 'build') buildGraph();
  else assert.throws(buildGraph, /Outward/);
}
graph(unit(core.name, [{ name: 'openless-host-profiles', path: '../profiles', kind: 'dev' }]),
  unit('openless-host-profiles', [core.name]));
assert.throws(() => graph(unit(domain.name, [application.name]), application), /cycle/);
assert.throws(() => checkDependencyGraph({
  packages: [unit('openless-harmony-host')], workspace_default_members: ['openless-harmony-host'],
}), /default build/);

const loopback = { name: client.name, rename: 'sync', path: '../sync-client', features: ['test-loopback'] };
graph(protocol, application, domain, client, unit(core.name, [{ ...loopback, kind: 'dev' }]));
assert.throws(() => graph(client, protocol, application, domain, unit(core.name, [loopback])), /test-loopback/);
for (const feature of ['sync/test-loopback', 'sync?/test-loopback']) {
  assert.throws(() => graph(protocol, application, domain, client,
    unit(core.name, [{ ...loopback, features: [] }], { features: { default: [feature] } })), /test-loopback/);
}
assert.throws(() => graph(unit(client.name, [], { features: { default: ['test-loopback'] } })), /test-loopback/);
for (const name of [core.name, application.name]) {
  assert.throws(() => graph(unit(name, [], { features: { 'test-filesystem': [] } })), /test-filesystem/);
  assert.throws(() => graph(unit(name, [{ name: 'serde', features: ['test-filesystem'] }])), /test-filesystem/);
}
assert.throws(() => graph(domain, unit(application.name, [{ name: domain.name, rename: 'rules' }])), /workspace implementation/);
assert.throws(() => graph(unit(core.name, [{ name: 'openless_domain' }])), /workspace implementation/);
assert.throws(() => graph(unit(domain.name, [{ name: 'serde', rename: 'openless_core' }])), /alias/);
assert.throws(() => graph(unit(core.name, [{ name: 'host' }])), /depends on host/);
assert.throws(() => graph(unit(core.name, [{ name: 'chrono', rename: 'clock' }])), /Jiff/);
for (const name of ['openless-core', 'openless-linux-host']) {
  assert.throws(() => graph(unit(name, [], { features: { 'legacy-preferences-write': [] } })), /legacy preferences/);
}
for (const name of ['csv', 'encoding_rs', 'zip']) {
  assert.throws(() => graph(unit('openless-ui', [{ name, rename: 'parser' }])), /import parser/);
}
for (const name of ['csv', 'encoding_rs']) {
  assert.throws(() => graph(unit(core.name, [{ name }])), /opted-in hosts/);
  graph(unit(core.name, [{ name, optional: true }]));
}

graph(unit('openless-desktop', [{ name: core.name, rename: 'backend', path: '../core' }]), core);
assert.throws(() => graph(unit('openless-desktop', [{
  name: storage.name, path: '../storage', features: ['test-support'],
}]), storage), /test-support/);
assert.throws(() => graph(unit(core.name, [{ name: 'csv', optional: true, rename: 'parser' }], {
  features: { default: ['files'], files: ['dep:parser'] },
})), /opted-in hosts/);

function platformGraph(target, os = 'macos') {
  const name = 'openless-' + os;
  graph(unit('openless-desktop', [{ name, path: '../' + name, target }]), unit(name));
}
for (const target of [
  'cfg(target_os = "macos")', 'aarch64-apple-darwin', 'cfg(not(not(target_os = "macos")))',
  'cfg(all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64"), not(debug_assertions)))',
  'cfg(any(all(target_os = "macos", unix), all(target_os = "macos", feature = "f")))',
  'cfg(all(any(target_os = "macos", windows), not(windows)))',
]) platformGraph(target);
platformGraph('cfg(windows)', 'windows');
platformGraph('cfg(all(target_os = "windows", target_arch = "x86_64"))', 'windows');
for (const target of [
  null, 'cfg(not(target_os = "windows"))', 'cfg(unix)', 'cfg(target_vendor = "apple")',
  'cfg(any(target_os = "macos", target_os = "haiku"))', 'cfg(any(target_os = "macos", debug_assertions))',
  'cfg(all(unix, any(target_os = "macos", target_arch = "aarch64")))', 'cfg(not(target_os = "macos"))',
]) assert.throws(() => platformGraph(target), /target_os/);

for (const name of ['reqwest', 'diesel', 'async-fs', 'keyring', 'objc2', 'new-adapter']) {
  assert.throws(() => graph(unit('openless-ui', [{ name, optional: true, rename: 'utility' }])), /UI/);
}
graph(unit('openless-ui', [{ name: 'gpui' }, { name: 'tokio', features: ['sync', 'time'] }]));
assert.throws(() => graph(unit('openless-ui', [{ name: 'tokio', features: ['full'] }])), /UI/);
assert.throws(() => graph(unit('openless-ui', [{ name: 'tokio', rename: 'rt' }],
  { features: { default: ['rt?/net'] } })), /UI/);
const x11 = { name: 'x11rb', req: '^0.13', target: 'cfg(target_os = "linux")', features: ['randr', 'shape'] };
graph(unit('openless-ui', [x11]));
assert.throws(() => graph(unit('openless-ui', [{ ...x11, target: 'cfg(unix)' }])), /target_os/);
assert.throws(() => graph(unit('openless-ui', [{ ...x11, req: '^0.14' }])), /x11rb 0\.13/);
assert.throws(() => graph(unit('openless-ui', [{ ...x11, optional: true }])), /direct x11rb/);
assert.throws(() => graph(unit('openless-ui', [{ ...x11, features: ['shape'] }])), /Missing direct UI feature.*randr/);
assert.throws(() => graph(unit('openless-ui', [{ ...x11, features: ['randr'] }])), /Missing direct UI feature.*shape/);
assert.throws(() => graph(unit('openless-ui', [{ ...x11, features: [...x11.features, 'xinput'] }])), /Unreviewed UI feature.*xinput/);
assert.throws(() => graph(unit('openless-ui', [{ ...x11, features: ['shape'] }],
  { features: { default: ['x11rb/randr'] } })), /Missing direct UI feature.*randr/);
assert.throws(() => graph(unit('openless-ui', [{ name: 'windows' }])), /target_os/);
assert.throws(() => graph(unit('openless-ui', [{ name: 'windows', target: 'cfg(windows)',
  features: ['Win32_Networking_WinSock'] }])), /UI feature/);
assert.throws(() => graph(unit('openless-ui', [{ name: 'tray-icon', target: 'cfg(unix)' }])), /target_os/);
graph(unit('openless-ui', [{ name: 'tray-icon', target: 'cfg(any(target_os = "macos", windows))' }]));

for (const name of ['wry', 'tauri', 'webkit2gtk', 'webview2-com', 'egui', 'eframe', 'candle', 'whisper_rs', 'cudarc']) {
  assert.throws(() => graph(unit('openless-desktop', [{ name, rename: 'utility' }])), /forbidden/i);
}
assert.throws(() => graph(unit(core.name, [{ name: 'gpui' }])), /UI framework/);

for (const name of ['windows-sys', 'winreg', 'objc2', 'jni', 'new-host-library']) {
  for (const kind of [null, 'build']) {
    assert.throws(() => graph(unit(core.name, [{ name, kind, target: 'cfg(windows)', rename: 'alias' }])),
      /unreviewed.*openless-core/i);
  }
}
graph(unit(core.name, [{ name: 'reqwest' }, { name: 'rusqlite' }, { name: 'static_assertions', kind: 'dev' }]));

const wsRoot = join(tmpdir(), 'workspace', 'openless');
const okDomain = unit(domain.name, [], { manifest_path: join(wsRoot, 'crates/domain/Cargo.toml') });
const okApp = unit(application.name, [
  { name: domain.name, path: join(wsRoot, 'crates/domain') },
], { manifest_path: join(wsRoot, 'crates/application/Cargo.toml') });
const workspaceGraph = (...packages) => checkDependencyGraph({
  workspace_root: wsRoot, workspace_default_members: [], packages,
});
workspaceGraph(okDomain, okApp);
assert.throws(() => workspaceGraph(unit('new-crate', [], { manifest_path: join(wsRoot, 'new/Cargo.toml') })), /Unclassified/);
assert.throws(() => workspaceGraph({ ...okDomain, manifest_path: join(wsRoot + '-evil', 'Cargo.toml') }), /escapes root/);
assert.throws(() => workspaceGraph({ ...okDomain, manifest_path: join(wsRoot, 'crates/other/Cargo.toml') }), /path mismatch/);
assert.throws(() => workspaceGraph(okDomain, { ...okApp, dependencies: [
  { name: domain.name, path: join(wsRoot, 'crates/other'), source: null },
] }), /path mismatch/);

const mounted = unit('openless-desktop', [], {
  manifest_path: join(wsRoot, 'apps/desktop/Cargo.toml'),
  targets: [{ src_path: join(wsRoot, 'apps/desktop/linux/main.rs') }],
});
assert.throws(() => workspaceGraph(mounted), /outside owning package/);
assert.throws(() => graph(unit(core.name, [{ name: 'openless-adapters-storage', source: null }])), /workspace implementation/);
assert.throws(() => graph(unit(core.name, [{ name: 'unclassified', source: null }])), /source/);
assert.throws(() => graph(unit(core.name, ['unknown'])), /Unmanaged/);

// A registry package can have two versions. Follow the selected IDs and dependency kinds, never the display alias.
function resolvedGraph(root, middle, target, kind = null) {
  const node = (id, dep, edgeKind) => ({
    id, deps: dep ? [{ name: 'renamed', pkg: dep, dep_kinds: [{ kind: edgeKind, target: null }] }] : [],
  });
  const packages = [
    unit(root, [{ name: middle, kind }]),
    unit(middle, [], { id: 'v1', source: registry }),
    unit(middle, [], { id: 'v2', source: registry }),
    unit(target, [], { id: 'hidden', source: registry }),
  ];
  return {
    packages, workspace_members: [root], workspace_default_members: [],
    resolve: { nodes: [node(root, 'v1', kind), node('v1', 'hidden', 'build'), node('v2'), node('hidden')] },
  };
}
for (const root of [core.name, 'openless-linux-host', 'openless-desktop-host']) {
  for (const kind of [null, 'build', 'dev']) {
    const bad = resolvedGraph(root, 'regex', 'iced', kind);
    assert.throws(() => checkDependencyGraph(bad), /regex.*iced/);
    bad.resolve.nodes[0].deps[0].pkg = 'v2';
    checkDependencyGraph(bad);
  }
  for (const name of ['gpui', 'tauri-runtime', 'webkit2gtk-sys', 'egui', 'eframe', 'candle-core']) {
    assert.throws(() => checkDependencyGraph(resolvedGraph(root, 'regex', name)), new RegExp(name));
  }
  checkDependencyGraph(resolvedGraph(root, 'regex', 'gethostname'));
  checkDependencyGraph(resolvedGraph(root, 'regex', 'iced-x86'));
}
assert.throws(() => checkDependencyGraph(resolvedGraph(domain.name, 'serde', 'tokio')), /serde.*tokio/);
const redirected = resolvedGraph(domain.name, 'serde', 'codec');
redirected.packages[1].source = 'git+file:///tmp/serde';
assert.throws(() => checkDependencyGraph(redirected), /source/);
const incomplete = resolvedGraph(core.name, 'regex', 'iced');
incomplete.resolve.nodes.pop();
assert.throws(() => checkDependencyGraph(incomplete), /missing|incomplete/i);
const patch = resolvedGraph(core.name, 'regex', 'serde');
patch.packages[3].source = null;
patch.packages[3].manifest_path = join(wsRoot, 'crates/other/Cargo.toml');
assert.throws(() => checkDependencyGraph(patch), /Unmanaged|Unclassified/);

const filtered = resolvedGraph(core.name, 'regex', 'codec');
filtered.packages[0].features = { attachments: ['dep:regex'] };
filtered.resolve.nodes[0].features = [];
assert.throws(() => checkDependencyGraph(filtered), /all-features/);
filtered.resolve.nodes[0].features.push('attachments');
checkDependencyGraph(filtered);
filtered.resolve.nodes[0].deps.length = 0;
assert.throws(() => checkDependencyGraph(filtered), /incomplete|missing/i);

const replacement = resolvedGraph(core.name, 'regex', 'openless-desktop-host');
assert.throws(() => checkDependencyGraph(replacement), /workspace implementation/);
const host = resolvedGraph(core.name, 'regex', 'host');
assert.throws(() => checkDependencyGraph(host), /host/);
const indirectDev = resolvedGraph(core.name, 'regex', 'iced');
indirectDev.resolve.nodes[1].deps[0].dep_kinds = [{ kind: 'dev' }];
checkDependencyGraph(indirectDev);
indirectDev.resolve.nodes[1].deps[0].dep_kinds.push({ kind: null, target: 'cfg(windows)' });
assert.throws(() => checkDependencyGraph(indirectDev), /iced/);

const tmpRepo = mkdtempSync(join(tmpdir(), 'openless-arch-test-'));
try {
  mkdirSync(join(tmpRepo, 'crates/desktop-ui/src'), { recursive: true });
  mkdirSync(join(tmpRepo, 'crates/adapters-desktop/src'), { recursive: true });
  mkdirSync(join(tmpRepo, 'apps/desktop/src'), { recursive: true });
  mkdirSync(join(tmpRepo, 'platforms/macos/host/src'), { recursive: true });
  const entry = name => '[[package]]\nname = "' + name + '"\nversion = "1.0.0"\n';
  const lock = ['cpal', 'gpui', 'alsa-sys', 'axum'].map(entry).join('');
  writeFileSync(join(tmpRepo, 'Cargo.toml'), '[workspace]\n');
  writeFileSync(join(tmpRepo, 'Cargo.lock'), lock + entry('axum').replace('1.0.0', '2.0.0'));
  assert.throws(() => checkRepository(['Cargo.lock'], { repoRoot: tmpRepo }), /one locked version of axum/);
  writeFileSync(join(tmpRepo, 'Cargo.lock'), lock);
  writeFileSync(join(tmpRepo, 'Cargo.toml'), '[workspace.dependencies]\nweb = { package = "wry", version = "1" }\n');
  assert.throws(() => checkRepository(['Cargo.lock'], { repoRoot: tmpRepo }), /Forbidden workspace dependency: wry/);
  writeFileSync(join(tmpRepo, 'Cargo.toml'), '[workspace]\n# wry = "1"\n');
  writeFileSync(join(tmpRepo, 'platforms/macos/host/src/ok.rs'), '');
  const pkgRoots = [
    { name: 'openless-core', dir: 'crates/core' },
    { name: 'openless-host-profiles', dir: 'platforms/shared' },
    { name: 'openless-desktop-host', dir: 'crates/adapters-desktop' },
    { name: 'openless-desktop', dir: 'apps/desktop' },
    { name: 'openless-macos', dir: 'platforms/macos' },
    { name: 'openless-windows', dir: 'platforms/windows' },
    { name: 'openless-ui', dir: 'crates/desktop-ui' },
  ].sort((a, b) => b.dir.length - a.dir.length);
  const opts = { repoRoot: tmpRepo, packageRoots: pkgRoots };

  const outsideDir = mkdtempSync(join(tmpdir(), 'openless-outside-'));
  try {
    writeFileSync(join(outsideDir, 'evil.rs'), '');
    const dirLink = process.platform === 'win32' ? 'junction' : 'dir';
    symlinkSync(outsideDir, join(tmpRepo, 'apps/desktop/src/outside'), dirLink);
    assert.throws(() => checkRepository(['Cargo.lock', 'apps/desktop/src/outside'], opts), /Symlink escapes/);
    symlinkSync(join(tmpRepo, 'crates/adapters-desktop/src'), join(tmpRepo, 'crates/desktop-ui/src/host'), dirLink);
    assert.throws(() => checkRepository(['Cargo.lock', 'crates/desktop-ui/src/host'], opts), /crosses package/);
    if (process.platform !== 'win32') {
      symlinkSync(join(tmpRepo, 'platforms/macos/host/src/ok.rs'), join(tmpRepo, 'apps/desktop/src/foreign.rs'));
      assert.throws(() => checkRepository(['Cargo.lock', 'apps/desktop/src/foreign.rs'], opts), /crosses package/);
    }
  } finally {
    rmSync(outsideDir, { recursive: true, force: true });
  }
} finally {
  rmSync(tmpRepo, { recursive: true, force: true });
}

console.log('architecture.test.mjs passed');
