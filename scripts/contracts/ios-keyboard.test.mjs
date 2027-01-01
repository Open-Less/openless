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

const keyboardSource = path => readFileSync(join(REPO_ROOT, 'apps/ios/Keyboard', path), 'utf8')
  .replace(/\/\/[^\n]*|\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\])*"/g, ' ');

// The coordinator's simulated audio port cannot observe UIKit memory warnings.
function method(source, name) {
  const signature = new RegExp(String.raw`^([ \t]*)(?:override |private )?func ${name}\([^)]*\)\s*\{([\s\S]*?)^\1\}`, 'm');
  const match = signature.exec(source);
  assert.ok(match, `Missing keyboard method ${name}`);
  return match[2];
}
const controller = keyboardSource('KeyboardViewController.swift');
for (const event of ['viewWillDisappear', 'didReceiveMemoryWarning']) {
  assert.match(method(controller, event), /^\s*webViewCapture\.teardown\(\)\s*$/m, event);
}
const capture = keyboardSource('Voice/WebViewAudioCapture.swift');
assert.match(method(capture, 'teardown'), /teardownInternal\(abortWriter:\s*true\)/);
const cleanup = method(capture, 'teardownInternal');
assert.match(cleanup, /\.setMicrophoneCaptureState\(\.none\)/);
assert.match(cleanup, /\.removeFromSuperview\(\)/);
assert.match(cleanup, /^\s*webView\s*=\s*nil\s*$/m);
