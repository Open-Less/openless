import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import yaml from 'js-yaml';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const project = yaml.load(readFileSync(join(REPO_ROOT, 'apps/ios/project.yml'), 'utf8'));
const { OpenLess: host, OpenLessKeyboard: keyboard } = project.targets;
const packages = target => target.dependencies.flatMap(dep => dep.package ?? []);
assert.ok(packages(host).includes('LocalSpeech'));
assert.ok(packages(host).includes('OpenLessShared'));
assert.ok(packages(keyboard).includes('OpenLessShared'));
assert.ok(!packages(keyboard).includes('LocalSpeech'), 'Local inference belongs to the host process');
assert.doesNotMatch(keyboard.settings.base.OTHER_LDFLAGS, /-lOpenLessCore\b/);
for (const source of keyboard.sources) {
  const path = typeof source === 'string' ? source : source.path;
  assert.doesNotMatch(path, /^(?:App|Packages\/LocalSpeech)(?:\/|$)/, path);
}
