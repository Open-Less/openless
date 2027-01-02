import { common } from '@kit.AbilityKit';
import { imeGroupDir } from './ImeSharing';
import { util } from '@kit.ArkTS';
import { BusinessError } from '@kit.BasicServicesKit';
import { cryptoFramework } from '@kit.CryptoArchitectureKit';
import { fileIo as fs } from '@kit.CoreFileKit';
import { resourceManager } from '@kit.LocalizationKit';

interface ModelArtifact {
  name: string;
  size: number;
  sha256: string;
}

// PR #1544 ModelCatalog target and ModelStore's default layout/ready marker.
const CHANNEL = 'sherpa-onnx';
const MODEL_ID = 'zipformer-zh-14m-streaming';
const RAW_MODEL = 'models/' + CHANNEL + '/' + MODEL_ID;
const READY = '.openless-model-ready';

const OWNER = '.openless-bundled-owner';
const OWNER_CONTENT = 'zipformer-bundle-v1\n';
const ENOENT = 13900002;
const RAWFILE_NOT_FOUND = 9001005;

export type BundledOfflineModelState = 'ready' | 'missing' | 'invalid' | 'conflict' | 'io-error';
let inFlight: Map<string, Promise<BundledOfflineModelState>> = new Map();

// Keep native ModelStore's existing path. Only the packaged model is shared,
// never the backend database, user-installed models or provider credentials.
export async function prepareSharedOfflineModel(context: common.Context): Promise<BundledOfflineModelState> {
  const group = await imeGroupDir(context);
  if (group !== context.filesDir) {
    const parent = context.filesDir + '/openless/models/' + CHANNEL;
    const local = parent + '/' + MODEL_ID;
    const target = group + '/openless/' + RAW_MODEL;
    try {
      const existing = await statIfPresent(local);
      if (!existing || existing.isSymbolicLink()) {
        const state = await prepareBundledOfflineModel(group, context.resourceManager);
        if (state === 'ready') {
          if (!existing) {
            try {
              await fs.mkdir(parent, true);
            } catch (_) {
              if (!(await statIfPresent(parent))?.isDirectory()) throw new Error('model directory unavailable');
            }
            try {
              await fs.symlink(target, local);
            } catch (_) {
              if (!(await statIfPresent(local))?.isSymbolicLink()) throw new Error('model link unavailable');
            }
          }
          const source = await fs.stat(target);
          const resolved = await fs.stat(local);
          return resolved.isDirectory() && resolved.ino === source.ino &&
            (await fs.stat(local + '/' + READY)).ino === (await fs.stat(target + '/' + READY)).ino ? 'ready' : 'conflict';
        }
      }
    } catch (_) {
      // A filesystem may disallow cross-directory links. Never replace a local install.
    }
  }
  return prepareBundledOfflineModel(context.filesDir, context.resourceManager);
}

export function prepareBundledOfflineModel(filesDir: string,
  resources: resourceManager.ResourceManager): Promise<BundledOfflineModelState> {
  const pending = inFlight.get(filesDir);
  if (pending) return pending;
  const task = install(filesDir, resources).catch((): BundledOfflineModelState => {
    console.warn('[OpenLess Model] bundled model I/O failed');
    return 'io-error';
  }).finally((): void => { inFlight.delete(filesDir); });
  inFlight.set(filesDir, task);
  return task;
}

async function statIfPresent(path: string): Promise<fs.Stat | undefined> {
  try {
    return await fs.lstat(path);
  } catch (error) {
    if ((error as BusinessError).code === ENOENT) return undefined;
    throw new Error('offline model stat failed');
  }
}

async function rawFile(resources: resourceManager.ResourceManager, name: string): Promise<Uint8Array | undefined> {
  try {
    return await resources.getRawFileContent(RAW_MODEL + '/' + name);
  } catch (error) {
    if ((error as BusinessError).code === RAWFILE_NOT_FOUND) return undefined;
    throw new Error('offline model rawfile read failed');
  }
}

function parseManifest(raw: Uint8Array): ModelArtifact[] {
  try {
    const files: ModelArtifact[] = JSON.parse(util.TextDecoder.create('utf-8').decodeToString(raw));
    if (!Array.isArray(files) || files.length !== 4) return [];
    const names = new Set<string>();
    for (const file of files) {
      if (!file || typeof file.name !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9_.-]*$/.test(file.name) ||
        names.has(file.name) || !Number.isSafeInteger(file.size) || file.size <= 0 ||
        typeof file.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(file.sha256)) return [];
      names.add(file.name);
    }
    return files;
  } catch (_) {
    return [];
  }
}

async function matches(path: string, artifact: ModelArtifact): Promise<boolean> {
  const stat = await statIfPresent(path);
  if (stat === undefined || !stat.isFile() || stat.size !== artifact.size) return false;
  const file = await fs.open(path, fs.OpenMode.READ_ONLY);
  try {
    const digest = cryptoFramework.createMd('SHA256');
    const buffer = new ArrayBuffer(256 * 1024);
    let offset = 0;
    while (offset < artifact.size) {
      const length = await fs.read(file.fd, buffer, { length: Math.min(buffer.byteLength, artifact.size - offset) });
      if (length <= 0) return false;
      await digest.update({ data: new Uint8Array(buffer, 0, length) });
      offset += length;
    }
    const result = (await digest.digest()).data;
    let hex = '';
    for (let i = 0; i < result.length; i++) {
      hex += result[i].toString(16).padStart(2, '0');
    }
    return hex === artifact.sha256;
  } finally {
    await fs.close(file);
  }
}

async function installed(dir: string, files: ModelArtifact[]): Promise<boolean> {
  if (!(await statIfPresent(dir))?.isDirectory() || !(await statIfPresent(dir + '/' + READY))?.isFile()) return false;
  for (const artifact of files) {
    if (!(await matches(dir + '/' + artifact.name, artifact))) return false;
  }
  return true;
}

// The ready sentinel is shared with Rust; it is NOT proof of ownership.
// Only our versioned marker and a flat, allowlisted inventory permit repair.
async function owned(dir: string, files: ModelArtifact[]): Promise<boolean> {
  if (!(await statIfPresent(dir))?.isDirectory()) return false;
  const marker = await statIfPresent(dir + '/' + OWNER);
  if (marker === undefined || !marker.isFile() || marker.size !== OWNER_CONTENT.length ||
    await fs.readText(dir + '/' + OWNER) !== OWNER_CONTENT) return false;
  for (const name of await fs.listFile(dir)) {
    if (name !== READY && name !== OWNER && !files.some((file: ModelArtifact) => file.name === name)) return false;
    if (!(await statIfPresent(dir + '/' + name))?.isFile()) return false;
  }
  return true;
}

async function writeFile(path: string, data: ArrayBuffer | string, size: number): Promise<void> {
  const file = await fs.open(path, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY);
  try {
    if (await fs.write(file.fd, data) !== size) throw new Error('incomplete offline model write');
    await fs.fsync(file.fd);
  } finally {
    await fs.close(file);
  }
}

async function install(filesDir: string, resources: resourceManager.ResourceManager): Promise<BundledOfflineModelState> {
  const rawManifest = await rawFile(resources, 'manifest.json');
  if (rawManifest === undefined) return 'missing';
  const files: ModelArtifact[] = parseManifest(rawManifest);
  if (files.length === 0) return 'invalid';
  const parent = filesDir + '/openless/models/' + CHANNEL;
  const dest = parent + '/' + MODEL_ID;
  if (await installed(dest, files)) return 'ready';
  const existing = await statIfPresent(dest);
  if (existing !== undefined && !await owned(dest, files)) return 'conflict';

  try {
    await fs.mkdir(parent, true);
  } catch (_) {
    if (!(await statIfPresent(parent))?.isDirectory()) throw new Error('offline model parent creation failed');
  }
  const staging = await fs.mkdtemp(parent + '/.bundled-' + MODEL_ID + '-XXXXXX');
  const candidate = staging + '/model';
  const backup = staging + '/previous';
  let keepBackup = false;
  try {
    await fs.mkdir(candidate);
    for (const artifact of files) {
      const bytes = await rawFile(resources, artifact.name);
      if (bytes === undefined) return 'missing';
      if (bytes.byteLength !== artifact.size) return 'invalid';
      const path = candidate + '/' + artifact.name;
      const buffer = bytes.byteOffset === 0 && bytes.buffer.byteLength === bytes.byteLength ?
        bytes.buffer : bytes.slice().buffer;
      await writeFile(path, buffer, artifact.size);
      if (!(await matches(path, artifact))) return 'invalid';
    }
    await writeFile(candidate + '/' + OWNER, OWNER_CONTENT, OWNER_CONTENT.length);
    await writeFile(candidate + '/' + READY, 'ready\n', 6);

    try {
      if (await installed(dest, files)) return 'ready';
      const current = await statIfPresent(dest);
      if (current !== undefined) {
        if (existing === undefined || current.ino !== existing.ino || !await owned(dest, files)) return 'conflict';
        // Move aside only after the replacement has been fully verified. Check
        // identity again in quarantine before allowing recursive cleanup.
        await fs.rename(dest, backup);
        keepBackup = true;
        if ((await statIfPresent(backup))?.ino !== existing.ino || !await owned(backup, files) ||
          await installed(backup, files)) return 'conflict';
      }
      if (await statIfPresent(dest) !== undefined) return await installed(dest, files) ? 'ready' : 'conflict';
      await fs.rename(candidate, dest);
      keepBackup = false;
      return 'ready';
    } catch (_) {
      return await installed(dest, files) ? 'ready' : 'conflict';
    }
  } finally {
    if (keepBackup) {
      try {
        if (await statIfPresent(dest) === undefined) {
          await fs.rename(backup, dest);
          keepBackup = false;
        }
      } catch (_) {
        // Preserve the quarantined generation if it could not be restored.
      }
    }
    try {
      await fs.rmdir(keepBackup ? candidate : staging);
    } catch (_) {
      console.warn('[OpenLess Model] bundled model staging cleanup failed');
    }
    if (keepBackup) console.warn('[OpenLess Model] previous model preserved in quarantine');
  }
}
