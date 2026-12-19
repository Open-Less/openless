#!/usr/bin/env node

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';

const CLAIM_CLASSES = Object.freeze([
  'restates_code_or_types',
  'mechanically_enforceable',
  'irreducible_judgment_call',
]);

function trackedMarkdown() {
  return execFileSync('git', ['ls-files'], { cwd: REPO_ROOT, encoding: 'utf8' })
    .trim()
    .split(/\r?\n/)
    .filter((path) => path.endsWith('.md') || path.endsWith('.mdc'))
    .filter((path) => !/(^|\/)node_modules\//.test(path))
    .filter((path) => !/(^|\/)(vendor|dist)\//.test(path))
    .filter((path) => existsSync(join(REPO_ROOT, path)));
}

function classify(path) {
  if (path === 'AGENTS.md') {
    return {
      audience: 'agent',
      claims: ['mechanically_enforceable', 'irreducible_judgment_call'],
      disposition: 'keep only concise judgment calls',
      summary: 'Local workflow safety and non-code project constraints',
    };
  }
  if (path === '.github/pull_request_template.md') {
    return {
      audience: 'contributor',
      claims: ['irreducible_judgment_call'],
      disposition: 'keep',
      summary: 'Human review prompts',
    };
  }
  if (/^openless-all\/app\/crates\/openless-core\/src\/(builtin_styles|prompts)\//.test(path)) {
    return {
      audience: 'runtime_payload',
      claims: [],
      disposition: 'keep as runtime input',
      summary: 'Prompt or style payload consumed by code',
    };
  }
  if (path.endsWith('material-placement-system.md')) {
    return {
      audience: 'runtime_payload',
      claims: [],
      disposition: 'keep as runtime input',
      summary: 'Material placement prompt consumed by code',
    };
  }
  if (/ATTRIBUTION|NOTICE|UPSTREAM|MATERIALS|vocab-presets\.SOURCES/.test(path)) {
    return {
      audience: 'provenance',
      claims: ['irreducible_judgment_call'],
      disposition: 'keep',
      summary: 'License, attribution, or upstream provenance',
    };
  }
  if (/tests\/fixtures\//.test(path)) {
    return {
      audience: 'test_fixture',
      claims: ['mechanically_enforceable'],
      disposition: 'keep as test input',
      summary: 'Manual or automated acceptance fixture',
    };
  }
  if (/^(README|README\.zh|USAGE|USAGE\.zh)\.md$/.test(path) || /\/README(?:\.zh)?\.md$/.test(path)) {
    return {
      audience: 'user_or_contributor',
      claims: ['irreducible_judgment_call'],
      disposition: 'keep concise product guidance',
      summary: 'User or contributor workflow documentation',
    };
  }
  if (/^docs\/(architecture|design\/|development\/|linux\/|native-realtime)/.test(path)) {
    return {
      audience: 'architecture_or_development',
      claims: ['restates_code_or_types', 'mechanically_enforceable', 'irreducible_judgment_call'],
      disposition: 'shrink to rationale and pointers',
      summary: 'Architecture, build, protocol, or operator claims',
    };
  }
  if (/NATIVE_CAPTURE_ADMISSION|PORTING\.md$/.test(path)) {
    return {
      audience: 'architecture_or_development',
      claims: ['restates_code_or_types', 'mechanically_enforceable', 'irreducible_judgment_call'],
      disposition: 'shrink to device and operator boundaries',
      summary: 'Android host contracts and unported device boundaries',
    };
  }
  if (/KEYBOARD\.md$/.test(path)) {
    return {
      audience: 'architecture_or_development',
      claims: ['mechanically_enforceable', 'irreducible_judgment_call'],
      disposition: 'keep rationale and provenance only',
      summary: 'iOS keyboard provenance and non-code constraints',
    };
  }
  if (/^docs\//.test(path)) {
    return {
      audience: 'user_or_contributor',
      claims: ['irreducible_judgment_call'],
      disposition: 'keep concise guidance',
      summary: 'User-facing guide or documentation index',
    };
  }
  return {
    audience: 'unclassified',
    claims: [],
    disposition: 'classify before adding',
    summary: 'No classification rule matched',
  };
}

function inventory() {
  const paths = trackedMarkdown();
  const localAgents = join(REPO_ROOT, 'AGENTS.md');
  if (existsSync(localAgents) && !paths.includes('AGENTS.md')) paths.push('AGENTS.md');
  const repoRules = execFileSync(
    'find',
    [REPO_ROOT, '-path', `${REPO_ROOT}/.git`, '-prune', '-o', '-type', 'f', '(', '-name', 'SKILL.md', '-o', '-name', '.cursorrules', '-o', '-name', '*.mdc', ')', '-print'],
    { cwd: REPO_ROOT, encoding: 'utf8' },
  )
    .trim()
    .split(/\r?\n/)
    .filter(Boolean)
    .map((path) => relative(REPO_ROOT, path).replaceAll('\\', '/'))
    .filter((path) => path !== 'AGENTS.md' && !/(^|\/)node_modules\//.test(path));

  const files = paths.sort().map((path) => {
    const full = join(REPO_ROOT, path);
    const text = readFileSync(full, 'utf8');
    return {
      path,
      bytes: Buffer.byteLength(text),
      lines: text.split(/\r?\n/).length,
      ...classify(path),
    };
  });
  return { files, repoRules };
}

const result = inventory();
const unknown = result.files.filter((file) => file.audience === 'unclassified');
assert.deepEqual(unknown, [], `Unclassified agent-facing text files: ${unknown.map((file) => file.path).join(', ')}`);
for (const file of result.files) {
  for (const claim of file.claims) assert.ok(CLAIM_CLASSES.includes(claim), `${file.path}: unknown claim class ${claim}`);
}

if (process.argv.includes('--check')) {
  assert.deepEqual(result.repoRules, [], `Unexpected repo-local agent rule files: ${result.repoRules.join(', ')}`);
  const agents = result.files.find((file) => file.path === 'AGENTS.md');
  if (agents) {
    assert.ok(agents.bytes <= 2200, `AGENTS.md must contain only concise irreducible guidance, found ${agents.bytes} bytes`);
    const text = readFileSync(join(REPO_ROOT, 'AGENTS.md'), 'utf8');
    for (const stale of ['Subsystem Entry Points', 'MAX_SCRIPT_BYTES', 'Single-source polish strategy contract', 'CI desktop/mobile split']) {
      assert.equal(text.includes(stale), false, `AGENTS.md still restates executable rule: ${stale}`);
    }
  }
}

if (process.argv.includes('--json')) {
  process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
} else {
  const totalBytes = result.files.reduce((sum, file) => sum + file.bytes, 0);
  process.stdout.write('bytes lines audience claims disposition path\n');
  for (const file of result.files) {
    process.stdout.write(`${file.bytes} ${file.lines} ${file.audience} ${file.claims.join(',') || '-'} ${file.disposition} ${file.path}\n`);
  }
  process.stdout.write(`TOTAL ${result.files.length} files ${totalBytes} bytes\n`);
  process.stdout.write(`REPO_LOCAL_RULES ${result.repoRules.length}\n`);
}
