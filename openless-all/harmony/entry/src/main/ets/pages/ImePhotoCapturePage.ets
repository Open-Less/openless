import { common } from '@kit.AbilityKit';
import { retryImePhotoPicker } from '../entryability/ImePhotoCaptureAbility';

/** Transparent while the system camera is active. This page only presents
 * launch errors; it never tries to cast its UIAbilityContext to an ability.
 * On failure the ability stays alive so 重试拍照 can re-arm the picker
 * without going back through the IME panel. */
@Entry({ useSharedStorage: true })
@Component
struct ImePhotoCapturePage {
  @LocalStorageProp('photoError') photoError: string = '';

  private backToIme(): void {
    const host = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined;
    if (host) host.terminateSelf().catch(() => {});
  }

  build() {
    Column({ space: 12 }) {
      if (this.photoError) {
        Text(this.photoError).fontSize('14vp')
        Row({ space: 12 }) {
          Button('重试拍照').onClick(() => {
            if (!retryImePhotoPicker()) this.backToIme();
          })
          Button('返回输入法').onClick(() => {
            this.backToIme();
          })
        }
      }
    }.padding(20).width('100%').height('100%').justifyContent(FlexAlign.Center)
      .backgroundColor(this.photoError ? $r('sys.color.ohos_id_color_background') : Color.Transparent)
  }
}
