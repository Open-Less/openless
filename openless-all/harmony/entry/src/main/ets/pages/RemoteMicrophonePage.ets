import { common } from '@kit.AbilityKit';
import { scanBarcode, scanCore } from '@kit.ScanKit';
import { HarmonyRemoteMicrophone, RemotePairing } from '../imeactor/HarmonyRemoteMicrophone';

import { Palette } from '../common/Theme';
import { SettingsSection } from '../components/settings/SettingsSection';
import { connectComputer, disconnectComputer, forgetComputer, parseRemoteQr, remoteComputers, saveComputer, sendComputerText, validComputerText } from '../imeactor/RemoteComputerStore';

interface RemoteParams { endpoint?: string; }

@Entry
@Component
struct RemoteMicrophonePage {
  @State private endpoint: string = '';
  @State private code: string = '';
  @State private state: string = '请扫描电脑端的配对二维码';
  @State private devices: string[] = [];
  @State private remember: boolean = false;
  @State private busy: boolean = false;
  @State private scanned: boolean = false;
  @State private microphone: boolean = false;
  @State private target: string = '';
  @State private draft: string = '';
  private fingerprint: string = '';
  private async disconnectText(): Promise<void> {
    if (!this.target) return;
    this.target = ''; this.draft = ''; this.fingerprint = '';
    this.state = '已断开连接';
    await disconnectComputer().catch(() => {});
  }
  private async sendDraft(): Promise<void> {
    if (!this.alive || this.busy || !this.target || !validComputerText(this.draft)) return;
    const id = this.lifecycle;
    this.busy = true;
    this.state = '发送中…';
    try {
      await sendComputerText(this.draft, this.target, this.fingerprint);
      if (id !== this.lifecycle) return;
      this.draft = '';
      this.state = '电脑已确认上屏';
    } catch (_) {
      if (id !== this.lifecycle) return;
      await this.disconnectText();
      if (id === this.lifecycle) this.state = '未确认上屏，请检查电脑后重新扫码';
    } finally { this.busy = false; }
  }
  private async loadDevices(): Promise<void> {
    try {
      this.devices = await remoteComputers();
      const params = this.getUIContext().getRouter().getParams() as RemoteParams;
      if (params?.endpoint && this.devices.includes(params.endpoint) && !this.endpoint) this.endpoint = params.endpoint;
    } catch (_) { this.state = '无法读取电脑列表，请解锁后重试'; }
  }
  private async forget(endpoint: string): Promise<void> {
    if (!this.canPair() && !(this.alive && !this.busy && this.target === endpoint)) return;
    this.busy = true;
    try {
      if (this.target === endpoint) await this.disconnectText();
      await forgetComputer(endpoint);
      this.devices = this.devices.filter((item: string) => item !== endpoint);
      if (this.endpoint === endpoint) this.resetForm();
      this.state = '已移除电脑和本机配对信息';
    } catch (_) { this.state = '移除失败，请重试'; }
    finally { this.busy = false; }
  }
  private resetForm(): void {
    this.endpoint = ''; this.code = ''; this.pin = undefined; this.scanned = false; this.remember = false;
  }
  private async pairKeyboard(): Promise<void> {
    if (!this.canPair() || !this.pin || !this.scanned) return;
    const id = this.lifecycle;
    const pairing: RemotePairing = {endpoint: this.endpoint, pair_code: this.code, cert_sha256: this.pin};
    const remember = this.remember;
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
        await saveComputer(pairing, remember);
        if (id !== this.lifecycle) return;
        await this.loadDevices();
        if (id === this.lifecycle) this.state = remember ? '已连接并记住此电脑，也可从键盘连接' : '已连接，离开此页后需重新扫码';
      } catch (_) { if (id === this.lifecycle) this.state = '已连接，但未能保存到安全存储'; }
    } catch (_) { if (id === this.lifecycle) this.state = '连接失败，请检查局域网和电脑端版本后重新扫码'; }
    finally { this.busy = false; }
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
    this.alive = true;
    this.phase = this.sender?.current() || 'UNBOUND';
    if (this.phase !== 'UNBOUND') this.state = this.phase;
  }
  private canPair(): boolean { return this.alive && !this.target && !this.busy && !this.scanning && this.phase === 'UNBOUND'; }
  private close(): void {
    this.lifecycle++;
    this.scanning = false;
    this.alive = false; this.resetForm();
    this.disconnectText();
    this.state = this.microphone ? '已停止采音，请重新连接' : '请扫描电脑端的配对二维码';
    this.sender?.stop(true).catch(() => {});
  }
  private async scan(): Promise<void> {
    if (!this.canPair()) return;
    const id = this.lifecycle;
    this.endpoint = ''; this.code = ''; this.pin = undefined; this.scanned = false;
    this.scanning = true;
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      const result = await scanBarcode.startScanForResult(context, {scanTypes:[scanCore.ScanType.QR_CODE],enableMultiMode:false});
      const pairing: RemotePairing = parseRemoteQr(result.originalValue);
      if (!this.alive || id !== this.lifecycle || this.phase !== 'UNBOUND') return;
      this.scanned = true;
      this.endpoint = pairing.endpoint; this.code = pairing.pair_code; this.pin = pairing.cert_sha256;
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
  build() {
    Column() {
      Row() {
        Button('返回').backgroundColor(Color.Transparent).fontColor(Palette.accent())
          .onClick(() => this.getUIContext().getRouter().back())
        Text('输入到电脑').fontSize(20).fontWeight(FontWeight.Medium).fontColor(Palette.text1()).layoutWeight(1)
      }.width('100%').height(56)
      Scroll() {
        Column({ space: 20 }) {
          SettingsSection({ title: this.microphone ? '远程麦克风' : '键盘配对',
            footer: this.microphone ? '仅向支持原生麦克风的电脑发送声音。离开此页即停止采音并撤销临时会话。' :
              '手机和电脑需在同一局域网。默认仅记录电脑地址；选择记住后，配对码和证书指纹会保存在系统安全存储中，供键盘点按连接。' }) {
            Column({ space: 12 }) {
              Text(this.state).width('100%').fontSize(15).fontColor(Palette.text2())
              if (this.target) {
                Text('目标电脑 · ' + this.target).fontColor(Palette.text1()).fontSize(16)
                TextInput({ placeholder: '输入要发送的单行文字', text: this.draft }).enabled(!this.busy)
                  .onChange((value: string) => { if (this.target && !this.busy) this.draft = value; })
                if (this.draft && !validComputerText(this.draft)) {
                  Text('请输入非空单行文字，最多 4096 字节').fontColor(Palette.text2()).fontSize(13)
                }
                Button('发送到电脑').width('100%').backgroundColor(Palette.accent()).fontColor(Palette.onAccent())
                  .enabled(!this.busy && validComputerText(this.draft)).onClick(() => { this.sendDraft(); })
                Button('断开连接').backgroundColor(Color.Transparent).fontColor(Palette.accent())
                  .enabled(!this.busy).onClick(() => { this.disconnectText(); })
              } else if (this.phase === 'UNBOUND') {
                Button('扫描电脑二维码').width('100%').backgroundColor(Palette.cardAlt()).fontColor(Palette.accent())
                  .enabled(this.canPair()).onClick(() => { this.scan(); })
                if (this.microphone) {
                  TextInput({ placeholder: '电脑 IP:端口（默认 8443）', text: this.endpoint }).enabled(this.canPair())
                    .onChange((value: string) => { this.endpoint = value; this.pin = undefined; this.scanned = false; })
                  TextInput({ placeholder: '六位配对码', text: this.code }).type(InputType.Password).enabled(this.canPair())
                    .onChange((value: string) => { this.code = value; })
                } else {
                  if (this.endpoint) { Text(this.endpoint).fontColor(Palette.text1()).fontSize(16) }
                  Row() {
                    Text('记住此电脑').fontSize(16).fontColor(Palette.text1()).layoutWeight(1)
                    Toggle({ type: ToggleType.Switch, isOn: this.remember }).selectedColor(Palette.accent())
                      .enabled(this.canPair()).onChange((value: boolean) => { this.remember = value; })
                  }.width('100%')
                }
                Button(this.microphone ? '连接麦克风' : '配对电脑').width('100%').backgroundColor(Palette.accent()).fontColor(Palette.onAccent())
                  .enabled(this.canPair() && (this.microphone ? !!this.endpoint && !!this.code : this.scanned))
                  .onClick(() => { if (this.microphone) this.pair(); else this.pairKeyboard(); })
              } else {
                Button(this.phase === 'RECORDING' ? '结束并在电脑上屏' : '开始说话').width('100%').backgroundColor(Palette.accent())
                  .enabled(this.phase === 'RECORDING' || this.phase === 'CONNECTED')
                  .onClick(() => { if (this.phase === 'RECORDING') this.sender?.stop(false); else this.sender?.start(); })
                Button('断开麦克风').enabled(this.phase !== 'REVOKING').onClick(() => { this.sender?.stop(true); })
              }
            }.width('100%').padding(16)
          }
          if (!this.microphone && this.devices.length > 0) {
            SettingsSection({ title: '已验证的电脑' }) {
              ForEach(this.devices, (item: string) => {
                Row() {
                  Text(item).fontSize(16).fontColor(Palette.text1()).layoutWeight(1)
                  Button('忘记').fontColor(Palette.accent()).backgroundColor(Color.Transparent)
                    .enabled(this.canPair() || (!this.busy && this.target === item)).onClick(() => { this.forget(item); })
                }.width('100%').padding(12)
              }, (item: string) => item)
            }
          }
          Button(this.microphone ? '返回键盘配对' : '使用远程麦克风').enabled(this.canPair())
            .backgroundColor(Color.Transparent).fontColor(Palette.accent()).onClick(() => {
              this.resetForm(); this.microphone = !this.microphone;
              this.state = this.microphone ? '扫码或输入电脑 IP 和配对码' : '请扫描电脑端的配对二维码';
            })
        }.width('100%').constraintSize({ maxWidth: 640 }).padding(16)
      }.layoutWeight(1).width('100%')
    }.width('100%').height('100%').backgroundColor(Palette.bg())
  }
}
