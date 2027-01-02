import { Api } from './Api';

export const SYNC_CONSENT: string = 'encrypted-full-snapshot-v2';
export interface SyncAccount { githubId: string; login: string; }
export interface SyncFailure { code: string; retryAfterSeconds?: number | null; }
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
  lastError?: SyncFailure | null;
  recoveryRequired?: boolean;
}
export interface EnablePreparation { nextStep: string; status: EncryptedStatus; }
export interface SyncChoice { id: string; side: string; }
interface ConsentScope { serviceOrigin: string; accountId: string | null; vaultId: string | null; }
interface PrepareInput { consentVersion: string; expectedScope: ConsentScope; }
export interface SyncConflict { id: string; kind: string; reason: string; }
export interface SyncPreview { previewId: string; conflicts: SyncConflict[]; }
interface PreviewReply { ok: boolean; value: SyncPreview; error?: string; }
interface StatusReply { ok: boolean; value: EncryptedStatus; error?: string; }
interface PrepareReply { ok: boolean; value: EnablePreparation; error?: string; }

/** No password or custom server token is persisted by the UI or put in logs. */
export class EncryptedSync {
  static failure(error: string = ''): Error {
    const reason = error.replace(/^Error: /, '').replace(/^e2ee:/, '');
    let message: string = '同步操作失败，请重试';
    switch (reason) {
      case 'weak_password': message = '密码强度不足：至少 12 位，避免常见密码、连续或重复字符'; break;
      case 'password_confirmation_mismatch': message = '两次同步密码不一致'; break;
      case 'invalid_password_or_ciphertext': message = '同步密码不正确，云端数据未更改'; break;
      case 'sign_in_required': message = '同步服务授权已失效，请重新登录账户'; break;
      case 'account_changed': message = '账户或服务器已变化，请关闭密码框后重新开启'; break;
      case 'transport_failed': message = '无法连接同步服务器，请检查网络与服务器地址'; break;
      case 'invalid_response': message = '同步服务器协议或 GitHub OAuth 应用配置不匹配'; break;
      case 'service_unavailable': message = '此服务器未开放加密同步服务，请检查服务器地址'; break;
      case 'revision_conflict': message = '云端版本已变化，请刷新后重新审阅'; break;
      case 'stale_preview': message = '恢复预览已过期，请关闭弹窗后重新开启同步并审阅'; break;
      case 'secure_storage_denied': message = '无法访问系统密钥库，请解锁设备后重试'; break;
      case 'recovery_required': message = '本机加密存储需要恢复，请勿清除应用数据'; break;
      case 'sync_restore_rolled_back': message = '云端恢复未通过完整性校验，已安全还原本机数据。请重新审阅后再试'; break;
      case 'restore_review_required': message = '请先审阅并确认云端恢复'; break;
      case 'busy': message = '同步操作正在进行，请稍后重试'; break;
      case 'rate_limited': message = '同步请求过于频繁，请稍后重试'; break;
    }
    // Show only bounded protocol identifiers, never arbitrary native messages.
    return new Error(message + (/^[a-z_]{1,80}$/.test(reason) ? '（' + reason + '）' : ''));
  }
  static async status(command: string = 'cloud_sync_e2ee_status', args: string = '{}'): Promise<EncryptedStatus> {
    const reply = JSON.parse(await Api.raw(command, args)) as StatusReply;
    if (!reply.ok) throw EncryptedSync.failure(reply.error);
    return reply.value;
  }
  static async preview(revision: string): Promise<SyncPreview> {
    const reply = JSON.parse(await Api.raw('cloud_sync_e2ee_preview_restore', JSON.stringify({ observedRevision: revision }))) as PreviewReply;
    if (!reply.ok) throw EncryptedSync.failure(reply.error);
    return reply.value;
  }
  static async prepare(status: EncryptedStatus): Promise<EnablePreparation> {
    const input: PrepareInput = {
      consentVersion: SYNC_CONSENT,
      expectedScope: { serviceOrigin: status.serviceOrigin, accountId: status.account?.githubId ?? null, vaultId: status.vaultId }
    };
    const reply = JSON.parse(await Api.raw('cloud_sync_e2ee_prepare_enable', JSON.stringify(input))) as PrepareReply;
    if (!reply.ok) throw EncryptedSync.failure(reply.error);
    return reply.value;
  }
}
