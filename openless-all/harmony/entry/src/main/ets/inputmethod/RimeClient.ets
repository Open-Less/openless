import { pinyinComplete } from './PinyinSyllables';
import { NativePinyin, PinyinState, loadPinyinPriors } from './NativePinyin';
import { resourceManager } from '@kit.LocalizationKit';
import { fileIo as fs } from '@kit.CoreFileKit';
import nativeHost from 'libopenless_harmony.so';
import { util } from '@kit.ArkTS';
import { FUZZY_PATCH_SCHEMAS, fuzzyCustomYaml } from './ImeFuzzyPinyin';

export type RimeState = PinyinState;
/** Existence check that also works where `fs.accessSync` throws 13900002 (ENOENT) instead of
 * returning false; a throw here used to abort `initializeRime` on every fresh install. */
function exists(path: string): boolean {
  try { return fs.accessSync(path); } catch (_) { return false; }
}

function hasPredictionFile(path: string): boolean {
  try {
    const stat = fs.statSync(path);
    return stat.isFile() && stat.size > 0;
  } catch (_) { return false; }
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
// `pendingRedeploy` defers a redeploy while another Rime session is still
// live: the native redeploy destroys every session, so running it during a
// focus session leaves the caller holding a stale session id.
let fuzzyApplied: string | null | undefined = undefined;
let fuzzyPending: string[] | undefined = undefined;
let fuzzyRunning: Promise<void> | undefined = undefined;
let fuzzyBusy: boolean = false;
let pendingRedeploy: boolean = false;
let sessionGeneration: number = 0;
const activeSessions: Set<string> = new Set<string>();

function isSessionCreate(operation: string): boolean {
  return operation === 'create' || operation === 'create_exact' || operation === 'create_wubi';
}
function resetsSessions(operation: string): boolean {
  return operation === 'redeploy' || operation === 'user_dict_import' || operation === 'user_dict_export';
}

/** Low-level Rime call; never waits on the fuzzy fence (used by the fence itself). */
async function rawRimeRequest(operation: string, session: string = '', argument: string = ''): Promise<RimeState> {
  try {
    // Check every layer of the native -> candidate return path: raw reply must be
    // non-empty JSON, ok must be true, and a committed input must not yield an
    // empty candidate page.
    const raw: string = await nativeHost.rimeAsync(operation, session, argument);
    if (!raw) throw new Error('Rime 返回为空');
    let parsed: RimeState | undefined = undefined;
    try { parsed = JSON.parse(raw) as RimeState; } catch (_) { parsed = undefined; }
    if (parsed === undefined) throw new Error('Rime 返回解析失败');
    const state: RimeState = parsed;
    if (!state.ok) throw new Error(state.error || 'Rime 请求失败');
    if (isSessionCreate(operation) && state.session) {
      activeSessions.add(state.session);
      console.info('[OpenLess Rime] session created op=' + operation + ' session=' + state.session);
    }
    if (operation === 'destroy' && session) activeSessions.delete(session);
    if (resetsSessions(operation)) {
      activeSessions.clear();
      if (operation === 'redeploy') { sessionGeneration++; pendingRedeploy = false; }
    }
    if (Array.isArray(state.candidates) && state.candidates.length === 0 &&
      (state.input || '').length > 0 &&
      (operation === 'key' || operation === 'candidates' || operation === 'select' || operation === 'select_absolute')) {
      console.warn('[OpenLess Rime] empty candidates op=' + operation + ' input=' + state.input +
        ' session=' + state.session + ' revision=' + state.revision + ' offset=' + String(state.candidateOffset ?? -1));
    }
    return state;
  } catch (error) {
    console.warn('[OpenLess Rime] request failed op=' + operation + ' session=' + session +
      ' error=' + ((error as Error).message || String(error)));
    if (operation === 'destroy' && session) activeSessions.delete(session);
    if (resetsSessions(operation)) {
      activeSessions.clear();
      if (operation === 'redeploy') { sessionGeneration++; pendingRedeploy = false; }
    }
    throw error as Error;
  }
}

function readPatchFile(path: string): string | undefined {
  if (!exists(path)) return undefined;
  try { return fs.readTextSync(path); } catch (_) { return undefined; }
}

/** On-disk patch state: null = no patch files, yaml = both identical, undefined = mixed/missing. */
function patchState(filesDir: string): string | null | undefined {
  const values: string[] = [];
  for (const schema of FUZZY_PATCH_SCHEMAS) {
    const content: string | undefined = readPatchFile(filesDir + '/rime-user/' + schema + '.custom.yaml');
    if (content !== undefined) values.push(content);
  }
  if (values.length === 0) return null;
  if (values.length !== FUZZY_PATCH_SCHEMAS.length) return undefined;
  for (let i = 1; i < values.length; i++) if (values[i] !== values[0]) return undefined;
  return values[0];
}

async function awaitFuzzyFence(): Promise<void> {
  const running: Promise<void> | undefined = fuzzyRunning;
  if (running) { try { await running; } catch (_) {} }
}

export function rimeSessionGeneration(): number { return sessionGeneration; }

/**
 * Apply the fuzzy-pinyin group patch to the main Rime path (spec G2
 * #2.2 / task 2-03), Android parity (RimeFuzzyPinyin + applyFuzzyPinyin):
 * write `<schema>.custom.yaml` into the user profile for both pinyin
 * schemas (or delete it when no group is selected), then redeploy.
 *
 * Contract: must be awaited on the queue that serializes editor work
 * BEFORE `rimeRequest('create', ...)` mints a session, so the session
 * picks the patch up at select_schema time. `rimeRequest` also awaits the
 * in-flight fuzzy fence, so an unawaited `scheduleApplyFuzzyPinyin` cannot
 * race a `create` and destroy the freshly minted session. When another
 * Rime session is still live, the redeploy is deferred to the next create
 * instead of invalidating the current editor session; when Rime has not
 * been initialized yet, the files are written for `initializeRime` to pick
 * up at warm-up.
 */
export async function applyFuzzyPinyin(filesDir: string, groups: string[]): Promise<void> {
  const yaml: string | null = fuzzyCustomYaml(groups);
  if (patchState(filesDir) === yaml) { fuzzyApplied = yaml; return; }
  const init: Promise<void> | undefined = initialization;
  if (init) { try { await init; } catch (_) {} }
  try {
    const userDir: string = filesDir + '/rime-user';
    if (!exists(userDir)) fs.mkdirSync(userDir, true);
    for (const schema of FUZZY_PATCH_SCHEMAS) {
      const path: string = userDir + '/' + schema + '.custom.yaml';
      if (yaml === null) {
        if (exists(path)) fs.unlinkSync(path);
      } else {
        const tmp: string = path + '.tmp';
        const bytes: Uint8Array = new util.TextEncoder().encodeInto(yaml);
        const file = fs.openSync(tmp, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
        try {
          let offset: number = 0;
          while (offset < bytes.byteLength) {
            const written: number = fs.writeSync(file.fd, bytes.buffer.slice(bytes.byteOffset + offset, bytes.byteOffset + bytes.byteLength));
            if (written <= 0 || written > bytes.byteLength - offset) throw new Error('fuzzy patch write failed');
            offset += written;
          }
        } finally { fs.closeSync(file); }
        fs.renameSync(tmp, path);
      }
    }
    fuzzyApplied = yaml;
  } catch (_) {
    fuzzyApplied = undefined;
    throw new Error('fuzzy patch apply failed');
  }
  if (!initialization) return;
  if (activeSessions.size > 0) { pendingRedeploy = true; return; }
  try { await rawRimeRequest('redeploy'); }
  catch (_) { fuzzyApplied = undefined; throw new Error('fuzzy patch redeploy failed'); }
}

/**
 * Single-flight wrapper for the in-session apply: concurrent attach/
 * settings-load triggers coalesce into one write + redeploy, and a
 * second distinct selection queued mid-flight is applied right after.
 */
export function scheduleApplyFuzzyPinyin(filesDir: string, groups: string[]): void {
  fuzzyPending = groups.slice();
  if (fuzzyBusy) return;
  fuzzyBusy = true;
  const running: Promise<void> = (async (): Promise<void> => {
    try {
      while (fuzzyPending !== undefined) {
        const next: string[] = fuzzyPending;
        fuzzyPending = undefined;
        if (fuzzyApplied === fuzzyCustomYaml(next)) continue;
        await applyFuzzyPinyin(filesDir, next);
      }
    } catch (_) {
      console.warn('[OpenLess Rime] fuzzy patch apply failed; will retry on next focus');
    } finally {
      fuzzyBusy = false;
      const rest: string[] | undefined = fuzzyPending;
      if (rest !== undefined) scheduleApplyFuzzyPinyin(filesDir, rest);
    }
  })();
  // A no-op pass can finish synchronously; only publish it as the fence while
  // work may still be in flight, otherwise a resolved promise would stay
  // truthy forever and block every later fuzzy patch change.
  if (fuzzyBusy) fuzzyRunning = running;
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

interface EnterCommand { command: string; editor: string; field: string; allow_learning: boolean; target: string; }
interface ActorReply { ok: boolean; handle?: string; response?: string; }
interface ActorEvent { event: string; }
interface ActorFrame { request: string; events: ActorEvent[]; }
export async function enterCandidateEditor(handle: string, learning: boolean): Promise<void> {
  const command: EnterCommand = {
    command: 'enter_editor', editor: '1', field: 'normal', allow_learning: learning, target: 'uncertain'
  };
  const frame = JSON.stringify({version: 1, request: '1', command: command});
  const outer: ActorReply = JSON.parse(await nativeHost.imeCandidateDispatchJson(handle, frame)) as ActorReply;
  if (!outer.ok || !outer.response) throw new Error('原生输入框初始化失败');
  const reply: ActorFrame = JSON.parse(outer.response) as ActorFrame;
  if (reply.request !== '1' || reply.events.some((e: ActorEvent): boolean => e.event === 'rejected')) {
    throw new Error('原生输入框不可用');
  }
}
const pinyinSessions: Map<string, NativePinyin> = new Map<string, NativePinyin>();
export async function createNativePinyin(dir: string, learning: boolean, variants: (raw: string) => string[] = (): string[] => []): Promise<RimeState> {
  const config = JSON.stringify({ dataset: '11', replica: '92', native_asset_dir: dir });
  const created: ActorReply = JSON.parse(await nativeHost.imeCandidateCreate(config)) as ActorReply;
  if (!created.ok || !created.handle) throw new Error('原生拼音初始化失败');
  const handle: string = created.handle;
  try { await enterCandidateEditor(handle, learning); }
  catch (error) {
    await nativeHost.imeCandidateDestroy(handle).catch((): string => '');
    throw new Error((error as Error).message || '原生输入框初始化失败');
  }
  const session = 'native:' + handle;
  const decoder = new NativePinyin(session, (frame: string): Promise<string> =>
    nativeHost.imeCandidateDispatchJson(handle, frame), learning, pinyinComplete, variants);
  pinyinSessions.set(session, decoder);
  return decoder.request('state');
}

export async function rimeRequest(operation: string, session: string = '', argument: string = ''): Promise<RimeState> {
  if (session.startsWith('native:')) {
    const decoder = pinyinSessions.get(session);
    if (!decoder) throw new Error('原生拼音会话已结束');
    if (operation === 'destroy') {
      pinyinSessions.delete(session);
      await nativeHost.imeCandidateDestroy(session.slice(7));
      return decoder.request('state');
    }
    return decoder.request(operation, argument);
  }
  if (operation !== 'redeploy' && operation !== 'initialize') {
    // Never race a fuzzy-patch write/redeploy: otherwise `create` can mint a
    // session that the concurrently queued `redeploy` destroys immediately,
    // leaving every later key/t9 call failing with "Rime session is stale".
    await awaitFuzzyFence();
    if (isSessionCreate(operation) && pendingRedeploy) {
      pendingRedeploy = false;
      await rawRimeRequest('redeploy');
    }
  }
  return rawRimeRequest(operation, session, argument);
}

interface CloudReply { ok: boolean; value?: string[]; }
export async function cloudCandidates(filesDir: string, cacheDir: string, pinyin: string): Promise<string[]> {
  const initialized: CloudReply = JSON.parse(nativeHost.initBackend(filesDir + '/openless', cacheDir + '/openless'));
  if (!initialized.ok) return [];
  const reply: CloudReply = JSON.parse(await nativeHost.invokeAsync('ime_cloud_candidates', JSON.stringify({ pinyin: pinyin })));
  return reply.ok ? reply.value || [] : [];
}

// Local packaged build assets only; independent of public dictionary selection/network.
const linkedEmoji: Map<string, string> = new Map<string, string>();
export function expressionSuggestions(key: string): string[] {
  const icon = linkedEmoji.get(key) || '';
  const face = ['笑', '哈哈', '开心', '你好'].includes(key) ? '(^_^)' :
    ['难过', '哭', '伤心'].includes(key) ? '(T_T)' : '';
  return [icon, face].filter((s: string): boolean => s.length > 0);
}
let nativeLexicon: Promise<string> | undefined = undefined;
export function prepareNativeLexicon(filesDir: string, resources: resourceManager.ResourceManager): Promise<string> {
  if (!nativeLexicon) nativeLexicon = copyNativeLexicon(filesDir, resources).catch((error: Error) => { nativeLexicon = undefined; throw error; });
  return nativeLexicon;
}
async function stageLexiconFile(path: string, bytes: Uint8Array, allowWhole: boolean, failure: string): Promise<void> {
  const file = await fs.open(path + '.tmp', fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
  try {
    let offset = 0;
    // Pass a whole asset through on the first attempt. Bound copies for
    // subviews and adapt to short writes instead of slicing the entire tail.
    const maxChunk = 256 * 1024;
    let chunk = maxChunk;
    while (offset < bytes.byteLength) {
      const start = bytes.byteOffset + offset;
      const data = (allowWhole || bytes.byteLength <= maxChunk) &&
        offset === 0 && bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength
        ? bytes.buffer : bytes.buffer.slice(start, start + Math.min(chunk, bytes.byteLength - offset));
      const written = await fs.write(file.fd, data);
      if (!Number.isInteger(written) || written <= 0 || written > data.byteLength) throw new Error(failure);
      offset += written;
      if (written < data.byteLength) chunk = Math.min(maxChunk, Math.max(4096, written));
    }
  } finally { await fs.close(file); }
  await fs.rename(path + '.tmp', path);
}
async function copyNativeLexicon(filesDir: string, resources: resourceManager.ResourceManager): Promise<string> {
  const dir = filesDir + '/ime-native-assets-v1';
  if (!exists(dir)) fs.mkdirSync(dir);
  try {
    const bytes = await resources.getRawFileContent('native-ime/pinyin-priors.json');
    loadPinyinPriors(JSON.parse(util.TextDecoder.create('utf-8').decodeToString(bytes)) as string[][]);
  } catch (_) {
    // An OLX-only package still has the existing native candidate path.
    loadPinyinPriors([]);
  }
  const required = ['base.olx', 'characters.olx', 'english.olx', 'native-olx-sources.json'];
  const wubi = ['wubi86.olx', 'wubi98.olx'];
  for (const name of required.concat(wubi, ['zh.tsv', 'en.tsv', 'emoji_word.txt', 'emoji_category.txt', 'rime-emoji-LICENSE', 'rime-emoji-AUTHORS'])) {
    let bytes: Uint8Array;
    try { bytes = await resources.getRawFileContent((required.includes(name) || wubi.includes(name) ? 'native-ime/' : 'rime/') + name); }
    catch (error) { if (required.includes(name)) throw new Error((error as Error).message || 'IME asset unavailable'); continue; }
    if (name === 'emoji_word.txt') {
      const lines = util.TextDecoder.create('utf-8').decodeToString(bytes).split('\n');
      for (const line of lines) {
        const pair = line.split('\t');
        if (pair.length !== 2 || !pair[1].startsWith(pair[0] + ' ')) continue;
        const icon = pair[1].slice(pair[0].length + 1).trim().split(' ')[0];
        if (icon && icon.length <= 24) linkedEmoji.set(pair[0], icon);
      }
    }
    await stageLexiconFile(dir + '/' + name, bytes, true, 'IME asset write failed');
  }
  return dir;
}

export function initializeRime(filesDir: string, resources: resourceManager.ResourceManager, profile: string = 'rime-user', cacheDir: string = ''): Promise<void> {
  if (initialization) return initialization;
  initialization = (async (): Promise<void> => {
    const shared = filesDir + '/rime-shared-1.17.0-ice-da1fbe60-v1';
    if (!exists(shared)) fs.mkdirSync(shared);
    const decoder = util.TextDecoder.create('utf-8');
    const files: string[] = JSON.parse(decoder.decodeToString(await resources.getRawFileContent('rime/manifest.json')));
    if (!files.includes('wanxiang-lts-zh-hans.gram') && exists(shared + '/wanxiang-lts-zh-hans.gram')) await fs.unlink(shared + '/wanxiang-lts-zh-hans.gram');
    for (const name of files) {
      if (name.includes('/') || name.includes('..')) throw new Error('Rime 资源名称无效');
      const path = shared + '/' + name;
      if (name === 'predict.db' ? hasPredictionFile(path) : exists(path)) continue;
      const bytes = await resources.getRawFileContent('rime/' + name);
      await stageLexiconFile(path, bytes, false, 'Rime 资源写入不完整');
    }
    const selected = await dictionaryOperation(filesDir, cacheDir, 'ime_dictionary_select').catch(() => undefined);
    let data = selected?.data_path || shared;
    for (let attempt = 0; attempt < 3; attempt++) {
      if (data !== shared && (!data.startsWith(shared + '/public-updates-v1/') || data.split('/').includes('..') ||
        (files.includes('predict.db') && !hasPredictionFile(data + '/predict.db')))) data = shared;
      // Older public Ice snapshots predate bundled private Wubi assets. No pinyin edits.
      if(data!==shared){
        try{for(const name of files.filter((value:string)=>value.startsWith('wubi')||value.startsWith('openless_wubi')||value.startsWith('wanxiang'))){
          if(!exists(data+'/'+name)){await fs.copyFile(shared+'/'+name,data+'/'+name+'.wubi-tmp');await fs.rename(data+'/'+name+'.wubi-tmp',data+'/'+name);}
        }}catch(_){console.warn('[OpenLess Rime] private Wubi resources unavailable');}
      }
      if (!files.includes('wanxiang-lts-zh-hans.gram') && exists(data + '/wanxiang-lts-zh-hans.gram')) await fs.unlink(data + '/wanxiang-lts-zh-hans.gram');
      try { await rimeRequest('initialize', data, filesDir + '/' + profile); break; }
      catch (error) {
        if (data === shared) throw new Error((error as Error).message || 'Rime 字典加载失败');
        const fallback = await dictionaryOperation(filesDir, cacheDir, 'ime_dictionary_reject').catch(() => undefined);
        data = attempt === 1 ? shared : fallback?.data_path || shared;
      }
    }
    fuzzyApplied = patchState(filesDir);
    pendingRedeploy = false;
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
