import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';
import {
  latestBetaTag,
  renderUpdatedCask,
  resolveCaskVersionFromDmgs,
  syncHomebrewCask,
} from '../cicd/lib/release/homebrew.mjs';

const beta = 'v2.10.0-Beta.10-tauri';
const stable = 'v2.9.0-tauri';
assert.equal(latestBetaTag([stable, 'v2.11.0-RC.1-tauri', beta, 'v2.10.0-Beta.9-tauri', 'v2.9.0-Beta.11-tauri']), beta);
assert.equal(latestBetaTag([stable]), undefined);
assert.throws(() => syncHomebrewCask({ tag: stable, channel: 'beta', dryRun: true }), /Invalid Homebrew channel/);
assert.throws(() => resolveCaskVersionFromDmgs(beta, ['OpenLess_2.10.0-Beta.10_aarch64.dmg']), /one x64 DMG/);
assert.throws(() => resolveCaskVersionFromDmgs(beta, [
  'OpenLess_2.10.0-Beta.10_aarch64.dmg', 'OpenLess_2.10.0-Beta.9_x64.dmg',
]), /version mismatch/);
assert.throws(() => resolveCaskVersionFromDmgs(stable, [
  'OpenLess_2.9.0-Beta.1_aarch64.dmg', 'OpenLess_2.9.0-Beta.1_x64.dmg',
]), /does not match/);

const digest = value => createHash('sha256').update(value).digest('hex');
const repository = 'example/tap';
for (const [channel, tag, token, branch, conflict] of [
  ['stable', stable, 'openless', 'automation/homebrew-cask', 'openless@beta'],
  ['beta', beta, 'openless@beta', 'automation/homebrew-cask-beta', 'openless'],
]) {
  const path = `Casks/${token}.rb`;
  const original = readFileSync(join(REPO_ROOT, path), 'utf8');
  assert.ok(original.startsWith(`cask "${token}" do`));
  assert.ok(original.includes(`conflicts_with cask: "${conflict}"`));
  assert.ok(original.includes('v#{version.to_s.split("+", 2).first}-tauri/OpenLess_#{version}_#{arch}.dmg'));
  const version = tag.slice(1, -6) + '+build.123';
  const names = ['aarch64', 'x64'].map(arch => `OpenLess_${version}_${arch}.dmg`);
  const expected = renderUpdatedCask(original, { version, armSha256: digest(names[0]), intelSha256: digest(names[1]) });
  const release = {
    tag_name: tag, draft: false, prerelease: channel === 'beta',
    assets: names.map(name => ({ name, state: 'uploaded', digest: 'sha256:' + digest(name) })),
  };
  let current = original;
  let latest = tag;
  let downloaded;
  let pulls = [];
  let refs = [];
  const writes = [];
  const json = data => ({ stdout: JSON.stringify(data) });
  const run = (command, args) => {
    assert.equal(command, 'gh');
    if (args[0] === 'release') {
      assert.deepEqual(args.slice(1, 6), ['download', tag, '--repo', repository, '--dir']);
      downloaded = args[6];
      assert.deepEqual(args.slice(7), names.flatMap(name => ['--pattern', name]));
      for (const name of names) writeFileSync(join(downloaded, name), name);
      return;
    }
    assert.equal(args[0], 'api');
    if (args.includes('--jq')) {
      if (channel === 'beta') {
        assert.ok(args.includes('--paginate'));
        assert.match(args.at(-1), /draft == false and .prerelease == true/);
      } else assert.equal(args[1], 'repos/example/tap/releases/latest');
      return { stdout: latest };
    }
    const route = args[1].slice(`repos/${repository}`.length);
    if (args.includes('--input')) writes.push([route, JSON.parse(readFileSync(args.at(-1)))]);
    if (route.startsWith('/pulls?')) {
      assert.equal(new URLSearchParams(route.split('?')[1]).get('head'), 'example:' + branch);
      return json(pulls);
    }
    switch (route) {
      case '/releases/tags/' + tag: return json(release);
      case '': return json({ default_branch: 'beta' });
      case '/branches/beta': return json({ commit: { sha: 'base', commit: { tree: { sha: 'root' } } } });
      case '/contents/' + path + '?ref=base': return json({ content: Buffer.from(current).toString('base64') });
      case '/git/trees': return json({ sha: 'tree' });
      case '/git/matching-refs/heads/' + branch: return json(refs);
      case '/git/commits/tip': return json({ sha: 'tip', tree: { sha: 'tree' } });
      case '/compare/base...tip?per_page=1': return json({ status: 'ahead' });
      case '/git/commits': return json({ sha: 'tip' });
      case '/git/refs': return json({});
      case '/pulls': return json({ html_url: 'proposal' });
      default: assert.fail('Unexpected API route ' + route);
    }
  };
  const sync = (overrides = {}) => syncHomebrewCask({
    channel, tag: 'latest', repository, createPullRequest: true, run, env: {}, ...overrides,
  });
  assert.ok(sync({ tag: channel === 'beta' ? 'v2.9.0-Beta.1-tauri' : 'v2.8.0-tauri' }).skipped);
  assert.equal(downloaded, undefined);
  release.draft = true;
  assert.throws(() => sync(), /Expected a published/);
  release.draft = false;
  release.assets[0].state = 'starter';
  assert.throws(() => sync(), /one aarch64 DMG/);
  release.assets[0].state = 'uploaded';
  release.assets[1].digest = 'sha256:bad';
  assert.throws(() => sync(), /Digest mismatch/);
  assert.ok(!existsSync(downloaded));
  release.assets[1].digest = 'sha256:' + digest(names[1]);
  assert.ok(sync({ run(command, args) {
    const result = run(command, args);
    if (args[0] === 'release') latest = tag.replace('v2.', 'v3.');
    return result;
  } }).skipped);
  latest = tag;
  assert.deepEqual(writes, []);
  assert.equal(sync().pullRequest, 'proposal');
  assert.ok(!existsSync(downloaded));
  assert.deepEqual(writes.map(([route]) => route), ['/git/trees', '/git/commits', '/git/refs', '/pulls']);
  assert.deepEqual(writes[0][1], { base_tree: 'root', tree: [{ path, mode: '100644', type: 'blob', content: expected }] });
  assert.deepEqual(writes[1][1].parents, ['base']);
  const ref = 'refs/heads/' + branch;
  assert.deepEqual(writes[2][1], { ref, sha: 'tip' });
  assert.equal(writes[3][1].head, branch);
  assert.equal(writes[3][1].base, 'beta');
  const repo = { id: 1 };
  pulls = [{ ...writes[3][1], head: { repo }, base: { repo }, html_url: 'proposal' }];
  refs = [{ ref, object: { sha: 'tip' } }];
  writes.length = 0;
  assert.equal(sync().pullRequest, 'proposal');
  assert.deepEqual(writes.map(([route]) => route), ['/git/trees']);
  pulls = [];
  current = expected;
  writes.length = 0;
  assert.equal(sync().updated, false);
  assert.deepEqual(writes, []);
}
console.log('homebrew-cask.test.mjs passed');
