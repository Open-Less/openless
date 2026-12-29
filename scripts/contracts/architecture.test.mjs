import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  checkCoreBoundary,
  checkDependencyGraph,
  checkRepository,
  checkSourceBoundaries,
} from '../cicd/lib/arch.mjs';

function unit(name, dependencies = [], extra = {}) {
  return {
    id: name,
    name,
    dependencies: dependencies.map(dep =>
      typeof dep === 'string' ? { name: dep, path: '../' + dep } : dep),
    ...extra,
  };
}

const graph = (...packages) => checkDependencyGraph({ packages, workspace_default_members: [] });
assert.throws(() => graph(unit('openless-core', [{ name: 'chrono', rename: 'clock' }])), /Jiff/);
const domain = unit('openless-domain');
const application = unit('openless-application', ['openless-domain']);
graph(domain, application, unit('openless-core', ['openless-application']), unit('openless-desktop', ['openless-core']));

// Inner layers reject infrastructure, including optional and renamed deps.
for (const name of ['tokio', 'reqwest', 'rusqlite', 'keyring', 'gpui', 'tempfile', 'jni', 'ndk-sys']) {
  assert.throws(() => graph(unit('openless-application', [{ name, optional: true }])), /infrastructure/);
}
assert.throws(() => graph(unit('openless-domain', [{ name: 'tokio', rename: 'rt' }])), /infrastructure/);
assert.throws(() => graph(unit('openless-sync-protocol', [{ name: 'reqwest' }])), /infrastructure/);

// Outward, cross-platform, UI, entry-point, cycle, and future-host checks.
const protocol = unit('openless-sync-protocol');
const client = unit('openless-sync-client', ['openless-sync-protocol', 'openless-application']);
graph(domain, application, protocol, client, unit('openless-core', ['openless-sync-client']));
assert.throws(() => graph(unit('openless-sync-protocol', ['openless-domain']), domain), /Outward/);
assert.throws(() => graph(unit('openless-core', ['openless-sync-protocol']), protocol), /Outward/);
assert.throws(() => graph(unit('openless-sync-client', ['openless-core']), unit('openless-core')), /Outward/);
assert.throws(() => graph(unit('openless-capsule', ['openless-desktop-host']), unit('openless-desktop-host')), /Outward/);
assert.throws(() => graph(unit('openless-ios-host', ['openless-macos']), unit('openless-macos')), /Outward/);
assert.throws(() => graph(unit('openless-desktop', ['openless-linux-host']), unit('openless-linux-host')), /Outward/);
assert.throws(() => graph(unit('openless-android-host', ['openless-harmony-host']), unit('openless-harmony-host')), /entry point/);
assert.throws(() => graph(unit('openless-core', [{ name: 'gpui' }])), /UI framework/);
assert.throws(() => graph(unit('x', ['y']), unit('y', ['x'])), /cycle/);
assert.throws(() => graph(unit('openless-ui'), unit('storage', [{ name: 'openless-ui', path: '../openless-ui', kind: 'dev' }])), /UI/);
assert.throws(() => graph(unit('openless-desktop'), unit('storage', ['openless-desktop'])), /entry point/);
assert.throws(() => checkDependencyGraph({
  packages: [unit('openless-harmony-host')], workspace_default_members: ['openless-harmony-host'],
}), /default build/);

const loopback = { name: client.name, rename: 'sync', path: '../sync-client', features: ['test-loopback'] };
graph(protocol, application, domain, client, unit('openless-core', [{ ...loopback, kind: 'dev' }]));
assert.throws(() => graph(client, protocol, application, domain, unit('openless-core', [loopback])), /test-loopback/);
for (const feature of ['sync/test-loopback', 'sync?/test-loopback']) {
  assert.throws(() => graph(protocol, application, domain, client,
    unit('openless-core', [{ ...loopback, features: [] }], { features: { default: [feature] } })), /test-loopback/);
}
assert.throws(() => graph(unit(client.name, [], { features: { default: ['test-loopback'] } })), /test-loopback/);
assert.throws(() => graph(domain, unit('openless-application', [
  { name: domain.name, rename: 'rules', source: 'registry+example' },
])), /workspace implementation/);

for (const file of ['apps/desktop/src/main.rs', 'platforms/android/rust/src/host_graph.rs',
  'platforms/harmony/rust/src/lib.rs', 'platforms/ios-host/src/lib.rs', 'platforms/linux/host/src/backend.rs']) {
  checkCoreBoundary(file, 'PreferencesStore::at_data_dir_with_profile(dir, profile)');
  for (const constructor of ['open', 'open_with_profile_defaults', 'open_with_profile', 'fallback', 'fallback_with_profile']) {
    assert.throws(() => checkCoreBoundary(file, `openless_core::PreferencesStore :: ${constructor}(path, profile)`),
      /data-directory preferences/);
  }
}

// Platform-gated local edges remain allowed; ungated or inverted cfgs fail.
graph(
  unit('openless-desktop', [
    { name: 'openless-macos', path: '../openless-macos', target: 'cfg(target_os = "macos")' },
    { name: 'openless-windows', path: '../openless-windows', target: 'cfg(all(target_os = "windows", target_arch = "x86_64"))' },
  ]),
  unit('openless-macos'),
  unit('openless-windows'),
);
assert.throws(() => graph(unit('openless-desktop', ['openless-macos']), unit('openless-macos')), /target_os/);
assert.throws(() => graph(
  unit('openless-desktop', [{ name: 'openless-macos', path: '../openless-macos', target: 'cfg(not(target_os = "windows"))' }]),
  unit('openless-macos'),
), /target_os/);

// Workspace classification, root containment, and dep.path agreement.
const wsRoot = '/workspace/openless';
const okDomain = unit('openless-domain', [], { manifest_path: wsRoot + '/crates/domain/Cargo.toml' });
const okApp = unit('openless-application', [
  { name: 'openless-domain', path: wsRoot + '/crates/domain', source: null },
], { manifest_path: wsRoot + '/crates/application/Cargo.toml' });
checkDependencyGraph({ workspace_root: wsRoot, workspace_default_members: [], packages: [okDomain, okApp] });
assert.throws(() => checkDependencyGraph({
  workspace_root: wsRoot,
  workspace_default_members: [],
  packages: [unit('new-crate', [], { manifest_path: wsRoot + '/crates/new/Cargo.toml' })],
}), /Unclassified/);
assert.throws(() => checkDependencyGraph({
  workspace_root: wsRoot,
  workspace_default_members: [],
  packages: [unit('openless-domain', [], { manifest_path: wsRoot + '-evil/crates/domain/Cargo.toml' })],
}), /escapes root/);
assert.throws(() => checkDependencyGraph({
  workspace_root: wsRoot,
  workspace_default_members: [],
  packages: [okDomain, unit('openless-application', [
    { name: 'openless-domain', path: wsRoot + '/crates/other', source: null },
  ], { manifest_path: wsRoot + '/crates/application/Cargo.toml' })],
}), /path mismatch/);

// Core and inner-layer source checks (including braced std IO imports).
checkCoreBoundary('crates/core/src/lib.rs', '#[cfg(test)]\n#[path = "../../../platforms/shared/src/lib.rs"]\nmod host_profiles;');
assert.throws(() => checkCoreBoundary('crates/core/src/lib.rs', '/* #[cfg(test)] */ #[path = "../../../platforms/shared/src/lib.rs"] mod host_profiles;'), /owning module/);
for (const source of [
  '#[path = "../storage.rs"] mod storage;',
  '#[cfg_attr(test, path = "../storage.rs")] mod storage;',
  '#[path = r#"../storage.rs"#] mod storage;',
  'include!("other_tests.rs");',
]) {
  assert.throws(() => checkCoreBoundary('crates/core/src/api/sync.rs', source), /owning module/);
}
for (const layer of ['domain', 'application', 'sync-protocol']) {
  checkCoreBoundary('crates/' + layer + '/src/foo.rs', 'use std::net::IpAddr;\n// std::fs::read(p)');
  for (const bad of [
    'std::fs::read(path)',
    'use std::{collections::HashMap, fs};',
    'use ::std::net::{IpAddr, TcpStream};',
    'use std::net::*;',
    'use std::env::var;',
  ]) {
    assert.throws(() => checkCoreBoundary('crates/' + layer + '/src/foo.rs', bad), /host port/);
  }
}

for (const key of ['sync.refresh', 'cloudSync.syncNow', 'webDav.refresh']) {
  assert.throws(() => checkSourceBoundaries('crates/desktop-ui/src/settings.rs', `label("${key}")`), /manual refresh/);
}

// Only the Core unit-test fixture may compile another package’s source.
const tmpRepo = mkdtempSync(join(tmpdir(), 'openless-arch-test-'));
try {
  mkdirSync(join(tmpRepo, 'crates/desktop-ui/src'), { recursive: true });
  mkdirSync(join(tmpRepo, 'crates/adapters-desktop/src'), { recursive: true });
  mkdirSync(join(tmpRepo, 'apps/desktop/src/selection'), { recursive: true });
  mkdirSync(join(tmpRepo, 'platforms/shared/src'), { recursive: true });
  writeFileSync(join(tmpRepo, 'apps/desktop/src/selection/windows.rs'), '');
  writeFileSync(join(tmpRepo, 'platforms/shared/src/lib.rs'), '');
  mkdirSync(join(tmpRepo, 'platforms/macos/host/src'), { recursive: true });
  const lock = 'name = "cpal"\nname = "gpui"\nname = "alsa-sys"\nname = "axum"\n';
  writeFileSync(join(tmpRepo, 'Cargo.lock'), lock + 'name = "axum"\n');
  assert.throws(() => checkRepository(['Cargo.lock'], { repoRoot: tmpRepo }), /one locked version of axum/);
  writeFileSync(join(tmpRepo, 'Cargo.lock'), lock);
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

  checkSourceBoundaries('crates/desktop-ui/src/locale.rs', 'include!(concat!(env!("OUT_DIR"), "/messages.rs"));', opts);
  checkSourceBoundaries('apps/desktop/src/main.rs', '#[cfg_attr(windows, path = "selection/windows.rs")] mod selection;', opts);
  assert.throws(
    () => checkSourceBoundaries('platforms/windows/host/tests/old.rs', '#[path = "../src/host_document/old.rs"] mod old;', opts),
    /Missing Rust module/,
  );
  checkSourceBoundaries('crates/core/src/lib.rs', '#[cfg(test)]\n#[path = "../../../platforms/shared/src/lib.rs"] mod host_profiles;', opts);
  for (const target of ['macos/host/src/ok.rs', 'windows/host/src/core_adapters.rs', 'shared/src/lib.rs']) {
    assert.throws(
      () => checkSourceBoundaries('apps/desktop/src/main.rs', `#[cfg_attr(windows, path = "../../../platforms/${target}")] mod leaked;`, opts),
      /Cross-crate/,
    );
  }
  checkSourceBoundaries('crates/desktop-ui/src/window_manager/macos.rs', 'unsafe extern "C" { fn f(); }', opts);
  checkSourceBoundaries('platforms/macos/src/permissions.rs', '// never invoke tccutil', opts);

  assert.throws(() => checkSourceBoundaries('apps/desktop/src/main.rs', '#[path = "../../../../outside.rs"] mod x;', opts), /escapes repository/);
  assert.throws(() => checkSourceBoundaries('apps/desktop/src/main.rs', '#[path = "../../../vendor/cpal/src/lib.rs"] mod x;', opts), /excluded tree/);
  assert.throws(() => checkSourceBoundaries('apps/desktop/src/main.rs', '#[path = r#"../../../platforms/linux/host/src/ok.rs"#] mod x;', opts), /Cross-crate/);
  assert.throws(() => checkSourceBoundaries('crates/adapters-desktop/src/lib.rs', '#[path = "../../../platforms/macos/host/src/ok.rs"] mod x;', opts), /Cross-crate/);
  assert.throws(() => checkSourceBoundaries('crates/desktop-ui/src/locale.rs', 'include!(concat!(env!("OUT_DIR"), "/../../escape.rs"));', opts), /OUT_DIR/);
  assert.throws(() => checkSourceBoundaries('crates/desktop-ui/src/shell.rs', 'use std::{fs, io};', opts), /host ports/);
  assert.throws(() => checkSourceBoundaries('crates/desktop-ui/src/shell.rs', 'unsafe impl Send for Foo {}', opts), /platform adapters/);
  assert.throws(() => checkSourceBoundaries('platforms/macos/src/permissions.rs', 'let _ = Command::new("tccutil");', opts), /Permission queries/);

  assert.throws(
    () => checkSourceBoundaries('crates/desktop-ui/src/a.rs', '#[path = "../../../platforms/windows/host/src/a.rs"] mod a;', opts),
    /Cross-crate/,
  );
  assert.throws(
    () => checkSourceBoundaries('apps/desktop/src/main.rs', '#[path = "../../../platforms/shared/live_settings.rs"] mod settings;', opts),
    /Cross-crate/,
  );
  assert.throws(
    () => checkSourceBoundaries('crates/desktop-ui/src/window_manager/windows/extra.rs', 'unsafe fn f() {}', opts),
    /platform adapters/,
  );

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
