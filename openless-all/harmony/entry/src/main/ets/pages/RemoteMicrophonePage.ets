import { common } from '@kit.AbilityKit';
import { scanBarcode, scanCore } from '@kit.ScanKit';
import { HarmonyRemoteMicrophone, RemotePairing } from '../imeactor/HarmonyRemoteMicrophone';

@Entry
@Component
struct RemoteMicrophonePage {
  @State private endpoint: string = '';
  @State private code: string = '';
  @State private state: string = 'WAIT_PEER';
  @State private phase: string = 'UNBOUND';
  @State private scanning: boolean = false;
  private lifecycle: number = 0;
  private pin?: string;
  private sender?: HarmonyRemoteMicrophone;
  @State private alive: boolean = false;
  aboutToAppear(): void {
    this.alive = true;
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    this.sender = new HarmonyRemoteMicrophone(context, (state: string) => {
      if (this.alive && this.sender) { this.phase = this.sender.current(); this.state = state; }
    });
  }
  aboutToDisappear(): void { this.close(); }
  onPageHide(): void { this.close(); }
  onPageShow(): void {
    this.alive = true;
    this.phase = this.sender?.current() || 'UNBOUND';
    this.state = this.phase;
  }
  private canPair(): boolean { return this.alive && !this.scanning && this.phase === 'UNBOUND'; }
  private close(): void {
    this.lifecycle++;
    this.scanning = false;
    this.alive = false; this.code = ''; this.pin = undefined;
    this.state = '离开页面，正在撤销采音和连接';
    this.sender?.stop(true).catch(() => {});
  }
  private async scan(): Promise<void> {
    if (!this.canPair()) return;
    const id = this.lifecycle;
    this.scanning = true;
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      const result = await scanBarcode.startScanForResult(context, {scanTypes:[scanCore.ScanType.QR_CODE],enableMultiMode:false});
      const pairing: RemotePairing = JSON.parse(result.originalValue);
      if (!this.alive || id !== this.lifecycle || this.phase !== 'UNBOUND') return;
      if (typeof pairing.cert_sha256 !== 'string' || !/^[0-9a-fA-F]{64}$/.test(pairing.cert_sha256)) throw new Error('invalid_pin');
      this.endpoint = pairing.endpoint; this.code = pairing.pair_code; this.pin = pairing.cert_sha256;
      this.state = 'WAIT_PEER · 已读取指纹，配对时直接核验证书';
    } catch (_) { if (this.alive && id === this.lifecycle) this.state = '扫码不可用或二维码无效，可使用IP和配对码双向认证'; }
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
    Column({space:14}) {
      Text('手机说话、电脑上屏').fontSize(22)
      Text('原生 LAN 麦克风 · 手机仅采音，识别、润色和上屏仅在配对电脑执行。离开页面即停止并解绑。').fontSize(14)
      Text(this.state).fontSize(16)
      TextInput({placeholder:'电脑 LAN IP:端口（默认8443）',text:this.endpoint}).enabled(this.canPair()).onChange((value:string)=>{this.endpoint=value;this.pin=undefined;})
      TextInput({placeholder:'六位配对码',text:this.code}).enabled(this.canPair()).type(InputType.Password).onChange((value:string)=>{this.code=value;})
      Button('扫描电脑原生配对二维码').enabled(this.canPair()).onClick(()=>{this.scan();})
      Button('手动模式（IP + 配对码，无需安装证书）').enabled(this.canPair()).onClick(()=>{this.pin=undefined;this.state='WAIT_PEER · 使用配对码双向认证';})
      Button('配对 / 连接').enabled(this.canPair()).onClick(()=>{this.pair();})
      Button('开始说话（只发送给电脑）').enabled(this.alive && this.phase === 'CONNECTED').onClick(()=>{if (this.alive) this.sender?.start();})
      Button('说完了 / 电脑上屏').enabled(this.phase === 'RECORDING').onClick(()=>{this.sender?.stop(false);})
      Button('解绑并撤销采音凭据').enabled(this.phase !== 'UNBOUND' && this.phase !== 'REVOKING')
        .onClick(()=>{this.code='';this.pin=undefined;this.sender?.stop(true);})
    }.padding(24).width('100%').height('100%')
  }
}
