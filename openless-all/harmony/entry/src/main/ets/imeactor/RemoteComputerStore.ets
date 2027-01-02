import { asset } from '@kit.AssetStoreKit';
import { util } from '@kit.ArkTS';
import { BusinessError, zlib } from '@kit.BasicServicesKit';
import nativeHost from 'libopenless_harmony.so';
import type { RemotePairing } from './HarmonyRemoteMicrophone';

export function validRemoteAddress(value: string): boolean {
  if (typeof value !== 'string') return false;
  if (!/^\d{1,3}(\.\d{1,3}){3}:\d{1,5}$/.test(value)) {
    const match = /^([a-zA-Z0-9.-]{1,253}):(\d{1,5})$/.exec(value);
    return !!match && /[a-zA-Z]/.test(match[1]) && match[1].split('.').every((label: string) =>
      /^[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$/.test(label)) &&
      Number(match[2]) > 0 && Number(match[2]) <= 65535;
  }
  const parts = value.split(':');
  const ip = parts[0].split('.').map((item: string) => Number(item));
  return Number(parts[1]) > 0 && Number(parts[1]) <= 65535 && ip.every((n: number) => n <= 255) &&
    (ip[0] === 10 || (ip[0] === 192 && ip[1] === 168) || (ip[0] === 172 && ip[1] >= 16 && ip[1] <= 31));
}

export function parseRemoteQr(raw: string): RemotePairing {
  if (raw.length > 4096) throw new Error('invalid_qr');
  let pairing: RemotePairing;
  const prefix = 'openless-remote://';
  if (raw.startsWith(prefix)) {
    const parts = raw.slice(prefix.length).split('?');
    if (parts.length !== 2) throw new Error('invalid_uri');
    const fields = new Map<string, string>();
    for (const pair of parts[1].split('&')) {
      const i = pair.indexOf('=');
      const key = pair.slice(0, i);
      if (i <= 0 || fields.has(key)) throw new Error('invalid_field');
      fields.set(key, decodeURIComponent(pair.slice(i + 1)));
    }
    const port = parts[0].slice(parts[0].lastIndexOf(':') + 1);
    const endpoints: string[] = [];
    for (const endpoint of [parts[0], ...(fields.get('ips') || '').split(',').map((ip: string) => ip + ':' + port)]) {
      if (validRemoteAddress(endpoint) && !endpoints.includes(endpoint)) endpoints.push(endpoint);
    }
    pairing = { endpoint: endpoints[0] || '', endpoints: endpoints,
      pair_code: fields.get('pin') || '', cert_sha256: fields.get('fp') };
  } else {
    pairing = JSON.parse(raw);
  }
  if (!pairing || !validRemoteAddress(pairing.endpoint) || typeof pairing.pair_code !== 'string' ||
    !/^\d{6}$/.test(pairing.pair_code) || typeof pairing.cert_sha256 !== 'string' ||
    !/^[a-fA-F0-9]{64}$/.test(pairing.cert_sha256)) throw new Error('invalid_pairing');
  if (pairing.endpoints !== undefined && (!Array.isArray(pairing.endpoints) || pairing.endpoints.length > 64 ||
    !pairing.endpoints.every((endpoint: string) => validRemoteAddress(endpoint)))) throw new Error('invalid_endpoints');
  // connectComputer includes the primary address in the persisted list.
  // Reject oversized sets before connecting rather than failing on save.
  if (pairing.endpoints && new Set<string>([pairing.endpoint, ...pairing.endpoints]).size > 64) {
    throw new Error('invalid_endpoints');
  }
  pairing.cert_sha256 = pairing.cert_sha256.toLowerCase();
  return pairing;
}

// Same DEVICE_UNLOCKED boundary as CredentialVault, but a separate label:
// never hydrate IME-only secrets into the general-purpose credential bridge.
const LABEL = 'openless.remote.computer.v1';
function bytes(text: string): Uint8Array { return new util.TextEncoder().encodeInto(text); }
function decode(value: Uint8Array): string { return util.TextDecoder.create('utf-8').decodeWithStream(value); }
// AssetStore SECRET is limited to 1024 bytes. Keep small v1 records readable
// by older builds. A zero byte cannot start JSON and marks a zlib payload.
async function encodeRecord(record: RemotePairing): Promise<Uint8Array> {
  const raw = bytes(JSON.stringify(record));
  if (raw.length <= 1024) return raw;
  if (raw.length > 4096) throw new Error('record_too_large');
  const zip = await zlib.createZip();
  const dest = new ArrayBuffer(await zip.compressBound(raw.length));
  const result = await zip.compress(dest, raw.slice().buffer, raw.length);
  if (result.status !== 0 || result.destLen < 1 || result.destLen > 1023) throw new Error('record_too_large');
  const packed = new Uint8Array(result.destLen + 1);
  packed.set(new Uint8Array(dest, 0, result.destLen), 1);
  return packed;
}
async function decodeRecord(secret: Uint8Array): Promise<RemotePairing> {
  if (secret[0] !== 0) return parseRemoteQr(decode(secret));
  const zip = await zlib.createZip();
  const dest = new ArrayBuffer(4096);
  const result = await zip.uncompress(dest, secret.slice(1).buffer, secret.length - 1);
  if (result.status !== 0 || result.destLen < 1 || result.destLen > 4096) throw new Error('invalid_record');
  return parseRemoteQr(decode(new Uint8Array(dest, 0, result.destLen)));
}
// Only long DNS aliases exceed AssetStore's 256-byte limit. The validated
// host alphabet fits six bits per character. Keep the port verbatim and the
// host length explicit, so case, leading zeros and trailing bits round-trip.
const HOST_CHARS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.-';
function computerAlias(endpoint: string): Uint8Array {
  const legacy = bytes(LABEL + '/' + endpoint);
  if (legacy.length <= 256) return legacy;
  const parts = endpoint.split(':');
  const host = parts[0];
  const prefix = bytes(LABEL + '~' + parts[1] + ':');
  const alias = new Uint8Array(prefix.length + 1 + Math.ceil(host.length * 6 / 8));
  alias.set(prefix);
  alias[prefix.length] = host.length;
  let pos = prefix.length + 1;
  let bits = 0;
  let buffer = 0;
  for (let i = 0; i < host.length; i++) {
    buffer = (buffer << 6) | HOST_CHARS.indexOf(host[i]);
    bits += 6;
    if (bits >= 8) { bits -= 8; alias[pos++] = (buffer >>> bits) & 255; }
  }
  if (bits > 0) alias[pos] = (buffer << (8 - bits)) & 255;
  return alias;
}
function aliasEndpoint(alias: Uint8Array): string {
  const start = LABEL.length + 1;
  if (decode(alias.slice(0, start)) === LABEL + '/') return decode(alias.slice(start));
  if (decode(alias.slice(0, start)) !== LABEL + '~') return '';
  const colon = alias.indexOf(58, start);
  if (colon <= start || colon > start + 5 || colon + 1 >= alias.length) return '';
  const size = alias[colon + 1];
  if (alias.length !== colon + 2 + Math.ceil(size * 6 / 8)) return '';
  let host = '';
  let bits = 0;
  let buffer = 0;
  for (let i = colon + 2; i < alias.length; i++) {
    buffer = (buffer << 8) | alias[i];
    bits += 8;
    while (bits >= 6 && host.length < size) {
      bits -= 6;
      host += HOST_CHARS.charAt((buffer >>> bits) & 63);
    }
  }
  const endpoint = host + ':' + decode(alias.slice(start, colon));
  if (!validRemoteAddress(endpoint)) return '';
  const canonical = computerAlias(endpoint);
  return canonical.length === alias.length && alias.every((v: number, i: number) => v === canonical[i]) ? endpoint : '';
}
function addressQuery(endpoint: string): Map<asset.Tag, asset.Value> {
  if (!validRemoteAddress(endpoint)) throw new Error('invalid_address');
  const attributes = new Map<asset.Tag, asset.Value>();
  attributes.set(asset.Tag.ALIAS, computerAlias(endpoint));
  return attributes;
}

// Page instances can be replaced while the vault is still writing. Order
// mutations within this process and let subsequent readers wait for them.
// Keep failures visible to callers without poisoning later reads or retries.
let vaultWrites: Promise<void> = Promise.resolve();
function mutateVault(work: () => Promise<void>): Promise<void> {
  const operation = vaultWrites.then(work);
  vaultWrites = operation.catch(() => {});
  return operation;
}

// A fresh attribute-only lookup also sees changes made by the other process.
export async function remoteComputers(): Promise<string[]> {
  await vaultWrites;
  const query = new Map<asset.Tag, asset.Value>();
  query.set(asset.Tag.DATA_LABEL_NORMAL_1, bytes(LABEL));
  query.set(asset.Tag.RETURN_TYPE, asset.ReturnType.ATTRIBUTES);
  try {
    const rows = await asset.query(query);
    return rows.map((row: Map<asset.Tag, asset.Value>) =>
      aliasEndpoint(row.get(asset.Tag.ALIAS) as Uint8Array)).filter(validRemoteAddress).sort();
  } catch (err) {
    if ((err as BusinessError).code === 24000002) return [];
    throw new Error('vault_unavailable');
  }
}

export async function saveComputer(pairing: RemotePairing, remember: boolean = true): Promise<void> {
  // Retain the legacy parameter for source compatibility. Always use secure memory.
  const record = parseRemoteQr(JSON.stringify(pairing));
  const attributes = addressQuery(record.endpoint);
  attributes.set(asset.Tag.DATA_LABEL_NORMAL_1, bytes(LABEL));
  attributes.set(asset.Tag.ACCESSIBILITY, asset.Accessibility.DEVICE_UNLOCKED);
  attributes.set(asset.Tag.CONFLICT_RESOLUTION, asset.ConflictResolution.OVERWRITE);
  await mutateVault(async (): Promise<void> => {
    attributes.set(asset.Tag.SECRET, await encodeRecord(record));
    await asset.add(attributes);
  });
}

export async function forgetComputer(endpoint: string): Promise<void> {
  await mutateVault(async (): Promise<void> => {
    try { await asset.remove(addressQuery(endpoint)); }
    catch (err) { if ((err as BusinessError).code !== 24000002) throw new Error('remove_failed'); }
  });
}

export async function savedPairing(endpoint: string): Promise<RemotePairing> {
  await vaultWrites;
  const query = addressQuery(endpoint);
  query.set(asset.Tag.RETURN_TYPE, asset.ReturnType.ALL);
  const row = (await asset.query(query))[0];
  const pairing = await decodeRecord(row.get(asset.Tag.SECRET) as Uint8Array);
  if (pairing.endpoint !== endpoint) throw new Error('address_changed');
  return pairing;
}

interface TextRequest { action: string; endpoint?: string; pin?: string; fingerprint?: string; deviceName?: string; text?: string; }
interface TextResult { connected?: boolean; ack?: boolean; rejected?: boolean; }
interface TextReply { ok: boolean; value: TextResult; error?: string; }
// Only known native categories may cross the UI boundary. Never echo a bridge payload.
function connectionCode(reason: string): string {
  switch (reason) {
    case 'invalid endpoint': return 'invalid_endpoint';
    case 'computer unavailable': case 'pairing timeout': return 'computer_unavailable';
    case 'certificate verification failed': return 'certificate_failed';
    case 'pairing rejected': return 'pairing_rejected';
    case 'text unsupported': return 'text_unsupported';
    default: return 'connection_failed';
  }
}
export function computerConnectionNotice(error: Error): string {
  switch (error.message) {
    case 'invalid_endpoint': return '需要局域网 IPv4 地址，请重新扫码';
    case 'computer_unavailable': return '电脑不可达，请检查局域网和电脑接收服务';
    case 'certificate_failed': return '证书校验失败，请核对电脑并重新扫码';
    case 'pairing_rejected': return '电脑拒绝配对，请检查授权或重新扫码';
    case 'text_unsupported': return '请检查电脑版本和文字输入授权';
    case 'invalid_pairing': case 'address_changed': case 'invalid_record': return '配对信息已失效，请重新扫码';
    default: return '连接失败 · 点按重连';
  }
}
async function invoke(args: TextRequest): Promise<TextResult> {
  let reply: TextReply;
  try { reply = JSON.parse(await nativeHost.invokeAsync('remote_text', JSON.stringify(args))); }
  catch (_) { throw new Error('remote_text_failed'); }
  if (!reply || reply.ok !== true || !reply.value) {
    throw new Error(args.action === 'connect' && reply ? connectionCode(reply.error || '') : 'remote_text_failed');
  }
  return reply.value;
}
let connectedEndpoint: string = '';
let connectedAliases: string[] = [];
let connectedFingerprint: string = '';
// The native transport owns a single connection. Invalidate send authority
// immediately, but serialize teardown behind any outstanding native connect.
let connectionRevision: number = 0;
let connectionQueue: Promise<void> | null = null;
let needsDisconnect: boolean = false;
function invalidateConnection(): number {
  connectedEndpoint = ''; connectedAliases = []; connectedFingerprint = '';
  return ++connectionRevision;
}
async function teardown(): Promise<void> {
  try { await invoke({ action: 'disconnect' }); }
  finally { needsDisconnect = false; }
}
function enqueueConnection(work: () => Promise<void>): Promise<void> {
  // Start immediately when idle so a page hide dispatches the native teardown
  // in the same turn; only a still-running connect defers the next one.
  const previous = connectionQueue;
  const operation = previous ? previous.then(work) : work();
  const tracked = operation.catch(() => {});
  connectionQueue = tracked;
  tracked.then(() => { if (connectionQueue === tracked) connectionQueue = null; });
  return operation;
}
export async function connectComputer(pairing: RemotePairing): Promise<void> {
  const validated = parseRemoteQr(JSON.stringify(pairing));
  const revision = invalidateConnection();
  return enqueueConnection(() => connectCurrent(pairing, validated, revision));
}
async function connectCurrent(pairing: RemotePairing, validated: RemotePairing, revision: number): Promise<void> {
  if (revision !== connectionRevision) throw new Error('connection_superseded');
  if (needsDisconnect) await teardown();
  const endpoints = [validated.endpoint, ...(validated.endpoints || [])].filter(
    (endpoint: string, index: number, all: string[]) => all.indexOf(endpoint) === index);
  let failure = 'connection_failed';
  for (const endpoint of endpoints) {
    if (revision !== connectionRevision) throw new Error('connection_superseded');
    try {
      // A superseded attempt can still establish a native connection before it returns.
      needsDisconnect = true;
      const result = await invoke({ action: 'connect', endpoint: endpoint, pin: validated.pair_code,
        fingerprint: validated.cert_sha256 || '', deviceName: 'Harmony' });
      if (revision !== connectionRevision) throw new Error('connection_superseded');
      if (result.connected !== true) throw new Error('connection_failed');
      connectedEndpoint = endpoint;
      connectedAliases = endpoints;
      connectedFingerprint = validated.cert_sha256 || '';
      pairing.endpoint = endpoint;
      pairing.endpoints = endpoints;
      // A longer fallback can push the record over the QR read-back limit.
      // The primary is already stored separately and prepended on reconnect.
      if (JSON.stringify(pairing).length > 4096) {
        pairing.endpoints = endpoints.filter((address: string) => address !== endpoint);
      }
      return;
    } catch (error) {
      const code = (error as Error).message;
      if (code !== 'invalid_endpoint' || failure === 'connection_failed') failure = code;
      // Retry only teardown, never a text send. Do not open another endpoint
      // while the native connection may still belong to the previous one.
      if (revision !== connectionRevision) throw new Error('connection_superseded');
      try { await teardown(); }
      catch (_) { await teardown(); }
      if (revision !== connectionRevision) throw new Error('connection_superseded');
      // Alternate addresses cannot repair a rejected PIN or missing capability.
      if (code === 'pairing_rejected' || code === 'text_unsupported') break;
    }
  }
  throw new Error(failure);
}
function boundComputer(endpoint: string, fingerprint: string): boolean {
  return connectedEndpoint !== '' && connectedAliases.includes(endpoint) && connectedFingerprint === fingerprint.toLowerCase();
}
// Probe the actual fallback address, not the saved alias. A stale completion
// must never revoke a newer connection, even to the same target.
export async function computerConnected(endpoint: string, fingerprint: string): Promise<boolean> {
  if (!boundComputer(endpoint, fingerprint)) return false;
  const revision = connectionRevision;
  try {
    const result = await invoke({ action: 'status', endpoint: connectedEndpoint, fingerprint: connectedFingerprint });
    if (revision !== connectionRevision) return false;
    if (result.connected === true) return true;
  } catch (_) { /* A missing status is not proof of a live target. */ }
  if (revision === connectionRevision) await disconnectComputer().catch(() => {});
  return false;
}
export function validComputerDraft(text: string): boolean {
  return !/[\x00-\x1f\x7f-\x9f\u2028\u2029]/.test(text) && bytes(text).length <= 4096;
}
export function validComputerText(text: string): boolean {
  return (text === ' ' || text.trim().length > 0) && validComputerDraft(text);
}
export async function sendComputerText(text: string, endpoint: string, fingerprint: string): Promise<void> {
  if (!validComputerText(text)) throw new Error('invalid_text');
  await sendComputerOperation(endpoint, fingerprint, text);
}
export async function sendComputerBackspace(endpoint: string, fingerprint: string): Promise<void> {
  await sendComputerOperation(endpoint, fingerprint);
}
async function sendComputerOperation(endpoint: string, fingerprint: string, text?: string): Promise<void> {
  if (!boundComputer(endpoint, fingerprint)) throw new Error('changed_device');
  const revision = connectionRevision;
  try {
    const result = text === undefined ?
      await invoke({ action: 'backspace', endpoint: connectedEndpoint, fingerprint: connectedFingerprint }) :
      await invoke({ action: 'send', endpoint: connectedEndpoint, fingerprint: connectedFingerprint, text: text });
    if (revision !== connectionRevision) throw new Error('connection_superseded');
    if (result.ack === true && (result.rejected === undefined || result.rejected === false)) return;
    if (result.ack !== false || result.rejected !== true) throw new Error('missing_ack');
  } catch (error) {
    if (revision === connectionRevision) await disconnectComputer().catch(() => {});
    if (error instanceof Error && error.message === 'connection_superseded') throw error;
    throw new Error('missing_ack');
  }
  // A verified negative ACK refuses this operation, not the connection.
  throw new Error('computer_rejected');
}
export async function disconnectComputer(): Promise<void> {
  invalidateConnection();
  return enqueueConnection(teardown);
}
