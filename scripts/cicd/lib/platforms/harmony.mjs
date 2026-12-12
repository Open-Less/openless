import { chmodSync, existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  APP_ROOT,
  HARMONY_ROOT,
  ensureScratchDir,
  runCommand,
} from '../context.mjs';
import { buildCargoEnv } from '../toolchain.mjs';
import { readAllVersions, readPackageRevision } from '../version.mjs';
import { uploadToAppGallery } from './appgallery.mjs';
import { ensureNodeModules } from './frontend.mjs';

const HARMONY_CONTRACT_TESTS = [
  'scripts/harmony-entry-startup.test.mjs',
  'scripts/harmony-app-dictation.test.mjs',
  'scripts/harmony-siwc.test.mjs',
  'scripts/harmony-voice-configuration.test.mjs',
  'scripts/harmony-panel-layout.test.mjs',
  'scripts/harmony-editor-compat.test.mjs',
  'scripts/harmony-clipboard-history.test.mjs',
  'scripts/harmony-symbol-gesture.test.mjs',
  'scripts/harmony-rime-startup.test.mjs',
];

function materializeHarmonySigningDir(channel, env, dryRun) {
  if (channel === 'none') {
    return { signingDir: '', cleanup: () => {} };
  }
  if (env.OPENLESS_HARMONY_SIGNING_DIR && existsSync(env.OPENLESS_HARMONY_SIGNING_DIR)) {
    return { signingDir: env.OPENLESS_HARMONY_SIGNING_DIR, cleanup: () => {} };
  }

  const upper = channel.toUpperCase();
  const resolveSecret = (suffix) =>
    env[`HARMONY_${upper}_${suffix}`] || env[`HARMONY_${suffix}`] || '';

  const certB64 = resolveSecret('CERT_BASE64');
  const profileB64 = resolveSecret('PROFILE_BASE64');
  const keystoreB64 = resolveSecret('KEYSTORE_BASE64');
  const keystorePassword = resolveSecret('KEYSTORE_PASSWORD');
  const keyPassword = resolveSecret('KEY_PASSWORD') || keystorePassword;

  if (!certB64 || !profileB64 || !keystoreB64) {
    throw new Error(
      `HarmonyOS signing secrets missing for channel "${channel}". Expected HARMONY_${upper}_{CERT,PROFILE,KEYSTORE}_BASE64.`,
    );
  }

  const dir = ensureScratchDir('openless-harmony-signing-');
  const cleanup = () => {
    if (!dryRun && existsSync(dir)) {
      rmSync(dir, { recursive: true, force: true });
    }
  };

  try {
    if (!dryRun) {
      chmodSync(dir, 0o700);
      writeFileSync(join(dir, `${channel}.cer`), Buffer.from(certB64, 'base64'), { mode: 0o600 });
      writeFileSync(join(dir, `${channel}.p7b`), Buffer.from(profileB64, 'base64'), { mode: 0o600 });
      writeFileSync(join(dir, `${channel}.p12`), Buffer.from(keystoreB64, 'base64'), { mode: 0o600 });
      if (keystorePassword) {
        writeFileSync(join(dir, 'keystore-password'), keystorePassword, { mode: 0o600 });
      }
      if (keyPassword) {
        writeFileSync(join(dir, 'key-password'), keyPassword, { mode: 0o600 });
      }
    }
    return { signingDir: dir, cleanup };
  } catch (err) {
    cleanup();
    throw err;
  }
}

export function runHarmonyContracts({ dryRun = false, env = process.env } = {}) {
  runCommand(process.execPath, [join(HARMONY_ROOT, 'scripts', 'audit-harmony-ipc.mjs'), '--check'], {
    cwd: APP_ROOT,
    env,
    dryRun,
    title: 'Verify HarmonyOS shared IPC audit',
  });
  for (const testScript of HARMONY_CONTRACT_TESTS) {
    if (existsSync(join(APP_ROOT, testScript))) {
      runCommand(process.execPath, [testScript], {
        cwd: APP_ROOT,
        env,
        dryRun,
      });
    }
  }
}

export async function buildHarmony({
  channel = 'none',
  uploadAppGallery = false,
  dryRun = false,
  env = process.env,
} = {}) {
  if (!['none', 'release', 'test', 'debug'].includes(channel)) {
    throw new Error(`Invalid HarmonyOS channel "${channel}". Expected none, release, test, or debug.`);
  }

  ensureNodeModules({ appRoot: APP_ROOT, dryRun, env });

  const toolchain =
    env.OPENLESS_HARMONY_TOOLCHAIN ||
    join(env.HOME || '/tmp', '.local', 'share', 'harmony', 'current');
  const cacheRoot =
    env.OPENLESS_CACHE_ROOT || join(APP_ROOT, 'target', 'harmony-cache');

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'harmony', mode: 'release' });
  const harmonyEnv = {
    ...cargoEnv,
    OPENLESS_HARMONY_TOOLCHAIN: toolchain,
    OPENLESS_CACHE_ROOT: cacheRoot,
    OPENLESS_HARMONY_CHANNEL: channel,
    HVIGOR_USER_HOME: join(toolchain, 'hvigor-home'),
  };

  runCommand('bash', [join(HARMONY_ROOT, 'scripts', 'prepare-harmony-sdk.sh')], {
    cwd: APP_ROOT,
    env: harmonyEnv,
    dryRun,
    title: 'Prepare & verify HarmonyOS command-line SDK',
  });

  const signing = materializeHarmonySigningDir(channel, harmonyEnv, dryRun);
  try {
    if (signing.signingDir) {
      harmonyEnv.OPENLESS_HARMONY_SIGNING_DIR = signing.signingDir;
      runCommand(
        'bash',
        [join(HARMONY_ROOT, 'scripts', 'check-harmony-signing.sh'), signing.signingDir, channel],
        {
          cwd: APP_ROOT,
          env: harmonyEnv,
          dryRun,
          title: `Validate HarmonyOS signing profile (${channel})`,
        },
      );
    }

    runCommand('bash', [join(HARMONY_ROOT, 'scripts', 'package-harmony-hap.sh')], {
      cwd: APP_ROOT,
      env: harmonyEnv,
      dryRun,
      title: `Build & package HarmonyOS HAP (channel=${channel})`,
    });

    const outDir = join(APP_ROOT, 'target', 'harmony-packages');
    const versionName = readAllVersions().packageJson.replace(/[-+].*$/, '');
    const versionCode = readPackageRevision();

    runCommand(
      'bash',
      [
        join(HARMONY_ROOT, 'scripts', 'verify-harmony-hap.sh'),
        join(outDir, 'OpenLess_harmony_arm64.hap'),
        toolchain,
        versionName,
        versionCode,
        '--allow-unsigned',
      ],
      {
        cwd: APP_ROOT,
        env: harmonyEnv,
        dryRun,
        title: 'Verify unsigned HarmonyOS HAP package & metadata',
      },
    );

    if (channel === 'release' || channel === 'test') {
      const signedApp = join(outDir, 'OpenLess_harmony_arm64-signed.app');
      runCommand(
        'bash',
        [join(HARMONY_ROOT, 'scripts', 'verify-harmony-hap.sh'), signedApp, toolchain],
        {
          cwd: APP_ROOT,
          env: harmonyEnv,
          dryRun,
          title: 'Verify store-signed HarmonyOS App Pack (.app)',
        },
      );

      if (uploadAppGallery && !dryRun) {
        await uploadToAppGallery({
          filePath: signedApp,
          channel,
          skipIfUnconfigured: true,
          env: harmonyEnv,
        });
      }
    }

    return { outDir };
  } finally {
    signing.cleanup();
  }
}

export async function checkHarmony({ dryRun = false, env = process.env } = {}) {
  ensureNodeModules({ appRoot: APP_ROOT, dryRun, env });
  runHarmonyContracts({ dryRun, env });
  const cacheRoot =
    env.OPENLESS_CACHE_ROOT || join(APP_ROOT, 'target', 'harmony-cache');
  const hostCargoEnv = {
    ...buildCargoEnv({ baseEnv: env, platform: 'harmony', mode: 'test' }),
    CARGO_TARGET_DIR: join(cacheRoot, 'harmony', 'rust-target'),
  };
  runCommand('cargo', ['test', '--locked', '-p', 'openless-harmony-host'], {
    cwd: APP_ROOT,
    env: hostCargoEnv,
    dryRun,
    title: 'Run HarmonyOS Rust host unit tests',
  });
  await buildHarmony({ channel: 'none', uploadAppGallery: false, dryRun, env });
}
