import assert from 'node:assert/strict';
import { checkCoreBoundary, checkDependencyGraph } from '../cicd/lib/arch.mjs';

function unit(name, dependencies = []) {
  return { id: name, name, dependencies: dependencies.map(dep =>
    typeof dep === 'string' ? { name: dep, path: '../' + dep } : dep) };
}

const graph = (...packages) => checkDependencyGraph({ packages, workspace_default_members: [] });
const domain = unit('openless-domain');
const application = unit('openless-application', ['openless-domain']);
graph(domain, application, unit('openless-desktop', ['openless-application']));
assert.throws(() => graph(unit('openless-domain', [{ name: 'tokio', optional: true }])), /infrastructure/);
for (const name of ['tokio', 'reqwest', 'rusqlite', 'keyring', 'gpui']) {
  assert.throws(() => graph(unit('openless-application', [{ name, optional: true }])), /infrastructure/);
}
const protocol = unit('openless-sync-protocol');
const client = unit('openless-sync-client', ['openless-sync-protocol', 'openless-application']);
graph(domain, application, protocol, client, unit('openless-core', ['openless-sync-client']));
assert.throws(() => graph(unit('openless-sync-protocol', ['openless-domain']), domain), /Outward/);
assert.throws(() => graph(unit('openless-sync-protocol', [{ name: 'reqwest' }])), /infrastructure/);
assert.throws(() => graph(unit('openless-core', ['openless-sync-protocol']), protocol), /Outward/);
assert.throws(() => graph(unit('openless-sync-client', ['openless-core']), unit('openless-core')), /Outward/);
assert.throws(() => graph(unit('x', ['y']), unit('y', ['x'])), /cycle/);
assert.throws(() => graph(unit('openless-ui'), unit('storage', ['openless-ui'])), /UI/);
assert.throws(() => graph(unit('openless-desktop'), unit('storage', ['openless-desktop'])), /entry point/);
assert.throws(() => checkDependencyGraph({
  packages: [unit('openless-harmony-host')], workspace_default_members: ['openless-harmony-host'],
}), /default build/);

checkCoreBoundary('crates/core/src/lib.rs', '#[cfg(test)]\n#[path = "../../../platforms/shared/src/lib.rs"]\nmod host_profiles;');
for (const source of ['#[path = "../storage.rs"] mod storage;', 'include!("other_tests.rs");']) {
  assert.throws(() => checkCoreBoundary('crates/core/src/api/sync.rs', source), /owning module/);
}
for (const path of ['domain', 'application']) {
  assert.throws(() => checkCoreBoundary('crates/' + path + '/src/foo.rs', 'std::fs::read(path)'), /host port/);
}
