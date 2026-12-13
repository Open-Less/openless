import { util } from '@kit.ArkTS';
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

let inFlight: Promise<boolean> | undefined;

export function prepareBundledOfflineModel(filesDir: string, resources: resourceManager.ResourceManager): Promise<boolean> {
  if (inFlight === undefined) {
    inFlight = install(filesDir, resources).catch((): boolean => {
      console.warn('[OpenLess] bundled offline model could not be verified or installed');
      return false;
    }).finally((): void => { inFlight = undefined; });
  }
  return inFlight;
}

async function matches(path: string, artifact: ModelArtifact): Promise<boolean> {
  const stat = await fs.lstat(path);
  if (!stat.isFile() || stat.size !== artifact.size) return false;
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
  try {
    if (!(await fs.lstat(dir)).isDirectory() || !(await fs.lstat(dir + '/' + READY)).isFile()) return false;
    for (const artifact of files) {
      if (!(await matches(dir + '/' + artifact.name, artifact))) return false;
    }
    return true;
  } catch (_) {
    return false;
  }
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

async function install(filesDir: string, resources: resourceManager.ResourceManager): Promise<boolean> {
  const rawManifest = await resources.getRawFileContent(RAW_MODEL + '/manifest.json');
  const decoder = util.TextDecoder.create('utf-8');
  const files: ModelArtifact[] = JSON.parse(decoder.decodeToString(rawManifest));
  if (files.length !== 4) return false;
  const parent = filesDir + '/openless/models/' + CHANNEL;
  const dest = parent + '/' + MODEL_ID;
  if (await installed(dest, files)) return true;

  try {
    await fs.mkdir(parent, true);
  } catch (_) {
    if (!(await fs.lstat(parent)).isDirectory()) return false;
  }
  const staging = await fs.mkdtemp(parent + '/.bundled-' + MODEL_ID + '-XXXXXX');
  let published = false;
  try {
    for (const artifact of files) {
      const bytes = await resources.getRawFileContent(RAW_MODEL + '/' + artifact.name);
      if (bytes.byteLength !== artifact.size) return false;
      const path = staging + '/' + artifact.name;
      const buffer = bytes.byteOffset === 0 && bytes.buffer.byteLength === bytes.byteLength ?
        bytes.buffer : bytes.slice().buffer;
      await writeFile(path, buffer, artifact.size);
      if (!(await matches(path, artifact))) return false;
    }
    await writeFile(staging + '/' + READY, 'ready\n', 6);
    try {
      await fs.rename(staging, dest);
      published = true;
      return true;
    } catch (_) {
      // Do not replace a nonempty shared-store generation. Another process may
      // have published it first, or it may be a damaged user installation.
      return await installed(dest, files);
    }
  } finally {
    if (!published) await fs.rmdir(staging);
  }
}
