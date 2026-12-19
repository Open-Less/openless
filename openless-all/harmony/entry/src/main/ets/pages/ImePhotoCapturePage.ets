import { common } from '@kit.AbilityKit';

/** Transparent while the system camera is active. This page only presents
 * launch errors; it never tries to cast its UIAbilityContext to an ability. */
@Entry({ useSharedStorage: true })
@Component
struct ImePhotoCapturePage {
  @LocalStorageProp('photoError') photoError: string = '';

  build() {
    Column({ space: 12 }) {
      if (this.photoError) {
        Text(this.photoError).fontSize('14vp')
        Button('返回输入法').onClick(() => {
          const host = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined;
          if (host) host.terminateSelf().catch(() => {});
        })
      }
    }.padding(20).width('100%').height('100%').justifyContent(FlexAlign.Center)
      .backgroundColor(this.photoError ? $r('sys.color.ohos_id_color_background') : Color.Transparent)
  }
}
