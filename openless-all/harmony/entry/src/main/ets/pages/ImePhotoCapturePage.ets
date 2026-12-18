import { common } from '@kit.AbilityKit';
import { imeGroupDir } from '../common/ImeSharing';
import ImePhotoCaptureAbility from '../entryability/ImePhotoCaptureAbility';

/**
 * Host page for ImePhotoCaptureAbility. Its only job is to be a visible
 * UIAbility window so `cameraPicker.pick` may launch the system camera;
 * the captured JPEG lands in the shared data-group sandbox for the IME
 * extension to run OCR over. The user closes this window back to the
 * text field, where the photo panel shows the result.
 */
@Entry({ useSharedStorage: true })
@Component
struct ImePhotoCapturePage {
  @LocalStorageLink('photoPath') photoPath: string = '';
  @LocalStorageLink('photoStatus') photoStatus: string = '';
  @LocalStorageLink('photoDone') photoDone: boolean = false;
  @State private started: boolean = false;

  aboutToAppear(): void {
    if (this.started) return;
    this.started = true;
    this.runPicker();
  }

  private async runPicker(): Promise<void> {
    const host: common.Context | undefined = this.getUIContext().getHostContext() as common.Context;
    const ability: ImePhotoCaptureAbility | undefined = host ? ImePhotoCaptureAbility.of(host) : undefined;
    if (!ability) {
      this.photoStatus = '相机桥不可用：无法定位拍照 Ability';
      this.photoDone = true;
      return;
    }
    const dir: string = await imeGroupDir(host as common.Context);
    const path: string = (dir.endsWith('/') ? dir : dir + '/') + 'ime-photo.jpg';
    await ability.captureInto(path);
  }

  private close(): void {
    const host: common.UIAbilityContext =
      this.getUIContext().getHostContext() as common.UIAbilityContext;
    host.terminateSelf();
  }

  build() {
    Column({ space: 12 }) {
      Text('拍照输入').fontSize('20vp').fontWeight(FontWeight.Medium)
      Text(this.photoStatus || '正在打开系统相机…').fontSize('14vp')
      Text('拍完照后关闭此窗口，回到输入框即可在拍照面板预览并识别文字。')
        .fontSize('12vp')
      if (this.photoDone) {
        Button('返回输入法').onClick(() => this.close())
      }
    }.padding(20).width('100%').height('100%').justifyContent(FlexAlign.Center)
  }
}
