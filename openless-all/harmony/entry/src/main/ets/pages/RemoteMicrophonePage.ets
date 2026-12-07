import { common } from '@kit.AbilityKit';
import { scanBarcode, scanCore } from '@kit.ScanKit';
import { HarmonyRemoteMicrophone, RemotePairing } from '../imeactor/HarmonyRemoteMicrophone';

@Entry
@Component
struct RemoteMicrophonePage {
  @State private endpoint: string = '';
  @State private code: string = '';
  @State private state: string = 'WAIT_PEER';
  @State private busy: boolean = false;
  private pin?: string;
  private sender?: HarmonyRemoteMicrophone;
  private alive: boolean = false;
  aboutToAppear(): void {
    this.alive = true;
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    this.sender = new HarmonyRemoteMicrophone(context, (state: string) => { if (this.alive) this.state = state; });
  }
  aboutToDisappear(): void { this.close(); }
  onPageHide(): void { this.close(); }
  onPageShow(): void { this.alive = true; }
  private close(): void {
    this.alive = false; this.code = ''; this.pin = undefined;
    this.state = 'UNBOUND · 离开页面已停止采音并撤销配对';
    this.sender?.stop(true).catch(() => {});
  }
  private async scan(): Promise<void> {
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      const result = await scanBarcode.startScanForResult(context, {scanTypes:[scanCore.ScanType.QR_CODE],enableMultiMode:false});
      const pairing: RemotePairing = JSON.parse(result.originalValue);
      if (!this.alive) return;
      if (typeof pairing.cert_sha256 !== 'string' || !/^[0-9a-fA-F]{64}$/.test(pairing.cert_sha256)) throw new Error('invalid_pin');
      this.endpoint = pairing.endpoint; this.code = pairing.pair_code; this.pin = pairing.cert_sha256;
      this.state = 'WAIT_PEER · 已读取指纹，配对时直接核验证书';
    } catch (_) { if (this.alive) this.state = '扫码不可用或二维码无效，可使用IP和配对码双向认证'; }
  }
  private async pair(): Promise<void> {
    if (this.busy || !this.sender) return;
    this.busy = true;
    try {
      const endpoint = this.endpoint.includes(':') ? this.endpoint.trim() : this.endpoint.trim()+':8443';
      await this.sender.pair({endpoint:endpoint,pair_code:this.code,cert_sha256:this.pin});
      this.code = '';
    } catch (_) { if (this.alive) this.state = 'WAIT_PEER · 认证失败，不发送音频'; }
    finally { this.busy = false; }
  }
  build() {
    Column({space:14}) {
      Text('手机说话、电脑上屏').fontSize(22)
      Text('原生 LAN 麦克风 · 手机仅采音，识别、润色和上屏仅在配对电脑执行。离开页面即停止并解绑。').fontSize(14)
      Text(this.state).fontSize(16)
      TextInput({placeholder:'电脑 LAN IP:端口（默认8443）',text:this.endpoint}).onChange((value:string)=>{this.endpoint=value;})
      TextInput({placeholder:'六位配对码',text:this.code}).type(InputType.Password).onChange((value:string)=>{this.code=value;})
      Button('扫描电脑原生配对二维码').enabled(!this.busy).onClick(()=>{this.scan();})
      Button('手动模式（IP + 配对码，无需安装证书）').onClick(()=>{this.pin=undefined;this.state='WAIT_PEER · 使用配对码双向认证';})
      Button('配对 / 连接').enabled(!this.busy).onClick(()=>{this.pair();})
      Button('开始说话（只发送给电脑）').enabled(!this.busy).onClick(()=>{this.sender?.start().catch(()=>{this.state='采音失败';});})
      Button('说完了 / 电脑上屏').onClick(()=>{this.sender?.stop(false).catch(()=>{this.state='已停止采音，请重试连接';});})
      Button('解绑并撤销采音凭据').onClick(()=>{this.code='';this.pin=undefined;this.sender?.stop(true).catch(()=>{this.state='解绑失败，请重试';});})
    }.padding(24).width('100%').height('100%')
  }
}
