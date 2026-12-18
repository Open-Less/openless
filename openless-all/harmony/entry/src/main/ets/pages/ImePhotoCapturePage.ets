import { common } from '@kit.AbilityKit';
import { imeGroupDir } from '../common/ImeSharing';
import ImePhotoCaptureAbility from '../entryability/ImePhotoCaptureAbility';

/**
 * Host page for ImePhotoCaptureAbility (HM-Fix-7). Its only job is to be a
 * visible UIAbility window so `cameraPicker.pick` may launch the system
 * camera; the captured JPEG lands in the shared data-group sandbox for the
 * IME extension to run OCR over.
 *
 * The tap goes STRAIGHT to the viewfinder: aboutToAppear launches the
 * picker immediately over this page, and the ability terminates itself as
 * soon as the pick resolves — no instruction page, no manual close button.
 * This page is only a brief blank surface behind/under the system camera
 * UI; status text appears only if the picker fails to launch at all.
 */
@Entry({ useSharedStorage: true })
@Component
struct ImePhotoCapturePage {
  @LocalStorageLink('photoPath') photoPath: string = '';
  @LocalStorageLink('photoStatus') photoStatus: string = '';
  @LocalStorageLink('photoDone') photoDone: boolean = false;
  @State private started: boolean = false;
  @State private generation: number = -1;
  private closing: boolean = false;

  aboutToAppear(): void {
    const host: common.Context | undefined = this.getUIContext().getHostContext() as common.Context;
    const ability: ImePhotoCaptureAbility | undefined = host ? ImePhotoCaptureAbility.of(host) : undefined;
    const gen: number = ability ? ability.captureGeneration() : 0;
    // Same generation already picked (e.g. the page re-appears after a
    // rotation): don't launch a second camera over the first.
    if (this.started && gen === this.generation) return;
    this.started = true;
    this.generation = gen;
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
    // Straight back to the text field: the IME panel re-checks for the
    // fresh capture on appear and runs OCR there.
    this.close();
  }

  private close(): void {
    if (this.closing) return;
    this.closing = true;
    const host: common.UIAbilityContext =
      this.getUIContext().getHostContext() as common.UIAbilityContext;
    host.terminateSelf();
  }

  build() {
    Column({ space: 12 }) {
      if (this.photoDone) {
        // Picker failed to launch (no viewfinder ever appeared): show the
        // reason and a way back instead of a stuck blank page.
        Text(this.photoStatus || '相机不可用').fontSize('14vp')
        Button('返回输入法').onClick(() => this.close())
      }
      // While the system camera is up this page stays an empty surface:
      // no instruction text between the tap and the viewfinder.
    }.padding(20).width('100%').height('100%').justifyContent(FlexAlign.Center)
      .backgroundColor(Color.Transparent)
  }
}
