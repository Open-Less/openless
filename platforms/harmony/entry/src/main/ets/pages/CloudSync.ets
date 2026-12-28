import { window } from '@kit.ArkUI';
import { common } from '@kit.AbilityKit';
import { HarmonyApi } from '../HarmonyApi';
import { mainSync, SyncStatus } from '../SyncRuntime';

interface Reply { ok: boolean; value: Object; error?: string; }
interface Flow { flowId: string; userCode: string; verificationUri: string; expiresInSecs: number; intervalSecs: number; }
interface Poll { kind: string; }
interface Auth { signedIn: boolean; }
interface Created { recoveryPhrase: string; status: SyncStatus; }
interface Pair { requestJson: string; deviceFingerprint: string; }
interface Conflict { conflictId: string; scope: string; reviewedVersions: (string | null)[]; }
interface Args {
  flowId?: string; url?: string; username?: string; password?: string; scopes?: string[];
  passphrase?: string | null; old?: string | null; new?: string | null;
  vaultAddress?: string; remotePin?: string; requestJson?: string; verifiedFingerprint?: string;
  receiptJson?: string | null; recoveryPhrase?: string; deviceFingerprint?: string;
  conflictId?: string; reviewedVersions?: (string | null)[]; choice?: string | null;
  clearLocalSyncStateOnly?: boolean; quarantineId?: string;
}
interface Quarantine { quarantineId: string; canInspectJournal: boolean; }
interface LocalReport { kind: string; canRetryRecovery: boolean; canQuarantine: boolean;
  canAcceptQuarantinedLocal: boolean; activeQuarantine?: Quarantine; }

function explain(code?: string): string {
  switch (code) {
    case 'sign_in_required': return '请先登录 GitHub';
    case 'account_changed': return '当前 GitHub 账号与原同步库不一致，请切回原账号或先断开';
    case 'dav_access_denied': return '请检查 WebDAV 用户名、密码或令牌权限';
    case 'wrong_passphrase': case 'unlock_required': return '请核对本机口令后解锁';
    case 'invalid_passphrase': return '口令长度应为 12–512 字节';
    case 'invalid_recovery_phrase': return '请核对离线恢复词';
    case 'busy': case 'runtime_busy': case 'revision_conflict': return '内容有变化，请重新核对后再试';
    case 'rollback_detected': case 'vault_missing': case 'integrity_failed': case 'recovery_required':
      return '请暂停写入，用可信设备核对资料库';
    case 'device_revoked': return '设备已撤销，请重新加入';
    case 'strong_etag_required': return '请检查 WebDAV 是否支持强 ETag';
    case 'secure_storage_denied': case 'local_storage_unavailable': return '请检查本机存储和系统密钥';
    case 'recovery_without_anchor': return '缺少回执，首次恢复无法识别服务器返回的旧版本';
    case 'session_revocation_unconfirmed': return '本机已断开，远端会话撤销尚未确认';
    default: return '操作未完成，请检查配置或网络后重试';
  }
}

@Component
export struct CloudSync {
  api: HarmonyApi = new HarmonyApi();
  closePanel: () => void = () => {};
  @State private summary: string = '';
  @State private message: string = '';
  @State private address: string = '';
  @State private pin: string = '';
  @State private history: boolean = false;
  @State private credentials: boolean = false;
  @State private password: string = '';
  @State private pass: string = '';
  @State private updated: string = '';
  @State private phrase: string = '';
  @State private digits: string = '';
  @State private output: string = '';
  @State private devices: string[] = [];
  @State private conflicts: Conflict[] = [];
  @State private busy: boolean = false;
  @State private report?: LocalReport;
  private url: string = '';
  private username: string = '';
  private request: string = '';
  private verified: string = '';
  private receipt: string = '';
  private source: string = '';
  private anchor: string = '';
  private flow: string = '';
  private reauthNeeded: boolean = false;
  private timer?: number;
  private epoch: number = 0;
  private initial: boolean = true;
  private active: boolean = false;
  private privacy?: window.Window;
  private alreadyPrivate: boolean = false;

  aboutToAppear(): void {
    this.active = true;
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    window.getLastWindow(context).then(async (win: window.Window) => {
      if (!this.active) return;
      this.alreadyPrivate = win.getWindowProperties().isPrivacyMode;
      if (!this.alreadyPrivate) await win.setWindowPrivacyMode(true);
      if (!this.active) {
        if (!this.alreadyPrivate) await win.setWindowPrivacyMode(false);
        return;
      }
      this.privacy = win;
    }).catch(() => { this.message = '无法保护屏幕，暂不能创建资料库'; });
    mainSync.onChange = (type: string, value: SyncStatus | number) => {
      if (type === 'sync_state_changed') this.applyStatus(value as SyncStatus);
      if (type === 'sync_conflicts_changed') this.conflicts = [];
    };
    this.refresh();
  }
  aboutToDisappear(): void {
    this.active = false;
    this.cancelLogin();
    mainSync.onChange = undefined;
    if (!this.alreadyPrivate) this.privacy?.setWindowPrivacyMode(false).catch(() => {});
    this.phrase = ''; this.pass = ''; this.password = ''; this.updated = ''; this.digits = '';
    this.output = ''; this.conflicts = [];
  }

  private applyStatus(s: SyncStatus): void {
    this.summary = s.mode + ' · ' + s.state + ' · 待同步 ' + s.pendingChanges + ' · 冲突 ' + s.conflictCount;
    if (s.errorCode) this.summary += '\n' + explain(s.errorCode);
    if (s.warningCode) this.message = explain(s.warningCode);
    this.address = s.vaultAddress || '';
    this.pin = s.remotePin || '';
    if (this.initial) {
      this.history = s.scopes.includes('History');
      this.credentials = s.scopes.includes('Credentials');
      this.initial = false;
    }
    if (s.state === 'Locked' || s.mode === 'Disabled' || s.state === 'Revoked') {
      this.conflicts = []; this.output = ''; this.devices = [];
    }
  }

  private async refresh(): Promise<void> {
    try {
      const reply: Reply = JSON.parse(await this.api.cloud('syncStatus', '{}'));
      if (reply.ok && this.active) this.applyStatus(reply.value as SyncStatus);
    } catch (_) { this.message = '暂时无法读取状态'; }
  }

  private async command(name: string, args: Args = {}): Promise<Object | undefined> {
    const interrupt = name === 'syncCancel';
    if (this.busy && !interrupt) return undefined;
    if (!interrupt) this.busy = true;
    try {
      const reply: Reply = JSON.parse(await this.api.cloud(name, JSON.stringify(args)));
      if (!reply.ok) {
        if (reply.error === 'sign_in_required') this.reauthNeeded = true;
        this.message = explain(reply.error);
        return undefined;
      }
      this.message = '已完成';
      return reply.value;
    } catch (_) { this.message = explain(); return undefined; }
    finally {
      if (!interrupt) this.busy = false;
      this.refresh();
    }
  }

  private cancelLogin(): void {
    this.epoch++;
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.timer = undefined;
    if (this.flow) {
      const args: Args = { flowId: this.flow };
      this.api.cloud('githubCancelDeviceFlow', JSON.stringify(args)).catch(() => {});
      this.flow = '';
    }
  }
  private async login(): Promise<void> {
    this.cancelLogin();
    const epoch = this.epoch;
    if (!this.reauthNeeded) {
      const auth = await this.command('githubAuthStatus') as Auth;
      if (!auth || this.epoch !== epoch) return;
      if (auth.signedIn) { this.message = '已登录，请选择官方 WebDAV'; return; }
    }
    const flow = await this.command('githubStartDeviceFlow') as Flow;
    if (!flow) return;
    this.flow = flow.flowId;
    if (epoch !== this.epoch) { this.cancelLogin(); return; }
    this.message = 'GitHub 验证码 ' + flow.userCode;
    const expires = Date.now() + flow.expiresInSecs * 1000;
    const interval = Math.max(1, flow.intervalSecs) * 1000;
    this.timer = setTimeout(() => { this.poll(flow, epoch, expires, interval); }, interval);
    if (flow.verificationUri.startsWith('https://')) this.api.openExternal(flow.verificationUri).catch(() => {});
  }
  private async poll(flow: Flow, epoch: number, expires: number, interval: number): Promise<void> {
    if (this.epoch !== epoch) return;
    if (Date.now() >= expires) { this.cancelLogin(); this.message = '验证码过期，请重新登录'; return; }
    if (this.busy) { this.timer = setTimeout(() => { this.poll(flow, epoch, expires, interval); }, interval); return; }
    const result = await this.command('githubPollDeviceFlow', { flowId: flow.flowId }) as Poll;
    if (epoch !== this.epoch) return;
    if (result?.kind === 'authorized') { this.reauthNeeded = false; this.message = '已登录，请选择官方 WebDAV'; this.flow = ''; return; }
    if (result?.kind !== 'pending' && result?.kind !== 'slowDown') { this.cancelLogin(); this.message = '登录未完成'; return; }
    const delay = interval + (result.kind === 'slowDown' ? 5000 : 0);
    this.message = 'GitHub 验证码 ' + flow.userCode;
    this.timer = setTimeout(() => { this.poll(flow, epoch, expires, delay); }, delay);
  }

  private scopes(): string[] {
    const selected = ['Core'];
    if (this.history) selected.push('History');
    if (this.credentials) selected.push('Credentials');
    return selected;
  }
  private takePass(): string | null {
    const value = this.pass;
    this.pass = '';
    return value || null;
  }
  private async create(): Promise<void> {
    if (!this.privacy) { this.message = '请等待屏幕保护就绪'; return; }
    const created = await this.command('syncCreateVault', { passphrase: this.takePass() }) as Created;
    if (created) { this.phrase = created.recoveryPhrase; this.applyStatus(created.status); }
  }
  private async pair(): Promise<void> {
    const pair = await this.command('syncPairingRequest', { vaultAddress: this.source, remotePin: this.anchor }) as Pair;
    if (pair) this.output = pair.deviceFingerprint + '\n\n' + pair.requestJson;
  }
  private confirm(message: string, task: () => void): void {
    AlertDialog.show({ message: message, primaryButton: { value: '取消', action: () => {} },
      secondaryButton: { value: '确认', action: task } });
  }
  private async review(): Promise<void> {
    this.conflicts = await this.command('syncListConflicts') as Conflict[] || [];
  }
  private async resolve(row: Conflict, choice: string | null): Promise<void> {
    await this.command('syncResolveConflict', { conflictId: row.conflictId, reviewedVersions: row.reviewedVersions, choice: choice });
    this.conflicts = [];
    await this.review();
  }

  @Builder
  private account() {
    Text('同步范围').fontSize(20)
    Text('基础内容始终同步。关闭可选项会保留已有的云端副本。')
    Row() {
      Checkbox().select(this.history).onChange((v: boolean) => { this.history = v; })
      Text('历史与活动')
      Checkbox().select(this.credentials).onChange((v: boolean) => { this.credentials = v; })
      Text('渠道与密钥')
    }
    Button('应用同步范围').onClick(async () => {
      if (await this.command('syncSetScopes', { scopes: this.scopes() })) await this.command('syncNow');
    })
    Text('选择服务').fontSize(20)
    Row({ space: 8 }) {
      Button('GitHub 登录').onClick(() => { this.login(); })
      Button('取消登录').onClick(() => { this.cancelLogin(); })
    }
    Button('官方 WebDAV').onClick(() => { this.command('syncConfigureOfficial', { scopes: this.scopes() }); })
    TextInput({ placeholder: '自建 HTTPS WebDAV 父目录' }).onChange((v: string) => { this.url = v; })
    TextInput({ placeholder: '用户名，使用令牌时留空' }).onChange((v: string) => { this.username = v; })
    TextInput({ placeholder: '密码或令牌', text: this.password }).type(InputType.Password).onChange((v: string) => { this.password = v; })
    Row({ space: 8 }) {
      Button('测试连接').onClick(() => { this.command('syncProbeWebdav', { url: this.url, username: this.username, password: this.password }); })
      Button('使用自建服务').onClick(async () => {
        if (await this.command('syncConfigureCustomWebdav', { url: this.url, username: this.username, password: this.password, scopes: this.scopes() })) this.password = '';
      })
    }
  }

  @Builder
  private vault() {
    Text('资料库与本机保护').fontSize(20)
    TextInput({ placeholder: '本机口令，可选，12–512 字节', text: this.pass }).type(InputType.Password).onChange((v: string) => { this.pass = v; })
    Row({ space: 8 }) {
      Button('创建资料库').onClick(() => { this.create(); })
      Button('解锁').onClick(() => { this.command('syncUnlock', { passphrase: this.takePass() || '' }); })
      Button('锁定').onClick(() => { this.command('syncLock'); })
    }
    TextInput({ placeholder: '新口令，留空移除额外口令', text: this.updated }).type(InputType.Password).onChange((v: string) => { this.updated = v; })
    Button('修改口令').onClick(() => {
      this.command('syncChangeLocalPassphrase', { old: this.takePass(), new: this.updated || null }); this.updated = '';
    })
    Text('配对与批准').fontSize(20)
    if (this.address) {
      Text('资料库地址')
      Text(this.address).copyOption(CopyOptions.LocalDevice)
      Text('可信记录')
      Text(this.pin).copyOption(CopyOptions.LocalDevice)
    }
    TextInput({ placeholder: '可信设备提供的库地址' }).onChange((v: string) => { this.source = v; })
    TextInput({ placeholder: '可信记录原始 JSON' }).onChange((v: string) => { this.anchor = v; })
    Button('生成配对请求').onClick(() => { this.pair(); })
    TextInput({ placeholder: '新设备请求 JSON' }).onChange((v: string) => { this.request = v; })
    TextInput({ placeholder: '独立核对后输入完整指纹' }).onChange((v: string) => { this.verified = v; })
    Button('批准设备').onClick(async () => {
      this.output = await this.command('syncApproveDevice', { requestJson: this.request, verifiedFingerprint: this.verified }) as string || '';
    })
    if (this.output) { Text(this.output).copyOption(CopyOptions.LocalDevice) }
    TextInput({ placeholder: '签名回执原始 JSON' }).onChange((v: string) => { this.receipt = v; })
    Button('凭回执加入').onClick(() => { this.command('syncEnrollDevice', { receiptJson: this.receipt, passphrase: this.takePass() }); })
    Text('用离线恢复词恢复').fontSize(20)
    Text('没有回执时，首次恢复无法识别服务器提供的旧版本。')
    Text(this.digits.length.toString() + ' / 72')
    GridRow({ columns: 4 }) {
      ForEach('0123456789ABCDEF'.split(''), (digit: string) => {
        GridCol() { Button(digit).onClick(() => { if (this.digits.length < 72) this.digits += digit; }) }
      })
    }
    Row({ space: 12 }) {
      Button('退格').onClick(() => { this.digits = this.digits.slice(0, -1); })
      Button('恢复资料库').onClick(() => {
        this.command('syncRecoverWithPhrase', { recoveryPhrase: this.digits, receiptJson: this.receipt || null, passphrase: this.takePass() });
        this.digits = '';
      })
    }
  }

  @Builder
  private management() {
    Button('查看设备').onClick(async () => { this.devices = await this.command('syncListDevices') as string[] || []; })
    ForEach(this.devices, (id: string) => {
      Text(id)
      Row({ space: 8 }) {
        Button('补发回执').onClick(async () => { this.output = await this.command('syncDeviceReceipt', { deviceFingerprint: id }) as string || ''; })
        Button('撤销').onClick(() => { this.confirm('撤销会轮换密钥，无法收回已有数据。', async () => {
          await this.command('syncRevokeDevice', { deviceFingerprint: id }); this.devices = [];
        }); })
      }
    })
    Button('逐项检查冲突').onClick(() => { this.review(); })
    ForEach(this.conflicts, (row: Conflict) => {
      Text(row.conflictId)
      ForEach(row.reviewedVersions, (choice: string | null) => {
        Text(choice === null ? '删除此项' : (row.scope === 'Credentials' ? '密钥指纹 ' : '') + choice)
        Button('采用此版本').onClick(() => { this.confirm('确认采用此版本？', () => { this.resolve(row, choice); }); })
      })
    })
    Button('轮换密钥').onClick(() => { this.confirm('确认轮换密钥？', () => { this.command('syncRotateKeys'); }); })
    Button('建立检查点').onClick(() => { this.command('syncCheckpoint'); })
    Button('整理远端旧数据').onClick(() => { this.confirm('确认清理已失效的远端数据？', () => { this.command('syncCollectGarbage'); }); })
    Button('检查本地恢复状态').onClick(async () => { this.report = await this.command('localSyncRecoveryStatus') as LocalReport; })
    if (this.report) {
      Text(this.report.kind)
      if (this.report.canRetryRecovery) {
        Button('重试本地恢复').onClick(async () => { this.report = await this.command('retryLocalRecovery') as LocalReport; })
      }
      if (this.report.canQuarantine) {
        Button('隔离待恢复记录').onClick(() => { this.confirm('确认保留并隔离待恢复记录？', async () => {
          this.report = await this.command('quarantineLocalSyncRecovery') as LocalReport;
        }); })
      }
      if (this.report.activeQuarantine?.canInspectJournal) {
        Button('检查隔离记录').onClick(async () => {
          this.message = JSON.stringify(await this.command('inspectQuarantinedSyncRecovery', { quarantineId: this.report?.activeQuarantine?.quarantineId }));
        })
      }
      if (this.report.canAcceptQuarantinedLocal) {
        Button('核准本地状态').onClick(() => { this.confirm('已检查隔离记录，确认使用本地状态？', async () => {
          this.report = await this.command('acceptQuarantinedLocalState', { quarantineId: this.report?.activeQuarantine?.quarantineId }) as LocalReport;
        }); })
      }
    }
    Button('断开同步').onClick(() => { this.confirm('仅清除此设备的同步状态，保留本地数据、账号与远端库。', () => {
      this.initial = true; this.command('syncDisconnect', { clearLocalSyncStateOnly: true });
    }); })
    Button('退出 GitHub').onClick(() => { this.confirm('确认退出账号？', () => { this.command('signOutAccount'); }); })
  }

  build() {
    Column({ space: 12 }) {
      if (this.phrase) {
        Text('只显示一次，请离线抄写并核对').fontSize(20)
        Text(this.phrase).copyOption(CopyOptions.None).privacySensitive(true)
        Button('已抄写并核对').onClick(() => { this.phrase = ''; })
      } else {
        Text('云同步').fontSize(24)
        Text(this.summary)
        Text(this.message)
        Row({ space: 8 }) {
          Button('返回').enabled(!this.busy).onClick(() => { this.closePanel(); })
          Button('立即同步').enabled(!this.busy).onClick(() => { this.command('syncNow'); })
          Button('取消同步').onClick(() => { this.command('syncCancel'); })
        }
        Scroll() {
          Column({ space: 14 }) {
            this.account()
            this.vault()
            this.management()
          }.width('100%').enabled(!this.busy)
        }.layoutWeight(1)
      }
    }.width('100%').height('100%').padding(18)
  }
}
