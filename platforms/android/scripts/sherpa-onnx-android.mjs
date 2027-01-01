/** Downloads and verifies prebuilt sherpa-onnx arm64 Android libraries. */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  accessSync,
  constants,
  createReadStream,
  existsSync,
  mkdirSync,
  renameSync,
  rmSync,
  statSync,
} from 'node:fs';
import { writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

export const SHERPA_ONNX_VERSION = '1.13.8';
export const SHERPA_ONNX_ANDROID_ARCHIVE = {
  name: `sherpa-onnx-v${SHERPA_ONNX_VERSION}-android.tar.bz2`,
  url: `https://github.com/k2-fsa/sherpa-onnx/releases/download/v${SHERPA_ONNX_VERSION}/sherpa-onnx-v${SHERPA_ONNX_VERSION}-android.tar.bz2`,
  sizeBytes: 46_093_321,
  sha256: '2ff63469a71cb6009aa2e3ed5f4a670f8abdcbe4bb9ffd23776afc792a6b4f44',
};
export const SHERPA_ONNX_ANDROID_ABI = 'arm64-v8a';
export const SHERPA_ONNX_ANDROID_LIBS = ['libsherpa-onnx-c-api.so', 'libonnxruntime.so'];

function isWritableDir(dir) {
  try {
    if (!statSync(dir).isDirectory()) return false;
    accessSync(dir, constants.W_OK);
    return true;
  } catch {
    return false;
  }
}

export function defaultAndroidCacheRoot(env = process.env) {
  const configured = env.OPENLESS_CACHE_ROOT?.trim();
  if (configured) return configured;
  if (isWritableDir('/data-win/openless-cache')) return '/data-win/openless-cache';
  const xdgCache = env.XDG_CACHE_HOME?.trim();
  return join(xdgCache || join(homedir(), '.cache'), 'openless');
}

export function sherpaOnnxAndroidCacheDir(root) {
  const base = root || defaultAndroidCacheRoot();
  return join(base, 'sherpa-onnx-android', `v${SHERPA_ONNX_VERSION}`);
}

export function sherpaOnnxAndroidLibDir(root) {
  return join(sherpaOnnxAndroidCacheDir(root), 'jniLibs', SHERPA_ONNX_ANDROID_ABI);
}

async function sha256Of(path) {
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest('hex');
}

export async function ensureSherpaOnnxAndroidLibs({ root, log = console.log } = {}) {
  const libDir = sherpaOnnxAndroidLibDir(root);
  if (SHERPA_ONNX_ANDROID_LIBS.every((lib) => existsSync(join(libDir, lib)))) return libDir;

  const cacheDir = sherpaOnnxAndroidCacheDir(root);
  mkdirSync(cacheDir, { recursive: true });
  const archive = join(cacheDir, SHERPA_ONNX_ANDROID_ARCHIVE.name);
  const valid = async () =>
    existsSync(archive) &&
    statSync(archive).size === SHERPA_ONNX_ANDROID_ARCHIVE.sizeBytes &&
    (await sha256Of(archive)) === SHERPA_ONNX_ANDROID_ARCHIVE.sha256;

  if (!(await valid())) {
    log(`[sherpa-onnx] downloading ${SHERPA_ONNX_ANDROID_ARCHIVE.url}`);
    const response = await fetch(SHERPA_ONNX_ANDROID_ARCHIVE.url);
    if (!response.ok) throw new Error(`sherpa-onnx download failed: HTTP ${response.status}`);
    const partial = `${archive}.part`;
    await writeFile(partial, Buffer.from(await response.arrayBuffer()));
    renameSync(partial, archive);
    if (!(await valid())) {
      rmSync(archive, { force: true });
      throw new Error(
        `sherpa-onnx archive failed size/SHA-256 verification: ${SHERPA_ONNX_ANDROID_ARCHIVE.name}`,
      );
    }
  }

  const members = SHERPA_ONNX_ANDROID_LIBS.map(
    (lib) => `./jniLibs/${SHERPA_ONNX_ANDROID_ABI}/${lib}`,
  );
  const result = spawnSync('tar', ['-xjf', SHERPA_ONNX_ANDROID_ARCHIVE.name, ...members], {
    cwd: cacheDir,
    stdio: 'inherit',
  });
  if (result.error) throw result.error;
  if (result.status !== 0)
    throw new Error(
      `extracting ${SHERPA_ONNX_ANDROID_ARCHIVE.name} failed (tar exit ${result.status})`,
    );
  for (const lib of SHERPA_ONNX_ANDROID_LIBS) {
    if (!existsSync(join(libDir, lib)))
      throw new Error(`${lib} missing from ${SHERPA_ONNX_ANDROID_ARCHIVE.name}`);
  }
  log(`[sherpa-onnx] libraries ready in ${libDir}`);
  return libDir;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) {
  ensureSherpaOnnxAndroidLibs({ log: (line) => console.error(line) })
    .then((dir) => console.log(dir))
    .catch((error) => {
      console.error(error.message ?? error);
      process.exit(1);
    });
}
