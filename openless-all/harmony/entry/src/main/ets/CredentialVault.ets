import { asset } from '@kit.AssetStoreKit';
import { util } from '@kit.ArkTS';
import { BusinessError } from '@kit.BasicServicesKit';
import nativeHost from 'libopenless_harmony.so';

interface CredentialRecord { account: string; provider?: string | null; value?: string | null; }
interface VaultReply { ok: boolean; value: CredentialRecord[]; }
interface ReadyReply { ok: boolean; error?: string; }

/** Flush native key writes before reporting startup complete. Never log secrets. */
async function flushStartupKeys(): Promise<void> {
  const changes = JSON.parse(await nativeHost.invokeAsync('__credential_writes', '{}')) as VaultReply;
  if (!changes.ok) throw new Error('加密密钥持久化队列读取失败');
  for (const record of changes.value) {
    const alias = new util.TextEncoder().encodeInto(JSON.stringify({ account: record.account, provider: record.provider ?? undefined }));
    const attributes = new Map<asset.Tag, asset.Value>();
    attributes.set(asset.Tag.ALIAS, alias);
    if (record.value) {
      attributes.set(asset.Tag.SECRET, new util.TextEncoder().encodeInto(record.value));
      attributes.set(asset.Tag.DATA_LABEL_NORMAL_1, new util.TextEncoder().encodeInto('openless.credentials'));
      attributes.set(asset.Tag.ACCESSIBILITY, asset.Accessibility.DEVICE_UNLOCKED);
      attributes.set(asset.Tag.CONFLICT_RESOLUTION, asset.ConflictResolution.OVERWRITE);
      await asset.add(attributes);
    } else {
      try { await asset.remove(attributes); }
      catch (error) { if ((error as BusinessError).code !== 24000002) throw new Error('加密密钥移除失败'); }
    }
  }
  if (changes.value.length > 0) {
    const result = JSON.parse(await nativeHost.invokeAsync('__ack_credential_writes', JSON.stringify({ records: changes.value }))) as ReadyReply;
    if (!result.ok) {
      console.error(`[OpenLess Vault] credential write ack failed: ${result.error || '加密密钥持久化确认失败'}`);
      throw new Error(result.error || '加密密钥持久化确认失败');
    }
  }
}

export async function restoreHarmonyCredentials(): Promise<number> {
  let restored: number = 0;
  try {
    const query = new Map<asset.Tag, asset.Value>();
    query.set(asset.Tag.DATA_LABEL_NORMAL_1, new util.TextEncoder().encodeInto('openless.credentials'));
    query.set(asset.Tag.RETURN_TYPE, asset.ReturnType.ATTRIBUTES);
    const records = await asset.query(query);
    for (const record of records) {
      const args: CredentialRecord = JSON.parse(util.TextDecoder.create('utf-8').decodeWithStream(record.get(asset.Tag.ALIAS) as Uint8Array));
      const secretQuery = new Map<asset.Tag, asset.Value>();
      secretQuery.set(asset.Tag.ALIAS, record.get(asset.Tag.ALIAS) as Uint8Array);
      secretQuery.set(asset.Tag.RETURN_TYPE, asset.ReturnType.ALL);
      const secrets = await asset.query(secretQuery);
      args.value = util.TextDecoder.create('utf-8').decodeWithStream(secrets[0].get(asset.Tag.SECRET) as Uint8Array);
      const wire = await nativeHost.invokeAsync('__hydrate_credential', JSON.stringify(args));
      const result: ReadyReply = JSON.parse(wire) as ReadyReply;
      if (!result.ok) {
        console.error(`[OpenLess Vault] credential hydrate failed: ${result.error || '凭据恢复失败'}`);
        throw new Error(result.error || '凭据恢复失败');
      }
      restored++;
    }
  } catch (error) {
    // Preserve a real Rust/native error already wrapped above instead of
    // flattening it into the generic credential-restore message.
    if (error instanceof Error) throw error;
    if ((error as BusinessError).code !== 24000002) throw new Error('安全凭据恢复失败');
  }
  // E2EE local wrapping keys MUST be hydrated before Core reads its journals.
  const ready = JSON.parse(await nativeHost.invokeAsync('__credentials_ready', '{}')) as ReadyReply;
  if (!ready.ok) {
    const reason: string = ready.error || '';
    // Legacy Harmony backends start Core during openless_init() and have no
    // readiness command; treating that legacy response as fatal red-screened
    // the whole main window. Current backends still require an ok reply.
    if (reason === 'HarmonyOS command not implemented: __credentials_ready') {
      console.warn('[OpenLess Vault] legacy backend already initialized without __credentials_ready');
    } else {
      console.error(`[OpenLess Vault] credentials_ready failed: ${reason || '加密同步后端恢复失败'}`);
      throw new Error(reason || '加密同步后端恢复失败');
    }
  }
  await flushStartupKeys();
  console.info('[OpenLess Vault] secure credentials restored');
  return restored;
}
