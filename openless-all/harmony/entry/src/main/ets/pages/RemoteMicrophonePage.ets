import { common } from '@kit.AbilityKit';
import { scanBarcode, scanCore } from '@kit.ScanKit';
import { HarmonyRemoteMicrophone, RemotePairing } from '../imeactor/HarmonyRemoteMicrophone';

import { Layout, Leading, Palette, Space, Type } from '../common/Theme';
import { IconButton, PrimaryButton, TextButton, TonalButton } from '../components/Kit';
import { SettingsSection } from '../components/settings/SettingsSection';
import { connectComputer, disconnectComputer, forgetComputer, parseRemoteQr, remoteComputers, saveComputer, savedPairing, sendComputerText, validComputerText } from '../imeactor/RemoteComputerStore';

interface RemoteParams { endpoint?: string; }

@Entry
@Component
struct RemoteMicrophonePage {
  @State private endpoint: string = '';
  @State private code: string = '';
  @State private state: string = '请扫描电脑端的配对二维码';
  @State private devices: string[] = [];
  private endpoints: string[] = [];
  @State private busy: boolean = false;
  @State private scanned: boolean = false;
  @State private microphone: boolean = false;
  @State private target: string = '';
  @State private draft: string = '';
  private fingerprint: string = '';
  private savedTarget: boolean = false;
  private async disconnectText(): Promise<void> {
    if (!this.target) return;
    this.target = ''; this.draft = ''; this.fingerprint = ''; this.savedTarget = false;
    this.state = '已断开连接';
    await disconnectComputer().catch(() => {});
  }
  private async sendDraft(): Promise<void> {
    if (!this.alive || this.busy || !this.target || !validComputerText(this.draft)) return;
    const id = this.lifecycle;
    this.busy = true;
    this.state = '发送中…';
    const target = this.target;
    const fingerprint = this.fingerprint;
    const text = this.draft;
    let attempted = false;
    try {
      if (this.savedTarget) {
        const pairing = await savedPairing(target);
        if (!this.alive || id !== this.lifecycle || this.target !== target || this.draft !== text) return;
        if (pairing.cert_sha256 !== fingerprint) throw new Error('changed_device');
      }
      attempted = true;
      await sendComputerText(text, target, fingerprint);
      if (id !== this.lifecycle) return;
      this.draft = '';
      this.state = '电脑已确认上屏';
    } catch (_) {
      if (id !== this.lifecycle) return;
      await this.disconnectText();
      if (id === this.lifecycle) this.state = attempted ? '未确认上屏，请检查电脑后重新扫码' :
        '未发送：无法确认原配对，请解锁或重新扫码';
    } finally { this.busy = false; }
  }
  private listRevision: number = 0;
  private async loadDevices(): Promise<boolean> {
    const revision = ++this.listRevision;
    try {
      const devices = await remoteComputers();
      if (!this.alive || revision !== this.listRevision) return false;
      this.devices = devices;
      const params = this.getUIContext().getRouter().getParams() as RemoteParams;
      if (params?.endpoint && this.devices.includes(params.endpoint) && !this.endpoint) this.endpoint = params.endpoint;
      return true;
    } catch (_) {
      if (this.alive && revision === this.listRevision) this.state = '无法读取电脑列表，请解锁后重试';
      return false;
    }
  }
  private async forget(endpoint: string): Promise<void> {
    if (!this.canPair() && !(this.alive && !this.busy && this.target === endpoint)) return;
    const id = this.lifecycle;
    this.busy = true;
    try {
      if (this.target === endpoint) await this.disconnectText();
      await forgetComputer(endpoint);
      if (id !== this.lifecycle) {
        if (this.alive) await this.loadDevices();
        return;
      }
      this.listRevision++;
      this.devices = this.devices.filter((item: string) => item !== endpoint);
      if (this.endpoint === endpoint) this.resetForm();
      this.state = '已移除电脑和本机配对信息';
    } catch (_) { if (id === this.lifecycle) this.state = '移除失败，请重试'; }
    finally { this.busy = false; }
  }
  private resetForm(): void {
    this.endpoint = ''; this.code = ''; this.pin = undefined; this.scanned = false; this.endpoints = [];
  }
  private async pairKeyboard(): Promise<void> {
    if (!this.canPair() || !this.pin || !this.scanned) return;
    const id = this.lifecycle;
    const pairing: RemotePairing = {endpoint: this.endpoint, pair_code: this.code, cert_sha256: this.pin,
      endpoints: this.endpoints};
    this.busy = true;
    this.resetForm();
    this.state = '正在验证电脑…';
    try {
      await connectComputer(pairing);
      if (!this.alive || id !== this.lifecycle) { await disconnectComputer().catch(() => {}); return; }
      this.draft = '';
      this.target = pairing.endpoint;
      this.fingerprint = pairing.cert_sha256 || '';
      try {
        await saveComputer(pairing);
        if (id !== this.lifecycle) return;
        this.savedTarget = true;
        const refreshed = await this.loadDevices();
        if (id === this.lifecycle && refreshed) this.state = '已连接并安全记住此电脑，也可从键盘连接';
      } catch (_) { if (id === this.lifecycle) this.state = '已连接，但未能保存到安全存储'; }
    } catch (_) { if (id === this.lifecycle) this.state = '连接失败，请检查局域网和电脑端版本后重新扫码'; }
    finally { this.busy = false; }
  }
  private async reconnect(endpoint: string): Promise<void> {
    if (!this.canPair()) return;
    const id = this.lifecycle;
    this.busy = true;
    this.state = '正在读取安全配对信息…';
    try {
      const pairing = await savedPairing(endpoint);
      if (!this.alive || id !== this.lifecycle) return;
      await connectComputer(pairing);
      if (!this.alive || id !== this.lifecycle) { await disconnectComputer().catch(() => {}); return; }
      this.target = endpoint;
      this.savedTarget = true;
      this.fingerprint = pairing.cert_sha256 || '';
      this.state = '已连接到电脑';
    } catch (_) {
      if (this.alive && id === this.lifecycle) this.state = '无法重连，请解锁安全存储或重新扫描电脑二维码';
    } finally { this.busy = false; }
  }
  @State private phase: string = 'UNBOUND';
  @State private scanning: boolean = false;
  private lifecycle: number = 0;
  private pin?: string;
  private sender?: HarmonyRemoteMicrophone;
  @State private alive: boolean = false;
  aboutToAppear(): void {
    this.alive = true;
    this.loadDevices();
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    this.sender = new HarmonyRemoteMicrophone(context, (state: string) => {
      if (this.alive && this.sender) { this.phase = this.sender.current(); this.state = state; }
    });
  }
  aboutToDisappear(): void { this.close(); }
  onPageHide(): void { if (!this.scanning) this.close(); }
  onPageShow(): void {
    const resuming = !this.alive;
    this.alive = true;
    if (resuming) this.loadDevices();
    this.phase = this.sender?.current() || 'UNBOUND';
    if (this.phase !== 'UNBOUND') this.state = this.phase;
  }
  private canPair(): boolean { return this.alive && !this.target && !this.busy && !this.scanning && this.phase === 'UNBOUND'; }
  private close(): void {
    this.lifecycle++;
    this.listRevision++;
    this.scanning = false;
    this.alive = false; this.resetForm();
    this.disconnectText();
    this.state = this.microphone ? '已停止采音，请重新连接' : '请扫描电脑端的配对二维码';
    this.sender?.stop(true).catch(() => {});
  }
  private async scan(): Promise<void> {
    if (!this.canPair()) return;
    const id = this.lifecycle;
    this.resetForm();
    this.scanning = true;
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      const result = await scanBarcode.startScanForResult(context, {scanTypes:[scanCore.ScanType.QR_CODE],enableMultiMode:false});
      const pairing: RemotePairing = parseRemoteQr(result.originalValue);
      if (!this.alive || id !== this.lifecycle || this.phase !== 'UNBOUND') return;
      this.scanned = true;
      this.endpoint = pairing.endpoint; this.code = pairing.pair_code; this.pin = pairing.cert_sha256;
      this.endpoints = pairing.endpoints || [pairing.endpoint];
      this.state = '已读取电脑信息，配对时将核验证书';
    } catch (_) { if (this.alive && id === this.lifecycle) this.state = '未读取到有效配对二维码，请重新扫码'; }
    finally { if (id === this.lifecycle) this.scanning = false; }
  }
  private async pair(): Promise<void> {
    if (!this.canPair() || !this.sender) return;
    const endpoint = this.endpoint.includes(':') ? this.endpoint.trim() : this.endpoint.trim()+':8443';
    const code = this.code;
    this.code = '';
    await this.sender.pair({endpoint:endpoint,pair_code:code,cert_sha256:this.pin});
  }
  private bpValue(): string { return AppStorage.get<string>('bp') ?? 'md'; }
  build() {
    Column() {
      Row({ space: Space.sm }) {
        IconButton({ symbol: 'chevron_left', onTap: () => this.getUIContext().getRouter().back() })
          .accessibilityText('返回')
        Text('输入到电脑').fontSize(Type.navTitle).lineHeight(Leading.navTitle).fontWeight(FontWeight.Medium)
          .fontColor(Palette.text1()).layoutWeight(1).textAlign(TextAlign.Center).maxLines(1)
        Row().width(44).height(44).hitTestBehavior(HitTestMode.None)
      }.width('100%').height(52)
      Scroll() {
        Column({ space: Space.lg }) {
          SettingsSection({ title: this.microphone ? '远程麦克风' : '键盘配对',
            footer: this.microphone ? '仅向支持原生麦克风的电脑发送声音。离开此页即停止采音并撤销临时会话。' :
              '手机和电脑需在同一局域网。验证成功后，配对信息默认保存在系统安全存储中，供键盘连接。可在下方忘记电脑，撤销本机记忆。' }) {
            Column({ space: Space.sm }) {
              Text(this.state).width('100%').fontSize(Type.label).lineHeight(Leading.label).fontColor(Palette.text2())
              if (this.target) {
                Text('目标电脑 · ' + this.target).fontWeight(FontWeight.Medium).fontColor(Palette.text1()).fontSize(Type.body)
                  .lineHeight(Leading.body)
                TextInput({ placeholder: '输入要发送的单行文字', text: this.draft }).enabled(!this.busy)
                  .onChange((value: string) => { if (this.target && !this.busy) this.draft = value; })
                if (this.draft && !validComputerText(this.draft)) {
                  Text('请输入非空单行文字，最多 4096 字节').fontColor(Palette.text2()).fontSize(Type.caption)
                    .lineHeight(Leading.caption)
                }
                Row() { PrimaryButton({ label: '发送到电脑', usable: !this.busy && validComputerText(this.draft),
                  onTap: () => { this.sendDraft(); } }) }.width('100%')
                Row() {
                  TextButton({ label: '断开连接', usable: !this.busy, onTap: () => { this.disconnectText(); } })
                  Blank()
                }.width('100%')
              } else if (this.phase === 'UNBOUND') {
                Row() {
                  TonalButton({ label: '扫描电脑二维码', usable: this.canPair(),
                    onTap: () => { this.scan(); } })
                  Blank()
                }.width('100%')
                if (this.microphone) {
                  TextInput({ placeholder: '电脑 IP:端口（默认 8443）', text: this.endpoint }).enabled(this.canPair())
                    .onChange((value: string) => { this.endpoint = value; this.pin = undefined; this.scanned = false; })
                  TextInput({ placeholder: '六位配对码', text: this.code }).type(InputType.Password).enabled(this.canPair())
                    .onChange((value: string) => { this.code = value; })
                } else {
                  if (this.endpoint) {
                    Text(this.endpoint).fontColor(Palette.text1()).fontSize(Type.body).lineHeight(Leading.body)
                  }
                }
                Row() {
                  PrimaryButton({ label: this.microphone ? '连接麦克风' : '配对电脑',
                    usable: this.canPair() && (this.microphone ? !!this.endpoint && !!this.code : this.scanned),
                    onTap: () => { if (this.microphone) this.pair(); else this.pairKeyboard(); } })
                  Blank()
                }.width('100%')
              } else {
                Row() {
                  PrimaryButton({ label: this.phase === 'RECORDING' ? '结束并在电脑上屏' : '开始说话',
                    usable: this.phase === 'RECORDING' || this.phase === 'CONNECTED',
                    onTap: () => { if (this.phase === 'RECORDING') this.sender?.stop(false); else this.sender?.start(); } })
                  Blank()
                }.width('100%')
                Row() {
                  TextButton({ label: '断开麦克风', tone: this.phase === 'REVOKING' ? 'quiet' : 'accent',
                    usable: this.phase !== 'REVOKING', onTap: () => { this.sender?.stop(true); } })
                  Blank()
                }.width('100%')
              }
            }.width('100%').padding(Space.md)
          }
          if (!this.microphone && this.devices.length > 0) {
            SettingsSection({ title: '已验证的电脑' }) {
              ForEach(this.devices, (item: string, index: number) => {
                Column() {
                  Row({ space: Space.sm }) {
                    Text(item).fontSize(Type.body).lineHeight(Leading.body).fontColor(Palette.text1()).layoutWeight(1)
                      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
                    TextButton({ label: '连接', usable: this.canPair(),
                      onTap: () => { this.reconnect(item); } })
                    TextButton({ label: '忘记', usable: this.canPair() || (!this.busy && this.target === item),
                      onTap: () => { this.forget(item); } })
                  }.width('100%').constraintSize({ minHeight: 56 })
                    .padding({ left: Space.md, right: Space.md, top: Space.xs, bottom: Space.xs })
                  if (index < this.devices.length - 1) {
                    Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: Space.md })
                  }
                }.width('100%')
              }, (item: string) => item)
            }
          }
          Row() {
            TextButton({ label: this.microphone ? '返回键盘配对' : '使用远程麦克风', usable: this.canPair(),
              onTap: () => {
                this.resetForm(); this.microphone = !this.microphone;
                this.state = this.microphone ? '扫码或输入电脑 IP 和配对码' : '请扫描电脑端的配对二维码';
              } })
            Blank()
          }.width('100%')
        }.width('100%').constraintSize({ maxWidth: Layout.contentMax(this.bpValue()) })
          .padding({ top: Space.sm, bottom: Space.lg })
      }.layoutWeight(1).width('100%')
        .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
    }.width('100%').height('100%').padding({ left: Layout.gutter(this.bpValue()), right: Layout.gutter(this.bpValue()) })
      .backgroundColor(Palette.bg())
  }
}
