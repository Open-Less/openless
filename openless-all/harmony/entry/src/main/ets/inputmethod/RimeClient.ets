import { resourceManager } from '@kit.LocalizationKit';
import { fileIo as fs } from '@kit.CoreFileKit';
import nativeHost from 'libopenless_harmony.so';
import { util } from '@kit.ArkTS';
import { FUZZY_PATCH_SCHEMAS, fuzzyCustomYaml } from './ImeFuzzyPinyin';

export interface RimeState {
  ok: boolean;
  error?: string;
  session: string;
  revision: number;
  input: string;
  preedit: string;
  candidates: string[];
  comments?: string[];
  commit: string;
  page: number;
  hasNext: boolean;
  candidateOffset?: number;
  candidateHasNext?: boolean;
}
let initialization: Promise<void> | undefined = undefined;
let validated: boolean = false;
let publicRefresh: Promise<PublicDictionaryInfo | undefined> | undefined = undefined;
let nextPublicCheck: number = 0;
let publicInfo: PublicDictionaryInfo | undefined = undefined;
// Fuzzy-pinyin patch state: `fuzzyApplied` records the group yaml last
// written to the user profile (null = no patch file) so a warm session
// only rewrites + redeploys on a real change. `fuzzyPending` coalesces
// applies that arrive while a write/redeploy is already in flight.
let fuzzyApplied: string | null | undefined = undefined;
let fuzzyPending: string[] | undefined = undefined;
let fuzzyRunning: Promise<void> | undefined = undefined;
let fuzzyRevision: number = 0;

/**
 * Apply the fuzzy-pinyin group patch to the main Rime path (spec G2
 * #2.2 / task 2-03), Android parity (RimeFuzzyPinyin + applyFuzzyPinyin):
 * write `<schema>.custom.yaml` into the user profile for both pinyin
 * schemas (or delete it when no group is selected), then redeploy.
 *
 * Contract: must be awaited on the queue that serializes editor work
 * BEFORE `rimeRequest('create', ...)` mints a session, so the session
 * picks the patch up at select_schema time. Callers that run outside
 * that queue (settings page) must not call this directly — they persist
 * the keys and the next focus applies them. When Rime has not been
 * initialized yet in this process the files are still written, but the
 * redeploy is skipped: `initializeRime` deploys schemas from the user
 * directory, so the patch is picked up at warm-up.
 */
export async function applyFuzzyPinyin(filesDir: string, groups: string[]): Promise<void> {
  try {
    const yaml = fuzzyCustomYaml(groups);
    const userDir = filesDir + '/rime-user';
    if (!fs.accessSync(userDir)) fs.mkdirSync(userDir, true);
    for (const schema of FUZZY_PATCH_SCHEMAS) {
      const path = userDir + '/' + schema + '.custom.yaml';
      if (yaml === null) {
        if (fs.accessSync(path)) fs.unlinkSync(path);
      } else {
        const tmp = path + '.tmp';
        const bytes = new util.TextEncoder().encodeInto(yaml);
        const file = fs.openSync(tmp, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
        try {
          let offset = 0;
          while (offset < bytes.byteLength) {
            const written = fs.writeSync(file.fd, bytes.buffer.slice(bytes.byteOffset + offset, bytes.byteOffset + bytes.byteLength));
            if (written <= 0 || written > bytes.byteLength - offset) throw new Error('fuzzy patch write failed');
            offset += written;
          }
        } finally { fs.closeSync(file); }
        fs.renameSync(tmp, path);
      }
    }
    fuzzyApplied = yaml;
    if (initialization) {
      try { await rimeRequest('redeploy'); }
      catch (_) { fuzzyApplied = undefined; throw new Error('fuzzy patch redeploy failed'); }
    }
  } catch (_) {
    fuzzyApplied = undefined;
    throw new Error('fuzzy patch apply failed');
  }
}

/**
 * Single-flight wrapper for the in-session apply: concurrent attach/
 * settings-load triggers coalesce into one write + redeploy, and a
 * second distinct selection queued mid-flight is applied right after.
 * The revision guard keeps a caller that arrives after its editor
 * changed from redeploying under a newer session.
 */
export function scheduleApplyFuzzyPinyin(filesDir: string, groups: string[]): void {
  fuzzyPending = groups.slice();
  const revision = ++fuzzyRevision;
  if (fuzzyRunning) return;
  fuzzyRunning = (async (): Promise<void> => {
    try {
      while (fuzzyPending !== undefined) {
        const next = fuzzyPending;
        fuzzyPending = undefined;
        if (revision !== fuzzyRevision) continue;
        if (fuzzyApplied === fuzzyCustomYaml(next)) continue;
        await applyFuzzyPinyin(filesDir, next);
      }
    } catch (_) {
      console.warn('[OpenLess Rime] fuzzy patch apply failed; will retry on next focus');
    } finally {
      if (fuzzyPending === undefined) fuzzyRunning = undefined;
    }
  })();
}

export interface PublicDictionaryInfo { data_path: string; revision: string; pending: boolean; checked: number; }
interface DictionaryReply { ok: boolean; value?: PublicDictionaryInfo; }

async function dictionaryOperation(filesDir: string, cacheDir: string, command: string, force: boolean = false): Promise<PublicDictionaryInfo | undefined> {
  if (!cacheDir) return undefined;
  const initialized: CloudReply = JSON.parse(nativeHost.initBackend(filesDir + '/openless', cacheDir + '/openless'));
  if (!initialized.ok) return undefined;
  const reply: DictionaryReply = JSON.parse(await nativeHost.invokeAsync(command, JSON.stringify({ force: force })));
  return reply.ok ? reply.value : undefined;
}

export function refreshPublicDictionary(filesDir: string, cacheDir: string, force: boolean = false): Promise<PublicDictionaryInfo | undefined> {
  if (publicRefresh) return publicRefresh;
  if (!force && Date.now() < nextPublicCheck) return Promise.resolve(publicInfo);
  publicRefresh = dictionaryOperation(filesDir, cacheDir, 'ime_dictionary_update', force).then((info: PublicDictionaryInfo | undefined) => {
    publicInfo = info; return info;
  }).finally(() => { nextPublicCheck = Date.now() + 86400000; publicRefresh = undefined; });
  return publicRefresh;
}

export async function rimeRequest(operation: string, session: string = '', argument: string = ''): Promise<RimeState> {
  const state: RimeState = JSON.parse(await nativeHost.rimeAsync(operation, session, argument));
  if (!state.ok) throw new Error(state.error || 'Rime 请求失败');
  return state;
}

interface CloudReply { ok: boolean; value?: string[]; }
export async function cloudCandidates(filesDir: string, cacheDir: string, pinyin: string): Promise<string[]> {
  const initialized: CloudReply = JSON.parse(nativeHost.initBackend(filesDir + '/openless', cacheDir + '/openless'));
  if (!initialized.ok) return [];
  const reply: CloudReply = JSON.parse(await nativeHost.invokeAsync('ime_cloud_candidates', JSON.stringify({ pinyin: pinyin })));
  return reply.ok ? reply.value || [] : [];
}

// Local packaged build assets only; independent of public dictionary selection/network.
let nativeLexicon: Promise<string> | undefined = undefined;
export function prepareNativeLexicon(filesDir: string, resources: resourceManager.ResourceManager): Promise<string> {
  if (!nativeLexicon) nativeLexicon = copyNativeLexicon(filesDir, resources).catch((error: Error) => { nativeLexicon = undefined; throw error; });
  return nativeLexicon;
}
async function copyNativeLexicon(filesDir: string, resources: resourceManager.ResourceManager): Promise<string> {
  const dir = filesDir + '/ime-native-assets-v1';
  if (!fs.accessSync(dir)) fs.mkdirSync(dir);
  for (const name of ['zh.tsv', 'en.tsv', 'emoji_word.txt', 'emoji_category.txt', 'rime-emoji-LICENSE', 'rime-emoji-AUTHORS']) {
    let bytes: Uint8Array;
    try { bytes = await resources.getRawFileContent('rime/' + name); }
    catch (error) { if (name === 'zh.tsv' || name === 'en.tsv') throw new Error((error as Error).message || 'IME asset unavailable'); continue; }
    const file = await fs.open(dir + '/' + name + '.tmp', fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
    try {
      let offset = 0;
      while (offset < bytes.byteLength) {
        const written = await fs.write(file.fd, bytes.buffer.slice(bytes.byteOffset + offset, bytes.byteOffset + bytes.byteLength));
        if (written <= 0 || written > bytes.byteLength - offset) throw new Error('IME asset write failed');
        offset += written;
      }
    } finally { await fs.close(file); }
    await fs.rename(dir + '/' + name + '.tmp', dir + '/' + name);
  }
  return dir;
}

export function initializeRime(filesDir: string, resources: resourceManager.ResourceManager, profile: string = 'rime-user', cacheDir: string = ''): Promise<void> {
  if (initialization) return initialization;
  initialization = (async (): Promise<void> => {
    const shared = filesDir + '/rime-shared-1.17.0-ice-da1fbe60-v1';
    if (!fs.accessSync(shared)) fs.mkdirSync(shared);
    const decoder = util.TextDecoder.create('utf-8');
    const files: string[] = JSON.parse(decoder.decodeToString(await resources.getRawFileContent('rime/manifest.json')));
    if (!files.includes('wanxiang-lts-zh-hans.gram') && fs.accessSync(shared + '/wanxiang-lts-zh-hans.gram')) await fs.unlink(shared + '/wanxiang-lts-zh-hans.gram');
    for (const name of files) {
      if (name.includes('/') || name.includes('..')) throw new Error('Rime 资源名称无效');
      const path = shared + '/' + name;
      if (fs.accessSync(path)) continue;
      const bytes = await resources.getRawFileContent('rime/' + name);
      const file = await fs.open(path + '.tmp', fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
      try {
        let offset = 0;
        while (offset < bytes.byteLength) {
          const chunk = bytes.buffer.slice(bytes.byteOffset + offset,
            bytes.byteOffset + Math.min(bytes.byteLength, offset + 262144));
          const written = await fs.write(file.fd, chunk);
          if (written <= 0 || written > chunk.byteLength) throw new Error('Rime 资源写入不完整');
          offset += written;
        }
      } finally { await fs.close(file); }
      await fs.rename(path + '.tmp', path);
    }
    const selected = await dictionaryOperation(filesDir, cacheDir, 'ime_dictionary_select').catch(() => undefined);
    let data = selected?.data_path || shared;
    if (data !== shared && !data.startsWith(shared + '/public-updates-v1/')) data = shared;
    for (let attempt = 0; attempt < 3; attempt++) {
      // Older public Ice snapshots predate bundled private Wubi assets. No pinyin edits.
      if(data!==shared){
        try{for(const name of files.filter((value:string)=>value.startsWith('wubi')||value.startsWith('openless_wubi')||value.startsWith('wanxiang'))){
          if(!fs.accessSync(data+'/'+name)){await fs.copyFile(shared+'/'+name,data+'/'+name+'.wubi-tmp');await fs.rename(data+'/'+name+'.wubi-tmp',data+'/'+name);}
        }}catch(_){console.warn('[OpenLess Rime] private Wubi resources unavailable');}
      }
      if (!files.includes('wanxiang-lts-zh-hans.gram') && fs.accessSync(data + '/wanxiang-lts-zh-hans.gram')) await fs.unlink(data + '/wanxiang-lts-zh-hans.gram');
      try { await rimeRequest('initialize', data, filesDir + '/' + profile); break; }
      catch (error) {
        if (data === shared) throw new Error((error as Error).message || 'Rime 字典加载失败');
        const fallback = await dictionaryOperation(filesDir, cacheDir, 'ime_dictionary_reject').catch(() => undefined);
        data = attempt === 1 ? shared : fallback?.data_path || shared;
        if (data !== shared && !data.startsWith(shared + '/public-updates-v1/')) data = shared;
      }
    }
    console.info('[OpenLess Rime] initialized');
  })().catch((error: Error) => { initialization = undefined; throw error; });
  return initialization;
}

export async function testRime(filesDir: string, resources: resourceManager.ResourceManager, cacheDir: string = ''): Promise<boolean> {
  if (validated) return true;
  await initializeRime(filesDir, resources, 'rime-user', cacheDir);
  let state = await rimeRequest('create', '', 'private');
  const id = state.session;
  try {
    for (const key of 'nihao') state = await rimeRequest('key', id, key.charCodeAt(0).toString());
    if (!state.candidates.includes('你好')) throw new Error('Rime 中文候选自检失败');
    const revision = state.revision;
    state = await rimeRequest('key', id, '65288');
    if (state.input !== 'niha') throw new Error('Rime 编码退格自检失败');
    let rejected: boolean = false;
    try { await rimeRequest('select', id, '0@' + revision.toString()); } catch (_) { rejected = true; }
    if (!rejected) throw new Error('Rime 过期候选自检失败');
    state = await rimeRequest('key', id, '111');
    state = await rimeRequest('select', id, state.candidates.indexOf('你好').toString() + '@' + state.revision.toString());
    if (state.commit !== '你好') throw new Error('Rime 中文确认自检失败');
    await rimeRequest('ack', id);
    state = await rimeRequest('clear', id);
    if (state.input || state.commit) throw new Error('Rime 取消自检失败');
    for (const key of 'nihao') state = await rimeRequest('key', id, key.charCodeAt(0).toString());
    state = await rimeRequest('key', id, '32');
    if (state.commit !== '你好') throw new Error('Rime 空格确认自检失败');
    await rimeRequest('ack', id);
    console.info('[OpenLess Rime] candidate/backspace/commit/cancel/stale/space test passed');
    validated = true;
    return true;
  } finally { await rimeRequest('destroy', id); }
}
