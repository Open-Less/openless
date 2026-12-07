import { Api } from './Api';

export const SYNC_CONSENT: string = 'encrypted-full-snapshot-v2';
export interface SyncAccount { githubId: string; login: string; }
export interface EncryptedStatus {
  enabled: boolean;
  authState: string;
  keyState: string;
  syncState: string;
  serviceOrigin: string;
  account: SyncAccount | null;
  vaultId: string | null;
  remoteRevision: string | null;
  hasCloudSnapshot: boolean | null;
  lastSuccessfulSyncAt: string | null;
}
export interface EnablePreparation { nextStep: string; status: EncryptedStatus; }
export interface SyncChoice { id: string; side: string; }
interface ConsentScope { serviceOrigin: string; accountId: string | null; vaultId: string | null; }
interface PrepareInput { consentVersion: string; expectedScope: ConsentScope; }
export interface SyncConflict { id: string; kind: string; reason: string; }
export interface SyncPreview { previewId: string; conflicts: SyncConflict[]; }
interface PreviewReply { ok: boolean; value: SyncPreview; }
interface StatusReply { ok: boolean; value: EncryptedStatus; }
interface PrepareReply { ok: boolean; value: EnablePreparation; }

/** No password or custom server token is persisted by the UI or put in logs. */
export class EncryptedSync {
  static async status(command: string = 'cloud_sync_e2ee_status', args: string = '{}'): Promise<EncryptedStatus> {
    const reply = JSON.parse(await Api.raw(command, args)) as StatusReply;
    if (!reply.ok) throw new Error('同步操作失败，请检查网络、登录状态或同步密码后重试');
    return reply.value;
  }
  static async preview(revision: string): Promise<SyncPreview> {
    const reply = JSON.parse(await Api.raw('cloud_sync_e2ee_preview_restore', JSON.stringify({ observedRevision: revision }))) as PreviewReply;
    if (!reply.ok) throw new Error('无法预览云端数据，请重试');
    return reply.value;
  }
  static async prepare(status: EncryptedStatus): Promise<EnablePreparation> {
    const input: PrepareInput = {
      consentVersion: SYNC_CONSENT,
      expectedScope: { serviceOrigin: status.serviceOrigin, accountId: status.account?.githubId ?? null, vaultId: status.vaultId }
    };
    const reply = JSON.parse(await Api.raw('cloud_sync_e2ee_prepare_enable', JSON.stringify(input))) as PrepareReply;
    if (!reply.ok) throw new Error('无法准备加密同步，请检查服务器与登录状态');
    return reply.value;
  }
}
