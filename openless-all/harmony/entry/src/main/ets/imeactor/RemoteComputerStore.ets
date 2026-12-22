import { asset } from '@kit.AssetStoreKit';
import { util } from '@kit.ArkTS';
import { BusinessError } from '@kit.BasicServicesKit';
import nativeHost from 'libopenless_harmony.so';
import type { RemotePairing } from './HarmonyRemoteMicrophone';

export function validRemoteAddress(value: string): boolean {
  if (typeof value !== 'string' || !/^\d{1,3}(\.\d{1,3}){3}:\d{1,5}$/.test(value)) return false;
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
    let endpoint = parts[0];
    if (!validRemoteAddress(endpoint)) {
      const port = endpoint.slice(endpoint.lastIndexOf(':') + 1);
      for (const ip of (fields.get('ips') || '').split(',')) {
        if (validRemoteAddress(ip + ':' + port)) { endpoint = ip + ':' + port; break; }
      }
    }
    pairing = { endpoint: endpoint, pair_code: fields.get('pin') || '', cert_sha256: fields.get('fp') };
  } else {
    pairing = JSON.parse(raw);
  }
  if (!validRemoteAddress(pairing.endpoint) || typeof pairing.pair_code !== 'string' ||
    !/^\d{6}$/.test(pairing.pair_code) || typeof pairing.cert_sha256 !== 'string' ||
    !/^[a-fA-F0-9]{64}$/.test(pairing.cert_sha256)) throw new Error('invalid_pairing');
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

export async function saveComputer(pairing: RemotePairing, remember: boolean): Promise<void> {
  const attributes = addressQuery(pairing.endpoint);
  // Without opt-in only the public address is recorded, not the scan payload.
  const record: RemotePairing = { endpoint: pairing.endpoint, pair_code: remember ? pairing.pair_code : '',
    cert_sha256: remember ? pairing.cert_sha256 : undefined };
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
export async function connectComputer(pairing: RemotePairing): Promise<void> {
  if (!pairing.cert_sha256) throw new Error('missing_fingerprint');
  const result = await invoke({ action: 'connect', endpoint: pairing.endpoint, pin: pairing.pair_code,
    fingerprint: pairing.cert_sha256.toLowerCase(), deviceName: 'Harmony' });
  if (result.connected !== true) throw new Error('connection_failed');
}
export function validComputerText(text: string): boolean {
  return text.trim().length > 0 && !/[\x00-\x1f\x7f-\x9f\u2028\u2029]/.test(text) && bytes(text).length <= 4096;
}
export async function sendComputerText(text: string, endpoint: string, fingerprint: string): Promise<void> {
  if (!validComputerText(text)) throw new Error('invalid_text');
  if ((await invoke({ action: 'send', endpoint: endpoint, fingerprint: fingerprint.toLowerCase(), text: text })).ack !== true) throw new Error('missing_ack');
}
export async function disconnectComputer(): Promise<void> { await invoke({ action: 'disconnect' }); }
