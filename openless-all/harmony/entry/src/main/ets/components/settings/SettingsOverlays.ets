import { AlertDialog as SystemAlertDialog } from '@kit.ArkUI';
import { Palette, Type } from '../../common/Theme';
import { IconButton } from '../Kit';
import { I18n } from '../../common/I18n';

/** Form sheets retain their native bindSheet owner and explicit save action. */
@Component
export struct SettingsSheetHeader {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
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
      Text(I18n.t(this.title, this.uiLanguage)).fontSize(Type.navTitle).fontWeight(600)
        .fontColor(Palette.text1()).textAlign(TextAlign.Center).layoutWeight(1)
      if (this.confirm) {
        IconButton({ symbol: 'check', onTap: () => this.onConfirm() })
          .enabled(this.usable && this.confirmUsable).accessibilityText('完成')
      } else {
        Blank().width(44).height(44)
      }
    }.width('100%').constraintSize({ minHeight: 52 })
  }
}

/** Official dialog content hosted by the existing native sheet. The sheet
 * owner alone dismisses after a mutation succeeds; no nested controller is
 * created and no optimistic deletion or automatic close is introduced.
 */
@Component
export struct SettingsActionSheet {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @Prop title: string = '';
  @Prop message: string = '';
  @Prop label: string = '删除';
  @Prop busy: boolean = false;
  private controller?: CustomDialogController;
  onConfirm: () => void = () => {};
  onCancel: () => void = () => {};

  private confirmAction(): void {
    if (!this.busy) this.onConfirm();
  }

  private cancelAction(): void {
    if (!this.busy) this.onCancel();
  }

  build() {
    Column() {
      SystemAlertDialog({ controller: this.controller,
        primaryTitle: I18n.t(this.title, this.uiLanguage),
        content: I18n.t(this.message, this.uiLanguage),
        primaryButton: { value: I18n.t('取消', this.uiLanguage), defaultFocus: true,
          action: () => this.cancelAction() },
        secondaryButton: { value: I18n.t(this.label, this.uiLanguage), role: ButtonRole.ERROR,
          action: () => this.confirmAction() }
      })
    }.width('100%').enabled(!this.busy)
  }
}
