import { Palette, Type } from '../../common/Theme';
import { IconButton } from '../Kit';

/** HTML renderNav2BottomSheet: symmetric 44vp × / title / ✓, not a second page back bar. */
@Component
export struct SettingsSheetHeader {
  @Prop title: string = '';
  @Prop confirm: boolean = false;
  @Prop usable: boolean = true;
  @Prop confirmUsable: boolean = true;
  onClose: () => void = () => {};
  onConfirm: () => void = () => {};

  build() {
    Row({ space: 10 }) {
      IconButton({ symbol: 'close', onTap: () => this.onClose() })
        .enabled(this.usable).accessibilityText('关闭')
      Text(this.title).fontSize(Type.navTitle).fontWeight(600)
        .fontColor(Palette.text1()).textAlign(TextAlign.Center).layoutWeight(1)
      if (this.confirm) {
        IconButton({ symbol: 'check', onTap: () => this.onConfirm() })
          .enabled(this.usable && this.confirmUsable).accessibilityText('完成')
      } else {
        Blank().width(44).height(44)
      }
    }
    .width('100%').constraintSize({ minHeight: 52 })
  }
}

/** HTML confirmDelete: two separate inset groups, no grabber, no ×, no horizontal buttons. */
@Component
export struct SettingsActionSheet {
  @Prop title: string = '';
  @Prop message: string = '';
  @Prop label: string = '删除';
  @Prop busy: boolean = false;
  onConfirm: () => void = () => {};
  onCancel: () => void = () => {};

  build() {
    Column({ space: 8 }) {
      Column() {
        Column({ space: 3 }) {
          Text(this.title).fontSize(Type.caption).fontWeight(600)
            .fontColor(Palette.text2()).textAlign(TextAlign.Center).width('100%')
          if (this.message.length > 0) {
            Text(this.message).fontSize(Type.actionMessage).fontColor(Palette.text3())
              .textAlign(TextAlign.Center).width('100%')
          }
        }.width('100%').padding({ left: 16, right: 16, top: 13, bottom: 12 })
        Divider().strokeWidth(0.5).color(Palette.line())
        Button(this.label, { type: ButtonType.Normal })
          .width('100%').constraintSize({ minHeight: 56 }).fontSize(Type.actionButton).fontWeight(FontWeight.Medium)
          .fontColor(Palette.danger()).backgroundColor(Color.Transparent).borderRadius(0)
          .enabled(!this.busy).onClick(() => this.onConfirm())
      }.width('100%').backgroundColor(Palette.bgElevated()).borderRadius(14).clip(true)
      Button('取消', { type: ButtonType.Normal })
        .width('100%').constraintSize({ minHeight: 56 }).fontSize(Type.actionButton).fontWeight(600)
        .fontColor(Palette.accent()).backgroundColor(Palette.bgElevated()).borderRadius(14)
        .enabled(!this.busy).onClick(() => this.onCancel())
    }.width('100%').padding({ left: 10, right: 10, bottom: 20 })
  }
}
