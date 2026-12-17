import { Palette, Type } from '../../common/Theme';
import { IconButton } from '../Kit';
import { I18n } from '../../common/I18n';

/** Form sheets retain their native bindSheet owner and explicit save action. */
@Component
export struct SettingsSheetHeader {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @Prop title: string = '';
  @Prop confirm: boolean = false;
  @Prop outlined: boolean = false;
  @Prop usable: boolean = true;
  @Prop confirmUsable: boolean = true;
  onClose: () => void = () => {};
  onConfirm: () => void = () => {};

  build() {
    Row({ space: 10 }) {
      IconButton({ symbol: 'close', onTap: () => this.onClose() })
        .border({ width: this.outlined ? 0.75 : 0, color: Palette.line(), radius: 22 })
        .enabled(this.usable).accessibilityText('关闭')
      Text(I18n.t(this.title, this.uiLanguage)).fontSize(Type.navTitle).fontWeight(600)
        .fontColor(Palette.text1()).textAlign(TextAlign.Center).layoutWeight(1)
      if (this.confirm) {
        IconButton({ symbol: 'check', onTap: () => this.onConfirm() })
          .border({ width: this.outlined ? 0.75 : 0, color: Palette.line(), radius: 22 })
          .enabled(this.usable && this.confirmUsable).accessibilityText('完成')
      } else {
        Blank().width(44).height(44)
      }
    }.width('100%').constraintSize({ minHeight: 52 })
  }
}

/** The sheet owner dismisses only after a successful mutation. */
@Component
export struct SettingsActionSheet {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @Prop title: string = '';
  @Prop message: string = '';
  @Prop label: string = '删除';
  @Prop busy: boolean = false;
  onConfirm: () => void = () => {};
  onCancel: () => void = () => {};

  private confirmAction(): void {
    if (!this.busy) this.onConfirm();
  }

  private cancelAction(): void {
    if (!this.busy) this.onCancel();
  }

  build() {
    Column({ space: 12 }) {
      Text(I18n.t(this.title, this.uiLanguage)).fontSize(Type.navTitle).fontWeight(600)
        .fontColor(Palette.text1()).textAlign(TextAlign.Center)
      Text(I18n.t(this.message, this.uiLanguage)).fontSize(Type.body)
        .fontColor(Palette.text2()).textAlign(TextAlign.Center)
      Row({ space: 12 }) {
        Button(I18n.t('取消', this.uiLanguage)).layoutWeight(1).height(44).defaultFocus(true)
          .backgroundColor(Palette.control()).fontColor(Palette.text1()).onClick(() => this.cancelAction())
        Button(I18n.t(this.label, this.uiLanguage), { role: ButtonRole.ERROR }).layoutWeight(1).height(44)
          .onClick(() => this.confirmAction())
      }.width('100%')
    }.width('100%').padding(20).enabled(!this.busy)
  }
}
