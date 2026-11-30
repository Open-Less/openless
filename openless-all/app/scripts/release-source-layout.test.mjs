import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { load } from 'js-yaml';

const workflows = ['release-tauri.yml', 'release-harmony.yml'].map((name) =>
  load(readFileSync(new URL(`../../../.github/workflows/${name}`, import.meta.url), 'utf8')),
);
const scratch = mkdtempSync(join(tmpdir(), 'openless-release-layout-'));
let bashCount = 0;
let pwshCount = 0;
try {
  for (const workflow of workflows) {
    for (const job of Object.values(workflow.jobs)) {
      for (const step of job.steps ?? []) {
        const run = step.run ?? '';
        // Execute the actual resolver, not a reimplementation, in both source
        // layouts. The both-present case proves new paths take precedence.
        for (const match of run.matchAll(
          /if \[ -f ([^\s]+) \]; then\n\s+(\w+)=\1\n\s*elif \[ -f ([^\s]+) \]; then\n\s+\2=\3\n\s*else\n\s+echo "::error::Missing source input:[^\n]+\n\s+exit 1\n\s*fi/g,
        )) {
          const [block, current, variable, legacy] = match;
          bashCount++;
          for (const mode of ['new', 'old', 'both', 'missing']) {
            const root = join(scratch, `bash-${bashCount}-${mode}`);
            const cwd = join(root, 'app');
            mkdirSync(cwd, { recursive: true });
            for (const [path, layout] of [
              [current, 'new'],
              [legacy, 'old'],
            ]) {
              if (mode !== layout && mode !== 'both') continue;
              const destination = join(cwd, path);
              mkdirSync(dirname(destination), { recursive: true });
              // Revision and operational scripts are both selected as files.
              writeFileSync(destination, layout + '\n');
            }
            const result = spawnSync('bash', ['-eu', '-c', block + `\ncat "$${variable}"`], {
              cwd,
              encoding: 'utf8',
              timeout: 5000,
            });
            assert.ifError(result.error);
            if (mode === 'missing') {
              assert.notEqual(result.status, 0);
              assert.match(result.stderr, /Missing source input/);
            } else {
              assert.equal(result.status, 0, result.stderr);
              assert.equal(result.stdout.trim(), mode === 'old' ? 'old' : 'new');
            }
          }
          // A resolver is useful only if the actual invocation consumes it.
          assert.match(run, new RegExp(`(?:bash|node|swift|python3|cat) "\\$${variable}"`));
        }
        // PowerShell is not available on every contract host. Assert its exact
        // guarded structure and run the corresponding selection on real files;
        // this is not a claim that the PowerShell runtime ran.
        for (const match of run.matchAll(
          /if \(Test-Path -LiteralPath '([^']+)' -PathType Leaf\) \{\n\s+\$(\w+) = '\1'\n\s*\} elseif \(Test-Path -LiteralPath '([^']+)' -PathType Leaf\) \{\n\s+\$\2 = '\3'\n\s*\} else \{\n\s+throw "Missing source input:[^\n]+\n\s*\}/g,
        )) {
          const [, current, variable, legacy] = match;
          pwshCount++;
          assert.ok(run.includes(`& $${variable}`));
          for (const mode of ['new', 'old', 'both', 'missing']) {
            const cwd = join(scratch, `pwsh-${pwshCount}-${mode}`, 'app');
            mkdirSync(cwd, { recursive: true });
            for (const [path, layout] of [
              [current, 'new'],
              [legacy, 'old'],
            ]) {
              if (mode !== layout && mode !== 'both') continue;
              mkdirSync(dirname(join(cwd, path)), { recursive: true });
              writeFileSync(join(cwd, path), layout);
            }
            const resolve = () => {
              for (const path of [current, legacy]) {
                if (existsSync(join(cwd, path))) return readFileSync(join(cwd, path), 'utf8');
              }
              throw new Error('Missing source input');
            };
            if (mode === 'missing') assert.throws(resolve, /Missing source input/);
            else assert.equal(resolve(), mode === 'old' ? 'old' : 'new');
          }
        }
      }
    }
  }
  assert.equal(
    bashCount,
    10,
    'four macOS scripts and six Harmony inputs require source-tree fallback',
  );
  assert.equal(
    pwshCount,
    2,
    'both Windows release scripts require source-tree fallback for historical draft repair',
  );
  const winLayoutStep = workflows[0].jobs.build.steps.find(
    (step) => step.name === 'Resolve Windows source layout',
  );
  assert.ok(winLayoutStep, 'release-tauri.yml must resolve standalone vs legacy Windows layout');
  for (const scenario of [
    {
      name: 'standalone',
      files: ['openless-all/windows/src-tauri/tauri.conf.json'],
      tag: '',
      expect: 'standalone',
    },
    {
      name: 'both',
      files: [
        'openless-all/windows/src-tauri/tauri.conf.json',
        'openless-all/app/src-tauri/tauri.conf.json',
      ],
      tag: 'v2.0.2-tauri',
      expect: 'standalone',
    },
    {
      name: 'legacy-repair',
      files: ['openless-all/app/src-tauri/tauri.conf.json'],
      tag: 'v2.0.2-tauri',
      expect: 'legacy',
    },
    {
      name: 'legacy-without-tag',
      files: ['openless-all/app/src-tauri/tauri.conf.json'],
      tag: '',
      expect: 'fail',
    },
    { name: 'missing', files: [], tag: 'v2.0.2-tauri', expect: 'fail' },
  ]) {
    const cwd = join(scratch, `win-layout-${scenario.name}`);
    mkdirSync(cwd, { recursive: true });
    for (const file of scenario.files) {
      const target = join(cwd, file);
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(target, '{"version":"2.0.2"}\n');
    }
    const out = join(cwd, 'github_output');
    const envFile = join(cwd, 'github_env');
    writeFileSync(out, '');
    writeFileSync(envFile, '');
    const result = spawnSync('bash', ['-c', winLayoutStep.run], {
      cwd,
      encoding: 'utf8',
      env: {
        ...process.env,
        INPUT_RELEASE_TAG: scenario.tag,
        GITHUB_OUTPUT: out,
        GITHUB_ENV: envFile,
      },
      timeout: 5000,
    });
    assert.ifError(result.error);
    if (scenario.expect === 'fail') {
      assert.notEqual(result.status, 0, `${scenario.name} must fail`);
    } else {
      assert.equal(result.status, 0, `${scenario.name}: ${result.stderr}`);
      const outputs = readFileSync(out, 'utf8');
      assert.match(outputs, new RegExp(`^layout=${scenario.expect}$`, 'm'));
      const expectedRoot =
        scenario.expect === 'legacy' ? 'openless-all/app' : 'openless-all/windows';
      assert.match(outputs, new RegExp(`^host_root=${expectedRoot}$`, 'm'));
    }
  }
  const provenanceStep = workflows[0].jobs.build.steps.find(
    (step) => step.name === 'Write Windows artifact provenance',
  );
  assert.ok(provenanceStep, 'release-tauri.yml must write Windows artifact provenance');
  for (const rel of [
    'ime\\src\\text_service.cpp',
    '..\\windows\\ime\\src\\text_service.cpp',
    'windows-ime\\src\\text_service.cpp',
  ]) {
    assert.ok(provenanceStep.run.includes(rel), `provenance must check ${rel}`);
  }
  const verifyRepairStep = workflows[0].jobs.build.steps.find(
    (step) => step.name === 'Verify repair source CI and version',
  );
  assert.ok(verifyRepairStep);
  assert.equal(verifyRepairStep.env.TOOLING_SOURCE_SHA, '${{ github.workflow_sha }}');
  assert.match(verifyRepairStep.run, /kStatusProtocolVersion/);
  assert.match(verifyRepairStep.run, /OPENLESS_IME_FILENAME/);
  assert.match(verifyRepairStep.run, /for ci_id in \$ci_ids; do/);

  // Verify real historical Git tags when present in the local repository object store.
  const repoRoot = fileURLToPath(new URL('../../../', import.meta.url));
  const legacyTsfPath = ['openless-all', 'app', 'windows-ime', 'src', 'text_service.cpp'].join('/');
  const legacyNsisPath = [
    'openless-all',
    'app',
    'src-tauri',
    'nsis',
    'openless-ime-hooks.nsh',
  ].join('/');
  const hasTag = (tag) =>
    spawnSync('git', ['rev-parse', '--verify', '--quiet', `${tag}^{tree}`], {
      cwd: repoRoot,
      encoding: 'utf8',
    }).status === 0;
  const showFile = (ref, path) => {
    const res = spawnSync('git', ['show', `${ref}:${path}`], {
      cwd: repoRoot,
      encoding: 'utf8',
    });
    return res.status === 0 ? res.stdout : null;
  };
  if (hasTag('v2.0.2-tauri')) {
    const tsf202 = showFile('v2.0.2-tauri', legacyTsfPath);
    assert.match(tsf202 ?? '', /kStatusProtocolVersion\s*=\s*0x4F4C0009/);
    const nsis202 = showFile('v2.0.2-tauri', legacyNsisPath);
    assert.match(nsis202 ?? '', /OPENLESS_IME_FILENAME/);
  }
  for (const legacyTag of ['v2.0.0-tauri', 'v2.0.1-tauri']) {
    if (!hasTag(legacyTag)) continue;
    const tsf = showFile(legacyTag, legacyTsfPath);
    assert.doesNotMatch(tsf ?? '', /kStatusProtocolVersion/);
    const nsis = showFile(legacyTag, legacyNsisPath);
    assert.doesNotMatch(nsis ?? '', /OPENLESS_IME_FILENAME/);
  }
  const tauri = readFileSync(
    new URL('../../../.github/workflows/release-tauri.yml', import.meta.url),
    'utf8',
  );
  for (const script of ['windows-ime-install-smoke.ps1', 'windows-symbol-pair.py']) {
    assert.ok(tauri.includes(`$scriptPath = 'openless-all/windows/scripts/${script}'`));
    assert.ok(
      tauri
        .replaceAll('\\', '/')
        .includes(`release-tooling/openless-all/windows/scripts/${script}`),
    );
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
console.log(
  'Release source layout: 10 real Bash resolvers and 2 PowerShell contract fixtures passed',
);
