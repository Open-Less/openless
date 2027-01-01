import { existsSync, realpathSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { targetsOnly } from './impact.mjs';

// Ownership and dependency direction are reviewed together. Unlisted kinds have no local edges.
const workspace = new Map([
  // Build support and independent foundations
  ['openless-build-support', { dir: 'crates/build-support' }],
  ['cpal', { dir: 'vendor/cpal' }],
  ['micyou-infer', { dir: 'crates/micyou-infer' }],
  ['micyou-dsp', { dir: 'crates/micyou-dsp', normal: ['micyou-infer'] }],
  ['openless-remote-tls', { dir: 'crates/remote-tls' }],
  ['openless-linux-native', { dir: 'platforms/linux/native', os: 'linux' }],
  ['openless-asr-supervisor', { dir: 'crates/asr-supervisor' }],

  // Portable policy, protocol and application ports
  ['openless-domain', {
    dir: 'crates/domain', independent: true,
    external: ['regex', 'serde', 'unicode-normalization'],
  }],
  ['openless-application', {
    dir: 'crates/application', independent: true, normal: ['openless-domain'],
    external: ['serde', 'serde_json', 'url', 'uuid'],
  }],
  ['openless-sync-protocol', {
    dir: 'crates/sync-protocol', independent: true,
    external: [
      'argon2', 'base64', 'chacha20poly1305', 'ed25519-dalek', 'flate2', 'getrandom', 'hkdf',
      'ml-dsa', 'serde', 'serde_json', 'sha2', 'thiserror', 'x-wing', 'zeroize',
    ],
  }],
  ['openless-sync-client', {
    dir: 'crates/sync-client', normal: ['openless-application', 'openless-domain', 'openless-sync-protocol'],
    external: ['base64', 'reqwest', 'roxmltree', 'serde', 'serde_json', 'thiserror', 'tokio', 'zeroize'],
    testExternal: ['tempfile'],
  }],
  ['openless-adapters-storage', {
    dir: 'crates/adapters-storage', normal: ['openless-domain', 'openless-application'],
  }],
  ['openless-core', {
    dir: 'crates/core',
    normal: ['openless-domain', 'openless-application', 'openless-sync-client', 'micyou-dsp'],
    dev: ['openless-adapters-storage', 'openless-host-profiles', 'openless-sync-client'],
    // Core owns storage and provider orchestration. Native APIs belong to the host.
    external: [
      'anyhow', 'argon2', 'base64', 'bzip2', 'chacha20poly1305', 'csv', 'encoding_rs', 'ferrous-opencc',
      'futures-util', 'getrandom', 'hex', 'hmac', 'image', 'jiff', 'jsonwebtoken', 'log', 'lopdf', 'md-5',
      'num-bigint', 'num-rational', 'num-traits', 'once_cell', 'parking_lot', 'regex', 'reqwest', 'rhai',
      'roxmltree', 'rusqlite', 'semver', 'serde', 'serde_json', 'sha1', 'sha2', 'tar', 'thiserror',
      'tokio', 'tokio-tungstenite', 'unicode-normalization', 'url', 'uuid', 'zeroize', 'zip',
    ],
    testExternal: ['rand', 'rsa', 'static_assertions'],
  }],

  // Host services and shared state
  ['openless-host-profiles', { dir: 'platforms/shared', normal: ['openless-core'], external: ['serde_json'] }],
  ['openless-mobile-sync', {
    dir: 'platforms/mobile-sync', normal: ['openless-core'], dev: ['openless-adapters-storage'],
    external: ['serde_json'], testExternal: ['tempfile', 'tokio'],
  }],
  ['openless-capsule', { dir: 'crates/capsule-core', normal: ['openless-core'], external: ['parking_lot'] }],
  ['openless-ask-host', { dir: 'crates/ask-host', normal: ['openless-core'] }],
  ['openless-desktop-audio', {
    dir: 'crates/desktop-audio', normal: ['cpal', 'openless-domain', 'openless-application', 'openless-linux-native'],
  }],
  ['openless-desktop-host', {
    dir: 'crates/adapters-desktop', normal: ['openless-capsule', 'openless-core', 'openless-remote-tls'],
    dev: ['openless-adapters-storage', 'openless-ask-host', 'openless-host-profiles'],
  }],
  ['openless-sherpa-engine', {
    dir: 'crates/sherpa-engine', normal: ['openless-asr-supervisor', 'openless-core', 'openless-domain', 'openless-application'],
  }],
  ['openless-ui', {
    dir: 'crates/desktop-ui', normal: ['openless-core', 'openless-capsule', 'openless-domain', 'openless-application'],
    dev: ['openless-adapters-storage'],
  }],

  // Native adapters
  ['openless-macos', { dir: 'platforms/macos', os: 'macos', normal: ['openless-core', 'openless-domain', 'openless-application'] }],
  ['openless-windows', { dir: 'platforms/windows', os: 'windows', normal: ['openless-core', 'openless-domain', 'openless-application'] }],
  ['openless-linux-host', {
    dir: 'platforms/linux/host',
    normal: [
      'cpal', 'openless-adapters-storage', 'openless-core', 'openless-desktop-audio',
      'openless-desktop-host', 'openless-host-profiles', 'openless-linux-native', 'openless-sherpa-engine',
    ],
    build: ['openless-build-support'], dev: ['openless-asr-supervisor'],
  }],

  // Composition roots
  ['openless-linux-runtime', {
    dir: 'platforms/linux/runtime', entry: true,
    normal: [
      'openless-application', 'openless-ask-host', 'openless-asr-supervisor',
      'openless-core', 'openless-desktop-host', 'openless-linux-host', 'openless-sherpa-engine',
    ],
    dev: ['openless-adapters-storage'],
  }],
  ['openless-ios-host', {
    dir: 'platforms/ios-host', entry: true,
    normal: ['openless-adapters-storage', 'openless-core', 'openless-host-profiles'],
  }],
  ['openless-android-host', {
    dir: 'platforms/android/rust', entry: true, paused: true,
    normal: ['openless-adapters-storage', 'openless-core', 'openless-host-profiles', 'openless-mobile-sync'],
  }],
  ['openless-harmony-host', {
    dir: 'platforms/harmony/rust', entry: true, paused: true,
    normal: ['openless-adapters-storage', 'openless-core', 'openless-host-profiles', 'openless-mobile-sync'],
  }],
  ['openless-desktop', {
    dir: 'apps/desktop', entry: true,
    normal: [
      'cpal', 'openless-adapters-storage', 'openless-asr-supervisor', 'openless-core', 'openless-desktop-audio',
      'openless-desktop-host', 'openless-host-profiles', 'openless-macos', 'openless-remote-tls',
      'openless-sherpa-engine', 'openless-ui', 'openless-windows',
    ],
    build: ['openless-build-support'], dev: ['openless-asr-supervisor'],
  }],
  ['openless-linux-desktop', {
    dir: 'apps/desktop/linux', entry: true,
    normal: [
      'openless-core', 'openless-desktop-audio', 'openless-desktop-host',
      'openless-linux-host', 'openless-linux-runtime', 'openless-ui',
    ],
  }],
]);

// These registry replacements are the only local packages outside workspace.members.
const patches = new Map([
  ['gpui', 'vendor/gpui'], ['foundry-local-sdk', 'vendor/foundry-local-sdk'],
  ['sherpa-onnx-sys', 'vendor/sherpa-onnx-sys'], ['xattr', 'crates/xattr-compat'],
]);
const cratesIo = 'registry+https://github.com/rust-lang/crates.io-index';
const forbidden = ['wry', 'tauri', 'webkit2gtk', 'webview2-com', 'egui', 'eframe', 'candle', 'whisper-rs', 'cudarc'];
const frameworks = [
  'gpui', 'iced-core', 'iced-widget', 'iced-runtime', 'dioxus', 'slint', 'i-slint', 'gtk', 'gtk4', 'yew',
  'druid', 'relm4', 'tray-icon', 'fltk', 'winit', 'tao', 'leptos', 'raw-window-handle', 'accesskit',
];
const infrastructure = [
  'tokio', 'async-std', 'async-fs', 'smol', 'jni', 'ndk', 'android-activity', 'reqwest', 'hyper', 'axum',
  'ureq', 'rustls', 'native-tls', 'openssl', 'rusqlite', 'diesel', 'sqlx', 'sled', 'redb', 'tempfile', 'cpal',
  'windows', 'winreg', 'objc2', 'core-foundation', 'security-framework', 'keyring', 'dbus', 'zbus', 'nix',
];

function packageKey(name) {
  return name.toLowerCase().replaceAll('_', '-');
}

function reservedName(name) {
  const key = packageKey(name);
  return workspace.has(key) || key.startsWith('openless-');
}

function belongsTo(name, families) {
  const key = packageKey(name);
  return families.some(family => key === family || key.startsWith(family + '-'));
}

export function checkWorkspaceDependencies(names) {
  for (const name of names) {
    if (belongsTo(name, forbidden)) throw new Error('Forbidden workspace dependency: ' + name);
  }
}

function checkBackend(owner, name, path) {
  if (owner === 'openless-core' && packageKey(name) === 'host') throw new Error('Core depends on host: ' + path);
  if (belongsTo(name, forbidden)) throw new Error('Forbidden dependency: ' + path);
  // iced-x86 is a disassembler, unrelated to the iced UI framework.
  if (owner !== 'openless-ui' && (packageKey(name) === 'iced' || belongsTo(name, frameworks))) {
    throw new Error('Backend depends on UI framework: ' + path);
  }
}

function canonical(path) {
  return existsSync(path) ? realpathSync(path) : resolve(path);
}

function contains(root, path) {
  const rel = relative(root, path);
  return rel !== '..' && !rel.startsWith('..' + sep) && !isAbsolute(rel);
}

function localPackages(metadata, members) {
  const local = new Map();
  const root = metadata.workspace_root && canonical(metadata.workspace_root);
  for (const pkg of metadata.packages) {
    const member = members.has(pkg.id);
    if (!member && pkg.source != null) {
      if (pkg.source !== cratesIo) throw new Error('Unreviewed resolved dependency source: ' + pkg.name);
      if (reservedName(pkg.name)) {
        throw new Error('Use the workspace implementation for ' + pkg.name);
      }
      continue;
    }
    const dir = member ? workspace.get(pkg.name)?.dir : patches.get(pkg.name);
    if (!dir) throw new Error('Unclassified local package: ' + pkg.name);
    if (pkg.source != null || local.has(pkg.name)) throw new Error('Replaced or duplicate local package: ' + pkg.name);
    local.set(pkg.name, pkg);
    if (!root) continue;
    const manifest = canonical(pkg.manifest_path);
    if (!contains(root, manifest)) throw new Error('Workspace package escapes root: ' + manifest);
    if (manifest !== join(root, dir, 'Cargo.toml')) throw new Error('Package path mismatch: ' + manifest);
    for (const target of pkg.targets ?? []) {
      const src = canonical(target.src_path);
      if (!contains(dirname(manifest), src) || [...workspace.values()].some(other =>
        other.dir.startsWith(dir + '/') && contains(join(root, other.dir), src))) {
        throw new Error('Cargo target outside owning package: ' + pkg.name + ' -> ' + src);
      }
    }
  }
  return local;
}

// Cargo reports dependency features both on the edge and via [features] forwarding, under the alias.
function requestedFeatures(dep, forwarded) {
  const key = dep.rename ?? dep.name;
  const features = new Set(dep.features);
  for (const option of forwarded) {
    const [alias, feature] = option.split('/');
    if (feature && (alias === key || alias === key + '?')) features.add(feature);
  }
  return features;
}

function enabledByDefault(pkg, dep) {
  const key = dep.rename ?? dep.name;
  const enabled = new Set(['default']);
  for (const feature of enabled) {
    if (feature === key || feature === 'dep:' + key || feature.startsWith(key + '/')) return true;
    for (const child of pkg.features?.[feature] ?? []) enabled.add(child);
  }
  return false;
}

const testFeatures = new Map([
  ['openless-sync-client', 'test-loopback'],
  ['openless-adapters-storage', 'test-support'],
  ['openless-asr-supervisor', 'host-tests'],
]);

const uiExternal = {
  normal: [
    'accesskit', 'anyhow', 'async-channel', 'base64', 'flate2', 'futures-util', 'gpui', 'gpui-component',
    'image', 'jiff', 'log', 'mp4', 'openh264', 'raw-window-handle', 'resvg', 'serde', 'serde_json',
    'sys-locale', 'tempfile', 'tokio', 'unicode-normalization', 'unicode-segmentation', 'uuid', 'tray-icon',
    'accesskit_unix', 'x11rb', 'accesskit_macos', 'accesskit_windows', 'windows',
  ],
  dev: ['roxmltree'],
  build: ['cc', 'serde_json', 'unicode-normalization'],
};
const uiTargets = new Map([
  ['accesskit_macos', ['macos']], ['accesskit_unix', ['linux']], ['x11rb', ['linux']],
  ['accesskit_windows', ['windows']], ['windows', ['windows']], ['tray-icon', ['macos', 'windows']],
]);
const uiFeatures = new Map([
  ['x11rb', ['randr', 'shape']],
  ['tokio', ['sync', 'time', 'rt', 'rt-multi-thread', 'macros']],
  ['windows', [
    'Win32_Foundation', 'Win32_Graphics_Gdi', 'Win32_Graphics_Dwm', 'Win32_UI_WindowsAndMessaging',
    'Win32_UI_Input_KeyboardAndMouse', 'Win32_UI_HiDpi', 'Win32_UI_Shell',
  ]],
]);

function checkUi(dep, features, edge) {
  if (['csv', 'encoding_rs', 'zip'].includes(dep.name)) throw new Error('Keep the vocabulary import parser in Core: ' + edge);
  if (!uiExternal[dep.kind ?? 'normal'].includes(dep.name)) throw new Error('Unreviewed UI dependency: ' + edge);
  const os = uiTargets.get(dep.name);
  if (os && !targetsOnly(dep.target, ...os)) throw new Error('UI dependency missing target_os = ' + os + ': ' + edge);
  const allowed = uiFeatures.get(dep.name);
  if (dep.name === 'x11rb') {
    if (dep.req !== '^0.13' || dep.optional) throw new Error('Expected direct x11rb 0.13 dependency: ' + edge);
    for (const feature of allowed) {
      if (!dep.features?.includes(feature)) throw new Error('Missing direct UI feature: ' + edge + '/' + feature);
    }
  }
  for (const feature of features) {
    if (allowed && !allowed.includes(feature)) throw new Error('Unreviewed UI feature: ' + edge + '/' + feature);
  }
}

function checkLocal(dep, edge, local, policy) {
  const target = local.get(dep.name);
  if (!target || !workspace.has(dep.name) || dep.source != null) throw new Error('Unmanaged local dependency: ' + edge);
  if (target.manifest_path && (resolve(dep.path) !== dirname(resolve(target.manifest_path)) ||
      canonical(dep.path) !== dirname(canonical(target.manifest_path)))) {
    throw new Error('Local dependency path mismatch: ' + edge);
  }
  const kind = dep.kind ?? 'normal';
  const targetPolicy = workspace.get(dep.name);
  if (!policy[kind]?.includes(dep.name)) {
    if (targetPolicy.entry) throw new Error('Dependency on application entry point: ' + edge);
    if (dep.name === 'openless-ui') throw new Error('Host dependency on UI: ' + edge);
    throw new Error('Outward ' + kind + ' dependency: ' + edge);
  }
  if (targetPolicy.os && !targetsOnly(dep.target, targetPolicy.os)) {
    throw new Error('Cross-platform dependency missing target_os = ' + targetPolicy.os + ': ' + edge);
  }
}

function checkDeclarations(pkg, local, defaults) {
  const policy = workspace.get(pkg.name);
  if (policy.paused && defaults.has(pkg.id)) throw new Error('Future host in default build: ' + pkg.name);
  const forwarded = Object.values(pkg.features ?? {}).flat();
  const noFallback = ['openless-core', 'openless-application'].includes(pkg.name);
  if (['openless-core', 'openless-linux-host'].includes(pkg.name) &&
      (Object.hasOwn(pkg.features ?? {}, 'legacy-preferences-write') ||
       forwarded.some(name => name.split('/').at(-1) === 'legacy-preferences-write'))) {
    throw new Error('Retired legacy preferences writer in ' + pkg.name);
  }
  if (noFallback && (Object.hasOwn(pkg.features ?? {}, 'test-filesystem') || forwarded.includes('test-filesystem'))) {
    throw new Error('Removed test-filesystem feature in ' + pkg.name);
  }
  const testFeature = testFeatures.get(pkg.name);
  if (testFeature && forwarded.includes(testFeature)) {
    throw new Error('Do not include ' + testFeature + ' in another feature of ' + pkg.name);
  }
  for (const dep of pkg.dependencies) {
    const edge = pkg.name + ' -> ' + dep.name;
    if (dep.rename && workspace.has(packageKey(dep.rename)) && packageKey(dep.rename) !== packageKey(dep.name)) {
      throw new Error('Dependency alias shadows a workspace package: ' + edge + ' as ' + dep.rename);
    }
    const features = requestedFeatures(dep, forwarded);
    if (noFallback && (features.has('test-filesystem') || [dep.name, dep.rename].includes('test-filesystem'))) {
      throw new Error('Removed test-filesystem dependency: ' + edge);
    }
    const reserved = testFeatures.get(dep.name);
    if (reserved && dep.kind !== 'dev' && features.has(reserved)) {
      throw new Error('Reserve ' + reserved + ' for dev dependencies: ' + edge);
    }
    if (dep.path) {
      checkLocal(dep, edge, local, policy);
      continue;
    }
    if (reservedName(dep.name)) throw new Error('Use the workspace implementation for ' + edge);
    if (dep.source !== cratesIo) throw new Error('Unreviewed dependency source: ' + edge);
    if (dep.name === 'chrono') throw new Error('Use Jiff and the stored timestamp contract: ' + edge);
    checkBackend(pkg.name, dep.name, edge);
    if (policy.external && !policy.external.includes(dep.name) &&
        !(dep.kind === 'dev' && policy.testExternal?.includes(dep.name))) {
      throw new Error((policy.independent ? 'Inner layer depends on infrastructure: ' : 'Unreviewed dependency: ') + edge);
    }
    if (pkg.name === 'openless-ui') checkUi(dep, features, edge);
    if (pkg.name === 'openless-core' && dep.kind !== 'dev' && ['csv', 'encoding_rs'].includes(dep.name) &&
        (!dep.optional || enabledByDefault(pkg, dep))) {
      throw new Error('Enable vocabulary file parsing only on opted-in hosts: ' + edge);
    }
  }
}

function checkCycles(local) {
  const visited = new Set();
  const visiting = new Set();
  function visit(pkg) {
    if (visited.has(pkg)) return;
    if (visiting.has(pkg)) throw new Error('Dependency cycle: ' + [...visiting, pkg].map(p => p.name).join(' -> '));
    visiting.add(pkg);
    for (const dep of pkg.dependencies) {
      if (dep.kind !== 'dev' && dep.path && local.has(dep.name)) visit(local.get(dep.name));
    }
    visiting.delete(pkg);
    visited.add(pkg);
  }
  for (const pkg of local.values()) visit(pkg);
}

// Refuse a target-filtered or feature-filtered graph. Cargo's display name can be the
// library name (e.g. md5 for md-5), so compare the underlying package, kind and target.
function checkCoverage(root, node, packages) {
  if (!node) throw new Error('Missing resolved workspace package: ' + root.name);
  for (const feature of Object.keys(root.features ?? {})) {
    if (!node.features?.includes(feature)) throw new Error('Expected --all-features for ' + root.name + '/' + feature);
  }
  const key = (name, dep) => JSON.stringify([name, dep.kind ?? 'normal', dep.target ?? null]);
  const declared = root.dependencies.map(dep => key(dep.name, dep)).sort();
  const resolved = node.deps.flatMap(dep => dep.dep_kinds.map(kind => key(packages.get(dep.pkg)?.name, kind))).sort();
  if (declared.length !== resolved.length || declared.some((dep, index) => resolved[index] !== dep)) {
    throw new Error('Incomplete resolved graph for ' + root.name + '. Include all targets and features.');
  }
}

// Only the root's own tests activate its dev edges. Cargo includes build and target-specific
// edges in resolve.nodes[].deps, with package IDs that distinguish aliases, versions and patches.
function checkResolved(metadata, members) {
  const packages = new Map(metadata.packages.map(pkg => [pkg.id, pkg]));
  const nodes = new Map(metadata.resolve.nodes.map(node => [node.id, node]));
  for (const id of members) {
    const root = packages.get(id);
    if (!root) throw new Error('Missing workspace member: ' + id);
    checkCoverage(root, nodes.get(id), packages);
    const policy = workspace.get(root.name);
    const seen = new Set();
    function visit(id, path) {
      if (seen.has(id)) return;
      seen.add(id);
      const node = nodes.get(id);
      if (!node || !packages.has(id)) throw new Error('Missing resolved package: ' + id);
      const name = packages.get(id).name;
      const chain = [...path, name];
      checkBackend(root.name, name, chain.join(' -> '));
      if (policy.independent && belongsTo(name, infrastructure)) {
        throw new Error('Inner layer depends on infrastructure: ' + chain.join(' -> '));
      }
      for (const dep of node.deps) {
        if (id !== root.id && dep.dep_kinds.every(kind => kind.kind === 'dev')) continue;
        if (!members.has(id) && members.has(dep.pkg)) {
          throw new Error('Non-workspace dependency imports workspace package: ' + chain.join(' -> ') + ' -> ' + dep.pkg);
        }
        // The desktop roots may reach rendering frameworks only through the UI package.
        if (packages.get(dep.pkg)?.name !== 'openless-ui') visit(dep.pkg, chain);
      }
    }
    visit(id, []);
  }
}

export function checkDependencyGraph(metadata, { requireResolved = false } = {}) {
  const members = new Set(metadata.workspace_members ?? metadata.packages.map(pkg => pkg.id));
  const defaults = new Set(metadata.workspace_default_members);
  const local = localPackages(metadata, members);
  checkCycles(local);
  for (const pkg of local.values()) {
    if (members.has(pkg.id)) checkDeclarations(pkg, local, defaults);
  }
  if (metadata.resolve) checkResolved(metadata, members);
  else if (requireResolved) throw new Error('Expected resolved cargo metadata --all-features');
}
