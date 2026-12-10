import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import process from 'node:process';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';
import {
  CLOUD_ONLY_AGENTS_MARKER,
  assertLocalBuildAllowed,
  evaluateLocalBuildPolicy,
} from '../../../scripts/cicd/lib/local-build-guard.mjs';

// 1. Tracked Git index must never contain internal AI/agent docs, private keys, or test/build residue.
const FORBIDDEN_TRACKED_PATTERNS = [
  { pattern: /^(?:AGENTS|CLAUDE)\.md$/, label: 'root agent instruction file' },
  { pattern: /^\.(?:pi|cursor|codex|qoder|reasonix|mimosa)\//, label: 'local agent/tool state dir' },
  { pattern: /^SESSION_(?:NOTES\.md|TRANSCRIPT\.jsonl)$/, label: 'local session transcript' },
  { pattern: /^issue-.*-plan\.md$/, label: 'local issue plan' },
  {
    pattern:
      /^\.github\/(?:COOPER_.*\.md|BUILD_TEST_REPORT\.md|MULTI_SCALE_AUDIT\.md|P1_TEST_REPORT\.md|TEST_VERIFICATION\.md|WATCHDOG_RISK_ANALYSIS\.md|(?:audit|finding)-reports\/|issues\/EPIC-.*\.md)$/,
    label: 'internal audit/tracking doc under .github',
  },
  {
    pattern:
      /^docs\/(?:plans|reviews|local-builds|github-tracking|superpowers|windows-lifecycle-tracking|windows-ui-tracking)\//,
    label: 'local-only internal doc directory',
  },
  { pattern: /^docs\/(?:audit|logic-review)-.*\.md$/, label: 'internal audit markdown' },
  {
    pattern: /^docs\/development\/dev-package-changes\.md$/,
    label: 'local dev package delivery log (keep under gitignored docs/local-builds/)',
  },
  { pattern: /\.key(?:\.pub)?$/, label: 'signing key file' },
  { pattern: /^\.local-secrets\//, label: 'local secrets directory' },
  { pattern: /^config\.local\.json$/, label: 'local config override' },
  { pattern: /\.(?:dmg|ipa|apk|hap|hsp|xcarchive)$/, label: 'packaged binary artifact' },
  {
    pattern: /^openless-all\/app\/crates\/openless-core\/data\//,
    label: 'core test runtime data residue',
  },
];

if (existsSync(join(REPO_ROOT, '.git'))) {
  const ls = spawnSync('git', ['ls-files', '-z'], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  });
  assert.equal(ls.status, 0, `git ls-files failed: ${ls.stderr}`);
  const trackedFiles = ls.stdout.split('\0').filter(Boolean);
  assert.ok(trackedFiles.length > 0, 'expected tracked repository files');

  const violations = [];
  for (const file of trackedFiles) {
    if (!existsSync(join(REPO_ROOT, file))) continue;
    for (const rule of FORBIDDEN_TRACKED_PATTERNS) {
      if (rule.pattern.test(file)) {
        violations.push(`${file} (${rule.label})`);
      }
    }
  }
  assert.deepEqual(
    violations,
    [],
    `Forbidden internal agent files, secrets, or artifacts are tracked in Git:\n  - ${violations.join('\n  - ')}`,
  );
}

// 2. .gitignore must retain mandatory ignore entries for internal AI docs and secrets.
const gitignoreLines = new Set(
  readFileSync(join(REPO_ROOT, '.gitignore'), 'utf8')
    .replace(/\r\n/g, '\n')
    .split('\n')
    .map((line) => line.trim()),
);
for (const requiredRule of [
  '/AGENTS.md',
  '/CLAUDE.md',
  '/.codex',
  '.cursor',
  'docs/plans/',
  '/docs/reviews/',
  '/docs/local-builds/',
  '*.key',
  '*.key.pub',
  '.local-secrets/',
]) {
  assert.ok(
    gitignoreLines.has(requiredRule),
    `.gitignore must retain mandatory rule "${requiredRule}"`,
  );
}

// 3. Local delivery log must stay out of public docs/; when present locally, validate SHA256/commit parity.
assert.equal(
  existsSync(join(REPO_ROOT, 'docs/development/dev-package-changes.md')),
  false,
  'docs/development/dev-package-changes.md must not reside in tracked docs/ (keep under gitignored docs/local-builds/)',
);
const localDevChangesPath = join(REPO_ROOT, 'docs/local-builds/dev-package-changes.md');
if (existsSync(localDevChangesPath)) {
  const devChanges = readFileSync(localDevChangesPath, 'utf8').replace(/\r\n/g, '\n');
  const shaMatches = [...devChanges.matchAll(/SHA256[：:\s]+`([^`]+)`/g)];
  assert.ok(shaMatches.length > 0, 'dev-package-changes.md should record package SHA256 digests');
  for (const [, digest] of shaMatches) {
    assert.match(
      digest,
      /^[0-9a-f]{64}$/,
      `Invalid SHA256 digest in dev-package-changes.md: "${digest}"`,
    );
  }

  const sections = devChanges.split(/^## /m).slice(1);
  assert.ok(sections.length > 0, 'dev-package-changes.md must have at least one delivery section');
  for (const section of sections) {
    const [heading, ...bodyLines] = section.split('\n');
    const body = bodyLines.join('\n');
    const headingCommit = heading.match(/：\s*([0-9a-f]{8})\b/)?.[1];
    const fullCommit = body.match(/构建提交[：:\s]+`([0-9a-f]{40})`/)?.[1];
    if (headingCommit && fullCommit) {
      assert.ok(
        fullCommit.startsWith(headingCommit),
        `dev-package-changes.md section "${heading}" references mismatched build commit ${fullCommit}`,
      );
    }
  }
}

// 4. All relative links in core repository Markdown docs must resolve to existing targets.
const DOC_FILES_TO_CHECK = [
  'README.md',
  'README.zh.md',
  'USAGE.md',
  'USAGE.zh.md',
  'docs/index.md',
  'docs/architecture.md',
  'docs/ATTRIBUTION.md',
  'docs/linux-cli-and-fallbacks.md',
  'docs/design/ios-spec.md',
  'docs/guides/homebrew.md',
  'docs/guides/remote-input.md',
  'docs/guides/speech-services.md',
  'openless-all/README.md',
  'openless-all/README.zh.md',
  'openless-all/android/README.md',
  'experiments/iced-windows/README.md',
];

const brokenLinks = [];
for (const relDoc of DOC_FILES_TO_CHECK) {
  const absDoc = join(REPO_ROOT, relDoc);
  assert.ok(existsSync(absDoc), `Expected consolidated doc file missing: ${relDoc}`);
  const stripped = readFileSync(absDoc, 'utf8')
    .replace(/```[\s\S]*?```/g, '')
    .replace(/~~~[\s\S]*?~~~/g, '')
    .replace(/`[^`\n]+`/g, '');
  const targets = [
    ...[...stripped.matchAll(/!?\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g)].map((m) => m[1]),
    ...[...stripped.matchAll(/\b(?:href|src)="([^"]+)"/g)].map((m) => m[1]),
  ];
  for (const rawTarget of targets) {
    if (
      rawTarget.startsWith('http://') ||
      rawTarget.startsWith('https://') ||
      rawTarget.startsWith('mailto:') ||
      rawTarget.startsWith('#')
    ) {
      continue;
    }
    const cleanPath = rawTarget.split('#')[0].split('?')[0];
    if (!cleanPath) continue;
    const resolved = join(absDoc, '..', cleanPath);
    if (!existsSync(resolved)) {
      brokenLinks.push(`${relDoc} -> ${rawTarget}`);
    }
  }
}
assert.deepEqual(
  brokenLinks,
  [],
  `Broken relative links in repository documentation:\n  - ${brokenLinks.join('\n  - ')}`,
);

// 5. Local-build cloud-only runtime guard tests (isolated temp directory, always cleaned).
const scratch = mkdtempSync(join(tmpdir(), 'openless-local-build-guard-'));
try {
  const cleanEnv = {};
  assert.deepEqual(
    evaluateLocalBuildPolicy({ repoRoot: scratch, env: cleanEnv }),
    { allowed: true, reason: 'default' },
  );

  // Env-based cloud-only policy blocks local builds unless CI, --cloud, --dry-run, or explicit override.
  assert.equal(
    evaluateLocalBuildPolicy({
      repoRoot: scratch,
      env: { OPENLESS_CLOUD_ONLY: '1' },
    }).allowed,
    false,
  );
  assert.equal(
    evaluateLocalBuildPolicy({
      repoRoot: scratch,
      env: { OPENLESS_CLOUD_ONLY: '1', CI: 'true' },
    }).allowed,
    true,
  );
  assert.equal(
    evaluateLocalBuildPolicy({
      repoRoot: scratch,
      env: { OPENLESS_CLOUD_ONLY: '1', GITHUB_ACTIONS: 'true' },
    }).allowed,
    true,
  );
  assert.equal(
    evaluateLocalBuildPolicy({
      repoRoot: scratch,
      env: { OPENLESS_CLOUD_ONLY: '1' },
      cloud: true,
    }).allowed,
    true,
  );
  assert.equal(
    evaluateLocalBuildPolicy({
      repoRoot: scratch,
      env: { OPENLESS_CLOUD_ONLY: '1' },
      dryRun: true,
    }).allowed,
    true,
  );
  assert.equal(
    evaluateLocalBuildPolicy({
      repoRoot: scratch,
      env: { OPENLESS_CLOUD_ONLY: '1', OPENLESS_ALLOW_LOCAL_BUILD: '1' },
    }).allowed,
    true,
  );

  // AGENTS.md marker activates the same local-build block.
  writeFileSync(
    join(scratch, 'AGENTS.md'),
    `<!-- ${CLOUD_ONLY_AGENTS_MARKER} begin -->\ncloud only\n`,
    'utf8',
  );
  const blocked = evaluateLocalBuildPolicy({ repoRoot: scratch, env: cleanEnv });
  assert.equal(blocked.allowed, false);
  assert.equal(blocked.reason, 'agents-cloud-only');
  assert.throws(
    () =>
      assertLocalBuildAllowed({
        action: 'build macos',
        suggestedCommand: './build macos --cloud',
        repoRoot: scratch,
        env: cleanEnv,
      }),
    /blocked by cloud-only policy[\s\S]*\.\/build macos --cloud/,
  );

  // End-to-end CLI invocation check (strip CI/GITHUB_ACTIONS so test is deterministic in CI too).
  const cliEnv = { ...process.env, OPENLESS_CLOUD_ONLY: '1' };
  delete cliEnv.CI;
  delete cliEnv.GITHUB_ACTIONS;
  delete cliEnv.OPENLESS_ALLOW_LOCAL_BUILD;

  const blockedCli = spawnSync(
    process.execPath,
    [join(REPO_ROOT, 'scripts/cicd/cli.mjs'), 'macos'],
    { cwd: REPO_ROOT, env: cliEnv, encoding: 'utf8' },
  );
  assert.notEqual(blockedCli.status, 0, 'cli.mjs macos must fail when OPENLESS_CLOUD_ONLY=1');
  assert.match(blockedCli.stderr, /blocked by cloud-only policy/);

  const blockedCheckCli = spawnSync(
    process.execPath,
    [join(REPO_ROOT, 'scripts/cicd/cli.mjs'), 'check', 'macos'],
    { cwd: REPO_ROOT, env: cliEnv, encoding: 'utf8' },
  );
  assert.notEqual(
    blockedCheckCli.status,
    0,
    'cli.mjs check macos must fail when OPENLESS_CLOUD_ONLY=1',
  );
  assert.match(blockedCheckCli.stderr, /blocked by cloud-only policy/);

  const dryRunCli = spawnSync(
    process.execPath,
    [join(REPO_ROOT, 'scripts/cicd/cli.mjs'), 'frontend', '--dry-run'],
    { cwd: REPO_ROOT, env: cliEnv, encoding: 'utf8' },
  );
  assert.equal(
    dryRunCli.status,
    0,
    `cli.mjs --dry-run must remain allowed under cloud-only policy: ${dryRunCli.stderr}`,
  );
} finally {
  rmSync(scratch, { recursive: true, force: true });
}

console.log('repo-agent-hygiene-contract.test.mjs passed');
