import { asset } from '@kit.AssetStoreKit';
import { util } from '@kit.ArkTS';
import { BusinessError } from '@kit.BasicServicesKit';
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
  pairing.cert_sha256 = pairing.cert_sha256.toLowerCase();
  return pairing;
}

// Same DEVICE_UNLOCKED boundary as CredentialVault, but a separate label:
// never hydrate IME-only secrets into the general-purpose credential bridge.
const LABEL = 'openless.remote.computer.v1';
function bytes(text: string): Uint8Array { return new util.TextEncoder().encodeInto(text); }
function decode(value: Uint8Array): string { return util.TextDecoder.create('utf-8').decodeWithStream(value); }
function addressQuery(endpoint: string): Map<asset.Tag, asset.Value> {
  if (!validRemoteAddress(endpoint)) throw new Error('invalid_address');
  const attributes = new Map<asset.Tag, asset.Value>();
  attributes.set(asset.Tag.ALIAS, bytes(LABEL + '/' + endpoint));
  return attributes;
}

// A fresh attribute-only lookup also sees changes made by the other process.
export async function remoteComputers(): Promise<string[]> {
  const query = new Map<asset.Tag, asset.Value>();
  query.set(asset.Tag.DATA_LABEL_NORMAL_1, bytes(LABEL));
  query.set(asset.Tag.RETURN_TYPE, asset.ReturnType.ATTRIBUTES);
  try {
    const rows = await asset.query(query);
    return rows.map((row: Map<asset.Tag, asset.Value>) =>
      decode(row.get(asset.Tag.ALIAS) as Uint8Array).slice(LABEL.length + 1)).filter(validRemoteAddress).sort();
  } catch (err) {
    if ((err as BusinessError).code === 24000002) return [];
    throw new Error('vault_unavailable');
  }
}

export async function saveComputer(pairing: RemotePairing, remember: boolean = true): Promise<void> {
  // Retain the legacy parameter for source compatibility. Always use secure memory.
  const record = parseRemoteQr(JSON.stringify(pairing));
  const attributes = addressQuery(record.endpoint);
  attributes.set(asset.Tag.SECRET, bytes(JSON.stringify(record)));
  attributes.set(asset.Tag.DATA_LABEL_NORMAL_1, bytes(LABEL));
  attributes.set(asset.Tag.ACCESSIBILITY, asset.Accessibility.DEVICE_UNLOCKED);
  attributes.set(asset.Tag.CONFLICT_RESOLUTION, asset.ConflictResolution.OVERWRITE);
  await asset.add(attributes);
}

export async function forgetComputer(endpoint: string): Promise<void> {
  try { await asset.remove(addressQuery(endpoint)); }
  catch (err) { if ((err as BusinessError).code !== 24000002) throw new Error('remove_failed'); }
}

export async function savedPairing(endpoint: string): Promise<RemotePairing> {
  const query = addressQuery(endpoint);
  query.set(asset.Tag.RETURN_TYPE, asset.ReturnType.ALL);
  const row = (await asset.query(query))[0];
  const pairing = parseRemoteQr(decode(row.get(asset.Tag.SECRET) as Uint8Array));
  if (pairing.endpoint !== endpoint) throw new Error('address_changed');
  return pairing;
}

interface TextRequest { action: string; endpoint?: string; pin?: string; fingerprint?: string; deviceName?: string; text?: string; }
interface TextResult { connected?: boolean; ack?: boolean; }
interface TextReply { ok: boolean; value: TextResult; }
async function invoke(args: TextRequest): Promise<TextResult> {
  const reply: TextReply = JSON.parse(await nativeHost.invokeAsync('remote_text', JSON.stringify(args)));
  if (!reply.ok) throw new Error('remote_text_failed');
  return reply.value;
}
let connectedEndpoint: string = '';
let connectedAliases: string[] = [];
let connectedFingerprint: string = '';
export async function connectComputer(pairing: RemotePairing): Promise<void> {
  const validated = parseRemoteQr(JSON.stringify(pairing));
  const endpoints = [validated.endpoint, ...(validated.endpoints || [])].filter(
    (endpoint: string, index: number, all: string[]) => all.indexOf(endpoint) === index);
  for (const endpoint of endpoints) {
    try {
      const result = await invoke({ action: 'connect', endpoint: endpoint, pin: validated.pair_code,
        fingerprint: validated.cert_sha256 || '', deviceName: 'Harmony' });
      if (result.connected !== true) throw new Error('connection_failed');
      connectedEndpoint = endpoint;
      connectedAliases = endpoints;
      connectedFingerprint = validated.cert_sha256 || '';
      pairing.endpoint = endpoint;
      pairing.endpoints = endpoints;
      return;
    } catch (_) {
      // Retry only teardown, never a text send. Do not open another endpoint
      // while the native connection may still belong to the previous one.
      try { await disconnectComputer(); }
      catch (_) { await disconnectComputer(); }
    }
  }
  throw new Error('connection_failed');
}
export function validComputerText(text: string): boolean {
  return text.trim().length > 0 && !/[\x00-\x1f\x7f-\x9f\u2028\u2029]/.test(text) && bytes(text).length <= 4096;
}
export async function sendComputerText(text: string, endpoint: string, fingerprint: string): Promise<void> {
  if (!validComputerText(text)) throw new Error('invalid_text');
  if (!connectedAliases.includes(endpoint) || fingerprint.toLowerCase() !== connectedFingerprint) throw new Error('changed_device');
  if ((await invoke({ action: 'send', endpoint: connectedEndpoint, fingerprint: fingerprint.toLowerCase(), text: text })).ack !== true) throw new Error('missing_ack');
}
export async function disconnectComputer(): Promise<void> {
  connectedEndpoint = ''; connectedAliases = []; connectedFingerprint = '';
  await invoke({ action: 'disconnect' });
}
