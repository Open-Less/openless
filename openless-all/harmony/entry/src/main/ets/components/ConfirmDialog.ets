import { AlertDialog as SystemAlertDialog } from '@kit.ArkUI';

/** The API 23 system dialog owns layout, accessibility and button adaptation.
 * Callbacks remain with the mutation owner; dismissing never commits a delete.
 */
@CustomDialog
export struct ConfirmDialog {
  controller?: CustomDialogController;
  @Prop title: string = '';
  @Prop message: string = '';
  @Prop confirmLabel: string = '删除';
  onGone: () => void = () => {};
  onCancel: () => void = () => {};
  onConfirm: () => void = () => {};

  build() {
    Column() {
      SystemAlertDialog({
        controller: this.controller,
        primaryTitle: this.title,
        content: this.message,
        primaryButton: { value: '取消', action: () => this.onCancel(), defaultFocus: true },
        secondaryButton: { value: this.confirmLabel, action: () => this.onConfirm(), role: ButtonRole.ERROR }
      })
    }.onDisAppear(() => this.onGone())
  }
}
